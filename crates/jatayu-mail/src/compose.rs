//! Turning a compose-box's worth of fields into the bytes SMTP sends, and
//! the small amount of RFC 5322 arithmetic that a reply or a forward needs
//! before it gets there.
//!
//! # Why `mail-builder`, and what it is not asked to do
//!
//! [`mail-builder`](https://docs.rs/mail-builder) writes the wire form: it
//! knows RFC 2047 (non-ASCII names and subjects), RFC 2231 (long or
//! non-ASCII filenames), folding, boundaries and transfer encoding, so
//! nothing here re-implements any of that. What it does *not* know is this
//! crate's own choices about what a message should contain, which is what
//! [`build`] supplies: a `Message-ID` this crate mints rather than one
//! `mail-builder` would generate from the local hostname (see
//! [`build`]'s docs), a plain-text alternative derived from the HTML when
//! none was written by hand, and — the one rule with a test of its own,
//! [`build_omits_bcc_from_the_written_headers`] — a `Bcc` that reaches the
//! envelope and never the header block, because a header block is exactly
//! what every recipient's mail client shows back to them.
//!
//! # Why CSS is inlined here, and how remote loading is switched off
//!
//! The compose editor writes HTML with a `<style>` block (TipTap's own
//! classes); most mail clients delete `<style>` elements outright before
//! rendering, which is why every serious HTML-mail pipeline inlines CSS as
//! a `style="…"` attribute on each element instead. [`css_inline`] does
//! that rewrite. Its default [`css_inline::InlineOptions`] will fetch a
//! `<link rel="stylesheet">` over the network if the HTML names one — an
//! outbound HTTP request from a mail-composing library is not a thing this
//! crate signs up for on a person's behalf, quoted content included, so
//! [`inline_css`] always sets `load_remote_stylesheets: false` regardless
//! of which `css-inline` Cargo features happen to be enabled. (They are, in
//! fact, all disabled here too — `default-features = false` in
//! `Cargo.toml` — so the `reqwest` client behind the `http` feature is
//! never even compiled in; belt and braces.)

use std::collections::BTreeSet;
use std::fmt;

use css_inline::InlineOptions;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as MbAddress;
use mail_builder::headers::content_type::ContentType;
use rand::RngCore;

use crate::mime::{ParsedMessage, is_safe_message_id};
use crate::text::html_to_text;

/// Everything that can go wrong turning an [`Outgoing`] into bytes.
/// `mail-builder` accepts anything a caller hands it and encodes around the
/// awkward parts, with one exception it cannot encode around: it writes an
/// address's email as given, so a line break in one would end the header and
/// start another of the sender's choosing. [`build`] refuses those itself,
/// which is the first way in here; the others are CSS this crate could not
/// parse well enough to inline, and the write to the in-memory buffer
/// failing, which [`std::io::Write`]'s contract technically allows even
/// though a `Vec<u8>` never actually does it.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An address or a display name that cannot go in a header as written.
    /// Carries what was wrong and the offending text, so the person can be
    /// shown which recipient it was.
    #[error("{0}")]
    BadAddress(String),
    #[error("could not inline the message's CSS: {0}")]
    InlineCss(#[from] css_inline::InlineError),
    #[error("could not write the message: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A name and an address for a header this crate writes, as opposed to
/// [`crate::mime::Address`], which is what a header this crate *read* might
/// contain — there the address or the name can be missing because a sender
/// wrote a malformed message; here the email is always present because
/// nothing can be sent without one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub name: Option<String>,
    pub email: String,
}

impl Address {
    pub fn new(email: impl Into<String>) -> Self {
        Self { name: None, email: email.into() }
    }

    pub fn named(name: impl Into<String>, email: impl Into<String>) -> Self {
        Self { name: Some(name.into()), email: email.into() }
    }
}

/// One attachment on its way out: either offered as a file (`inline_cid:
/// None`) or referenced from the HTML body by `cid:` (`Some`), in which
/// case [`build`] marks the MIME part `Content-Disposition: inline` instead
/// of `attachment` — see [`build`]'s docs on why the filename still travels
/// with it either way.
#[derive(Debug, Clone)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub inline_cid: Option<String>,
}

/// Everything a compose box, a reply or a forward needs to become one
/// outgoing message. Nothing here is optional in the sense of "the sync
/// engine fills it in later" — a [`Draft`](crate) becomes an `Outgoing` in
/// full before [`build`] ever sees it.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Never written to a header — see the module docs and
    /// [`build_omits_bcc_from_the_written_headers`]. Still present in
    /// [`Built::envelope_to`], because the point of Bcc is that the server
    /// delivers to it while nobody's `Bcc:` line shows it.
    pub bcc: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub subject: String,
    /// The compose editor's own HTML, before CSS inlining. [`build`] never
    /// mutates a caller's copy; it inlines a clone.
    pub html: String,
    /// A plain-text alternative written by hand (rare — almost nothing
    /// composes plain text directly today). `None` means [`build`]
    /// derives one from `html` with [`html_to_text`], the same safe
    /// conversion `text::model_text` is built on, so a `display:none`
    /// decoration in the compose HTML cannot leak into the alternative
    /// part either.
    pub text: Option<String>,
    pub attachments: Vec<OutgoingAttachment>,
    /// Set by [`reply_headers`] for a reply; left `None` for a fresh
    /// message or a forward, which RFC 5322 §3.6.4 does not thread.
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// The domain half of the `Message-ID` [`build`] mints — see that
    /// function's docs for why this crate generates its own rather than
    /// letting `mail-builder` fall back to the machine's hostname.
    pub message_id_domain: String,
    /// A `Message-ID` already minted for this exact draft, reused rather
    /// than generating another -- what [`crate::outbox::send`] passes once
    /// it has one, so that every attempt at sending the same draft (a retry
    /// after a transient network failure, a crash recovered from
    /// `InFlight`) produces byte-identical `Message-ID`s. That stability is
    /// what lets recovery ask the server "is this one already there?" and
    /// get a meaningful answer; a fresh id on every attempt would make that
    /// question unanswerable. `None` mints a fresh one, per [`build`]'s own
    /// docs -- the ordinary case for a first attempt, and for every
    /// autosave [`crate::outbox::append_draft`] makes.
    pub message_id: Option<String>,
    /// An iTIP part to carry alongside `html`/`text` — today, always
    /// `respond_to_invite`'s `REPLY` built by
    /// [`crate::invite::build_reply`]. `None` for every ordinary message,
    /// which is every message but this one kind.
    pub calendar: Option<OutgoingCalendar>,
}

/// The one calendar part [`build`] knows how to attach: iTIP bytes and the
/// `METHOD` they carry, written as `Content-Type: text/calendar;
/// method=…; charset=utf-8` — the parameter most calendar software
/// (Google, Outlook, Apple Mail) keys on to offer its own accept/decline UI,
/// same as the `Content-Disposition: attachment; filename="invite.ics"`
/// [`build`] gives it so a client with no special handling still shows a
/// plain `.ics` a person can open.
#[derive(Debug, Clone)]
pub struct OutgoingCalendar {
    /// Upper-case, as iTIP writes it (`"REPLY"`).
    pub method: String,
    pub ics: Vec<u8>,
}

/// What [`build`] hands back: the bytes to send, the id it minted for them,
/// and the envelope — which is not the same list as the headers, precisely
/// because of Bcc.
pub struct Built {
    pub raw: Vec<u8>,
    pub message_id: String,
    pub envelope_from: String,
    pub envelope_to: Vec<String>,
}

impl fmt::Debug for Built {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Built")
            .field("raw", &format!("<{} bytes>", self.raw.len()))
            .field("message_id", &self.message_id)
            .field("envelope_from", &self.envelope_from)
            .field("envelope_to", &self.envelope_to)
            .finish()
    }
}

/// Builds an RFC 5322 message from `outgoing`.
///
/// # The `Message-ID`
///
/// `mail-builder` will generate one for free if none is set, from the
/// local machine's hostname — fine for a script running on a server that
/// owns that hostname, wrong for this crate, which runs on a person's
/// laptop and is sending on behalf of `outgoing.from`'s domain. So `build`
/// always sets its own: sixteen random bytes (RFC 5322 §3.6.4 asks only for
/// unique-enough, not cryptographically unguessable, but sixteen bytes of
/// [`rand`]'s default CSPRNG costs nothing extra and closes the door on
/// two accounts ever minting the same id) rendered as hex, `@` the domain
/// this message claims to be from, so a receiving server's eye test of "does
/// the Message-ID's domain match the From's" passes.
///
/// # The Date header
///
/// Set to now, read from the system clock at the moment `build` runs —
/// not from anything on `outgoing`, because a draft can sit for minutes
/// between the person clicking send and the outbox actually dialling out,
/// and the header should say when the message was sent, not when it was
/// composed.
///
/// # Bcc
///
/// Never becomes a header. `outgoing.bcc` only ever appears in
/// [`Built::envelope_to`] — see [`build_omits_bcc_from_the_written_headers`].
pub fn build(outgoing: &Outgoing) -> Result<Built> {
    for address in std::iter::once(&outgoing.from)
        .chain(&outgoing.to)
        .chain(&outgoing.cc)
        .chain(&outgoing.bcc)
        .chain(&outgoing.reply_to)
    {
        check_address(address)?;
    }
    let message_id = outgoing
        .message_id
        .clone()
        .filter(|id| is_safe_message_id(id))
        .unwrap_or_else(|| generate_message_id(&outgoing.message_id_domain));
    let html = inline_css(&line_spaced(&outgoing.html))?;
    let text = outgoing.text.clone().unwrap_or_else(|| html_to_text(&html));

    let mut builder = MessageBuilder::new()
        .message_id(message_id.clone())
        .from(mb_address(&outgoing.from))
        .subject(outgoing.subject.clone())
        .date(mail_builder::headers::date::Date::from(jiff::Timestamp::now().as_second()))
        .html_body(html)
        .text_body(text);

    if !outgoing.to.is_empty() {
        builder = builder.to(mb_address_list(&outgoing.to));
    }
    if !outgoing.cc.is_empty() {
        builder = builder.cc(mb_address_list(&outgoing.cc));
    }
    if !outgoing.reply_to.is_empty() {
        builder = builder.reply_to(mb_address_list(&outgoing.reply_to));
    }
    // Dropped, not refused, when unsafe: a send must not fail because a
    // stranger's id was odd, only lose its threading header.
    if let Some(in_reply_to) = outgoing.in_reply_to.as_ref().filter(|id| is_safe_message_id(id)) {
        builder = builder.in_reply_to(in_reply_to.clone());
    }
    let references: Vec<String> =
        outgoing.references.iter().filter(|id| is_safe_message_id(id)).cloned().collect();
    if !references.is_empty() {
        builder = builder.references(references);
    }

    for attachment in &outgoing.attachments {
        builder = match &attachment.inline_cid {
            Some(cid) => builder.inline(
                attachment.content_type.clone(),
                cid.clone(),
                attachment.bytes.clone(),
            ),
            None => builder.attachment(
                attachment.content_type.clone(),
                attachment.filename.clone(),
                attachment.bytes.clone(),
            ),
        };
    }

    if let Some(calendar) = &outgoing.calendar {
        let content_type = ContentType::new("text/calendar")
            .attribute("method", calendar.method.clone())
            .attribute("charset", "utf-8");
        builder = builder.attachment(content_type, "invite.ics", calendar.ics.clone());
    }

    let raw = builder.write_to_vec()?;

    let mut envelope_to: Vec<String> =
        Vec::with_capacity(outgoing.to.len() + outgoing.cc.len() + outgoing.bcc.len());
    envelope_to.extend(outgoing.to.iter().map(|a| a.email.clone()));
    envelope_to.extend(outgoing.cc.iter().map(|a| a.email.clone()));
    envelope_to.extend(outgoing.bcc.iter().map(|a| a.email.clone()));

    Ok(Built { raw, message_id, envelope_from: outgoing.from.email.clone(), envelope_to })
}

/// Runs `html` through `css-inline`, turning `<style>` rules into `style="…"`
/// attributes so a client that deletes `<style>` blocks — most of them —
/// still shows the compose editor's formatting. See the module docs for why
/// `load_remote_stylesheets` is always `false` here, independent of which
/// `css-inline` Cargo features this crate has enabled.
pub fn inline_css(html: &str) -> Result<String> {
    let options = InlineOptions { load_remote_stylesheets: false, ..InlineOptions::default() };
    css_inline::CSSInliner::new(options).inline(html).map_err(Error::from)
}

/// A draft's HTML spaced on the wire the way it was on screen.
///
/// A draft holds lines ([`Draft::body_html`](jatayu_core::mail::Draft)):
/// the compose editor makes a `<p>` of every line, Enter starting the next one
/// straight under it and a blank line being an empty `<p></p>`, and every
/// other writer of one keeps to that -- `voice::text_to_html`, and
/// `compose::paragraphs_as_lines` for what a model or a routine writes in
/// paragraphs. A mail client draws a `<p>` with a blank line's worth of margin
/// above and below, so sent as it was, every line arrived double-spaced (in the
/// plain-text part too), and a blank line, an empty paragraph with no height of
/// its own, added nothing. So here, in what the person wrote and nowhere else,
/// each line goes as Gmail and Apple Mail write one: a `<div>`, which no client
/// spaces, and `<div><br></div>` for a blank line. Lists lose their margin
/// above and below too, as the editor draws them, and the signature keeps the
/// gap the editor shows above it.
///
/// The quoted parent under a reply or forward (where
/// `jatayu_core::mail::compose::quote_start` says it starts, the rule the
/// compose sheet and the assistant go by too) goes as it came: its own
/// paragraphs were spaced by whoever wrote them.
///
/// Run on the draft as written, before [`inline_css`]: after it, a quoted
/// message's own `<style>` would have written its rules onto the person's
/// paragraphs, and onto the quote's start, which then would not be found.
pub fn line_spaced(html: &str) -> String {
    use lol_html::{RewriteStrSettings, element, rewrite_str};

    let quote = jatayu_core::mail::compose::quote_start(html).unwrap_or(html.len());
    let (own, quoted) = html.split_at(quote);
    let own = blank_lines_held(own);

    let settings = RewriteStrSettings::new()
        .append_element_content_handler(element!("p", |el| {
            // Only fails for a name that is not one.
            let _ = el.set_tag_name("div");
            Ok(())
        }))
        .append_element_content_handler(element!("ul, ol", |el| {
            let style = el.get_attribute("style").unwrap_or_default();
            if !declares(&style, "margin") {
                let added: Vec<&str> =
                    [("margin-top", "margin-top:0"), ("margin-bottom", "margin-bottom:0")]
                        .into_iter()
                        .filter(|(property, _)| !declares(&style, property))
                        .map(|(_, declaration)| declaration)
                        .collect();
                with_style(el, &style, &added.join(";"));
            }
            Ok(())
        }))
        .append_element_content_handler(element!("div[data-signature]", |el| {
            let style = el.get_attribute("style").unwrap_or_default();
            if !declares(&style, "margin") && !declares(&style, "margin-top") {
                with_style(el, &style, "margin-top:1em");
            }
            Ok(())
        }));
    // Nothing the editor writes fails to parse; sent unspaced, it is only the
    // spacing that is wrong.
    rewrite_str(&own, settings).unwrap_or(own) + quoted
}

/// Whether the declarations in a `style` attribute set `property` itself.
fn declares(style: &str, property: &str) -> bool {
    style.split(';').any(|declaration| {
        declaration
            .split_once(':')
            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(property))
    })
}

/// `added` in front of `style`, the element's own declarations.
fn with_style(el: &mut lol_html::html_content::Element<'_, '_>, style: &str, added: &str) {
    if added.is_empty() {
        return;
    }
    let style =
        if style.trim().is_empty() { added.to_string() } else { format!("{added};{style}") };
    // Only fails for a name that is not one, and this is a constant.
    let _ = el.set_attribute("style", &style);
}

/// Every empty paragraph, whatever it carries, holding a `<br>`: once it is a
/// `<div>` it has no height of its own, and a blank line would vanish.
fn blank_lines_held(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<p") {
        let after = &rest[at + 2..];
        let Some(gt) = after.find('>') else { break };
        // `<p>` or `<p …>`, and not `<pre>` or `<param>`.
        let paragraph = after.starts_with(['>', ' ', '\t', '\n', '\r']);
        let open_end = at + 2 + gt + 1;
        out.push_str(&rest[..open_end]);
        rest = &rest[open_end..];
        if paragraph && rest.starts_with("</p>") {
            out.push_str("<br>");
        }
    }
    out.push_str(rest);
    out
}

/// The way back from [`line_spaced`], for mail written elsewhere that becomes a
/// draft of this app's -- a draft another device saved, carried on here: its
/// HTML as the compose editor holds lines.
///
/// A `<br>` that ends a line goes: a browser draws nothing for it, and the
/// editor would draw a line of its own, so every blank line came out twice as
/// tall. A line that held nothing else -- how Gmail, Apple Mail and this app
/// send a blank line, `<div><br></div>` -- becomes the editor's own blank line,
/// an empty `<p></p>`, since an empty `<div>` the editor drops altogether.
pub fn editor_lines(html: &str) -> String {
    const LINE_ENDS: [&str; 12] =
        ["p", "div", "li", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "td", "th"];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<br") {
        let after = &rest[at + 3..];
        let Some(gt) = after.find('>') else { break };
        let tag_end = at + 3 + gt + 1;
        let tail = rest[tag_end..].trim_start();
        let closes = tail.strip_prefix("</").map(|t| {
            t.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("").to_ascii_lowercase()
        });
        let is_br = after.starts_with(['>', '/', ' ', '\t', '\n', '\r']);
        let Some(name) = closes.filter(|name| is_br && LINE_ENDS.contains(&name.as_str())) else {
            out.push_str(&rest[..tag_end]);
            rest = &rest[tag_end..];
            continue;
        };
        out.push_str(&rest[..at]);
        rest = tail;
        if name == "p" || name == "div" {
            let kept = out.trim_end();
            let opened = kept.rfind('<').filter(|&lt| {
                let tag = &kept[lt..];
                tag.ends_with('>')
                    && tag[1..].starts_with(name.as_str())
                    && tag[1 + name.len()..].starts_with(['>', ' ', '\t', '\n', '\r'])
            });
            if let (Some(lt), Some(close_end)) = (opened, rest.find('>')) {
                out.truncate(lt);
                out.push_str("<p></p>");
                rest = &rest[close_end + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `In-Reply-To` and `References` for a reply to `parent`, per RFC 5322
/// §3.6.4: `In-Reply-To` names the parent's own `Message-ID`; `References`
/// is the parent's own `References` (or, failing that, its `In-Reply-To`,
/// for the rare parent that only had one) with the parent's `Message-ID`
/// appended, so the chain grows by one link per reply instead of losing the
/// earlier ones. Either can come back empty: a parent with no `Message-ID`
/// (a malformed or very old message) cannot be threaded by id at all, and
/// [`crate::threading`] is what falls back to subject and timing for those.
pub fn reply_headers(parent: &ParsedMessage) -> (Option<String>, Vec<String>) {
    // A parent's ids are a stranger's text. `parse` already refuses an id
    // with whitespace or a control character, but a `ParsedMessage` can
    // come from anywhere, so they are checked again on the way into a
    // header of ours.
    let in_reply_to = parent.message_id.clone().filter(|id| is_safe_message_id(id));

    let mut references: Vec<String> = if !parent.references.is_empty() {
        parent.references.clone()
    } else if let Some(irt) = &parent.in_reply_to {
        vec![irt.clone()]
    } else {
        Vec::new()
    };
    references.retain(|id| is_safe_message_id(id));

    if let Some(id) = &in_reply_to
        && !references.contains(id)
    {
        references.push(id.clone());
    }

    (in_reply_to, references)
}

/// `subject` with one `Re: ` in front, unless it already carries a reply
/// marker of some kind — so replying to "Re: Budget" gives "Re: Budget",
/// not "Re: Re: Budget", no matter how many times around the thread it
/// goes, and replying to "AW: Budget" (the German "Antwort") gives
/// "AW: Budget" too, not "Re: AW: Budget".
///
/// Deliberately checked against [`REPLY_PREFIXES`] alone, not
/// [`FORWARD_PREFIXES`] as well: replying to a forward must produce
/// "Re: Fwd: Notes", not "Fwd: Notes" with no `Re:` at all, since the
/// forward marker says nothing about whether *this* message is itself a
/// reply. See [`has_prefix_from`]'s own doc for the bug this split fixes.
pub fn reply_subject(subject: &str) -> String {
    prefixed_subject(subject, "Re:", REPLY_PREFIXES)
}

/// As [`reply_subject`], for forwarding: `Fwd: ` in front, once, checked
/// against [`FORWARD_PREFIXES`] alone so forwarding a reply produces
/// "Fwd: Re: Budget" rather than silently dropping the `Fwd:` because the
/// subject already said `Re:`.
pub fn forward_subject(subject: &str) -> String {
    prefixed_subject(subject, "Fwd:", FORWARD_PREFIXES)
}

fn prefixed_subject(subject: &str, prefix: &str, own_kind: &[&str]) -> String {
    if has_prefix_from(subject, own_kind) {
        subject.to_string()
    } else {
        format!("{prefix} {subject}")
    }
}

/// Prefixes that mean "this subject already carries a *reply* marker" --
/// the ones real reply-capable mail clients actually send, including the
/// ones localised by the system's own language rather than the message's,
/// since Outlook and Apple Mail both do that: `AW` (German "Antwort"),
/// `SV` (Swedish/Danish "Svar"), `Antw` (Dutch "Antwoord"), `ODP` (Polish
/// "Odpowiedź").
const REPLY_PREFIXES: &[&str] = &["re", "aw", "sv", "antw", "odp"];

/// As [`REPLY_PREFIXES`], for forward markers: `Fw`/`Fwd` (English), `WG`
/// (German "Weitergeleitet"), `TR` (French "Transfert"), `RV` (Spanish
/// "Reenviar").
const FORWARD_PREFIXES: &[&str] = &["fw", "fwd", "rv", "tr", "wg"];

/// Whether `subject` already starts with one of `prefixes`,
/// case-insensitively, optionally carrying a bracketed reply count on the
/// word itself (`RE[2]:`, the way some clients count replies down a
/// thread) -- what stops [`reply_subject`] and [`forward_subject`] from
/// stacking a second marker of their *own* kind in front of a subject that
/// already carries one, however it spelled it.
///
/// Reply and forward markers are checked as two disjoint lists
/// ([`REPLY_PREFIXES`] and [`FORWARD_PREFIXES`]) rather than one combined
/// list, because "already has *a* marker" is the wrong question for either
/// caller to ask: replying to "Fwd: Notes" must still add "Re:" (the
/// forward marker says nothing about whether this reply has been answered
/// before), and forwarding "Re: Budget" must still add "Fwd:" for the same
/// reason in the other direction. A single shared list -- what this used
/// to check against -- answered "does this subject carry any marker at
/// all", which suppressed both of those additions and left the recipient
/// unable to tell a forward from a reply, or a reply from a forward.
///
/// `threading`'s own subject matching keeps a third copy of this
/// vocabulary, `REPLY_OR_FORWARD_PREFIXES`, as one combined list: that
/// module only asks "is this the same conversation", where reply and
/// forward markers are genuinely interchangeable, so it has no reason to
/// split them the way stacking-suppression here does. That list is private
/// to `threading`'s module and this file has no way to reach it without
/// `threading` widening its own visibility, which is a change to a file
/// this fix does not touch; three lists this short, over the same handful
/// of mail clients' own conventions, are cheap enough to keep in step by
/// inspection.
fn has_prefix_from(subject: &str, prefixes: &[&str]) -> bool {
    let trimmed = subject.trim();
    let Some(colon) = trimmed.find(':') else { return false };
    let candidate = trimmed[..colon].trim();
    // `RE[2]` names the same marker as `RE`; strip a trailing bracketed
    // suffix off the *word* before comparing, not off the whole subject,
    // so a subject that genuinely starts with an unrelated bracketed tag
    // (`"[External] question"`, no colon inside the brackets at all) is
    // never mistaken for one of these.
    let word = match candidate.strip_suffix(']') {
        Some(rest) => rest.split('[').next().unwrap_or(rest).trim(),
        None => candidate,
    };
    prefixes.contains(&word.to_ascii_lowercase().as_str())
}

/// Wraps `sanitised_html` — the parent message's own sanitised body, exactly
/// as [`crate::sanitize`] left it at sync time; this function does not
/// sanitise anything itself, per the plan's "sanitising happens once, at
/// sync" rule — in a `<blockquote type="cite">` under an "On {date}, {name}
/// wrote:" line built from `parent`'s own headers. `type="cite"` is the
/// attribute mail clients (and browsers' default stylesheets) key on to
/// draw the quoting bar; nothing here relies on it being styled, since the
/// compose CSS can do that.
pub fn quote_html(parent: &ParsedMessage, sanitised_html: &str) -> String {
    let who = escape_html(&display_name(parent.from.first()));
    let header = match parent.date {
        Some(date) => format!("On {}, {who} wrote:", escape_html(&format_quote_date(date))),
        None => format!("On {who} wrote:"),
    };
    format!(r#"<p>{header}</p><blockquote type="cite">{sanitised_html}</blockquote>"#)
}

fn display_name(from: Option<&crate::mime::Address>) -> String {
    match from {
        Some(addr) => addr
            .name
            .clone()
            .or_else(|| addr.email.clone())
            .unwrap_or_else(|| "someone".to_string()),
        None => "someone".to_string(),
    }
}

/// A plain, UTC rendering of `date` for the quote header — "Mon, 1 Jan 2024
/// at 09:30". Deliberately not converted to any particular reader's time
/// zone: this text is generated once at compose time and baked into the
/// message body, so there is no single zone that would stay correct for
/// every later reader of the thread.
fn format_quote_date(date: jiff::Timestamp) -> String {
    jiff::fmt::strtime::format("%a, %-d %b %Y at %H:%M", date).unwrap_or_else(|_| date.to_string())
}

/// Escapes the five characters that matter inside an HTML text node or a
/// double-quoted attribute — enough for the header line [`quote_html`]
/// builds from a sender's name, which is untrusted text.
fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// The attribute the compose sheet marks a picture pasted or dropped into a
/// message with: the blob its bytes were stored as. Its `src` is this app's
/// own address for that blob, which means nothing anywhere else.
const PICTURE_BLOB: &str = "data-blob";

/// The `Content-ID` a pasted picture's part goes out under, `blob` being the
/// blob it was stored as.
pub fn picture_cid(blob: &str) -> String {
    format!("{blob}@jatayu")
}

/// Point a draft's pasted pictures at the parts that will carry them.
///
/// Each `<img data-blob>` whose blob is one of `blobs` -- the draft's own
/// attachments -- gets `src="cid:…"` ([`picture_cid`]) in place of this
/// app's address, and the caller sends that attachment inline under that
/// `Content-ID` rather than as a file. One whose blob is not among them has
/// nothing to carry it, and goes rather than arriving broken. Returns the
/// HTML and the blobs it now refers to.
pub fn inline_pictures(html: &str, blobs: &[String]) -> (String, BTreeSet<String>) {
    use lol_html::{RewriteStrSettings, element, rewrite_str};

    if !html.contains(PICTURE_BLOB) {
        return (html.to_string(), BTreeSet::new());
    }
    let used = std::cell::RefCell::new(BTreeSet::new());
    let selector = format!("img[{PICTURE_BLOB}]");
    let settings = RewriteStrSettings::new().append_element_content_handler(element!(
        selector.as_str(),
        |el| {
            let blob = el.get_attribute(PICTURE_BLOB).unwrap_or_default();
            if blobs.contains(&blob) {
                el.set_attribute("src", &format!("cid:{}", picture_cid(&blob)))?;
                el.remove_attribute(PICTURE_BLOB);
                used.borrow_mut().insert(blob);
            } else {
                el.remove();
            }
            Ok(())
        }
    ));
    match rewrite_str(html, settings) {
        Ok(out) => (out, used.into_inner()),
        // Nothing this crate wrote fails to parse; sent as it is, the
        // pictures are the one thing broken.
        Err(_) => (html.to_string(), BTreeSet::new()),
    }
}

/// A picture pasted into a stored message, for [`adopt_pictures`].
pub struct PastedPicture<'a> {
    /// The `Content-ID` its `<img>` named.
    pub content_id: &'a str,
    /// The blob its bytes are stored as.
    pub blob: String,
    pub mime_type: &'a str,
    pub filename: &'a str,
}

/// The way back from [`inline_pictures`], for a draft carried on from its
/// copy on the server: each `<img>` its sanitised body draws from this app's
/// `mail/part/…` address for one of `pictures` becomes the compose sheet's
/// own `<img data-blob>` again, so the picture stays where it was in the
/// words rather than turning into a file beside them. `message_id` is the
/// stored message's id, as the sanitised addresses carry it.
pub fn adopt_pictures(html: &str, message_id: &str, pictures: &[PastedPicture<'_>]) -> String {
    use lol_html::{RewriteStrSettings, element, rewrite_str};

    // A body stored before the rename names the old scheme.
    let html = &*jatayu_core::legacy::current_scheme(html);
    if pictures.is_empty() || !html.contains(LOCAL_MAIL_REF) {
        return html.to_string();
    }
    let addresses: Vec<(String, &PastedPicture<'_>)> = pictures
        .iter()
        .map(|p| (crate::sanitize::part_address(message_id, p.content_id), p))
        .collect();
    let settings =
        RewriteStrSettings::new().append_element_content_handler(element!("img[src]", |el| {
            let src = el.get_attribute("src").unwrap_or_default();
            let src = src.trim();
            let found = addresses
                .iter()
                .find(|(address, _)| src.starts_with(LOCAL_MAIL_REF) && src.ends_with(address));
            if let Some((_, picture)) = found {
                el.remove_attribute("src");
                el.set_attribute(PICTURE_BLOB, &picture.blob)?;
                el.set_attribute("data-mime", picture.mime_type)?;
                el.set_attribute("alt", picture.filename)?;
            }
            Ok(())
        }));
    rewrite_str(html, settings).unwrap_or_else(|_| html.to_string())
}

/// The prefix [`crate::sanitize`] gives every image it rewrites in a stored
/// body -- a proxied remote image (`mail/img/…`) or a `cid:` part of that
/// message (`mail/part/…`).
const LOCAL_MAIL_REF: &str = "jatayu://mail/";

/// Point a draft's quoted HTML back at the outside world before it is sent.
///
/// A reply or forward quotes the parent's stored body verbatim, and that
/// body is the sanitised copy -- every image in it already rewritten to an
/// `jatayu://mail/…` address only this app can answer. Sent as it is, a
/// recipient would see a broken image for every one. So, on the way out:
///
/// - a proxied remote image goes back to the address the sender actually
///   used, which `original_url` answers from the quoted message's own
///   [`crate::sanitize::RemoteImage`] list, given its message id and token;
/// - an `<img>` this cannot point anywhere real -- a `cid:` part of the
///   quoted message, which this message does not carry, or a remote image
///   `original_url` no longer knows -- is dropped rather than sent broken;
/// - any other attribute naming one (a `style` background, a `srcset`) has
///   the address replaced, or emptied when there is nothing to replace it
///   with.
///
/// HTML with no local address in it, which is every message that quotes
/// nothing, comes back untouched.
pub fn externalize_local_refs(
    html: &str,
    original_url: impl Fn(&str, &str) -> Option<String>,
) -> String {
    use lol_html::{RewriteStrSettings, element, rewrite_str};

    // A draft written before the rename, or quoting a body stored before it,
    // names the old scheme.
    let html = &*jatayu_core::legacy::current_scheme(html);
    if !html.contains(LOCAL_MAIL_REF) {
        return html.to_string();
    }
    let original_url = &original_url;
    let settings =
        RewriteStrSettings::new().append_element_content_handler(element!("*", move |el| {
            let local: Vec<(String, String)> = el
                .attributes()
                .iter()
                .filter(|a| a.value().contains(LOCAL_MAIL_REF))
                .map(|a| (a.name(), a.value()))
                .collect();
            for (name, value) in local {
                if el.tag_name() == "img" && name == "src" {
                    match local_image(value.trim()).and_then(|(m, t)| original_url(&m, &t)) {
                        Some(url) => el.set_attribute("src", &url.replace('&', "&amp;"))?,
                        None => {
                            el.remove();
                            return Ok(());
                        }
                    }
                } else {
                    el.set_attribute(&name, &replace_local_refs(&value, original_url))?;
                }
            }
            Ok(())
        }));
    // A document too broken for `lol_html` still must not leave with a
    // local address in it: the plain-text pass is cruder, but complete.
    rewrite_str(html, settings).unwrap_or_else(|_| replace_local_refs(html, original_url))
}

/// `(message id, token)` out of an `jatayu://mail/img/…` address, in
/// either shape [`crate::sanitize`] has ever written -- `img/{id}/{token}`,
/// or the first one, `img/{token}?m={id}`. `None` for anything else,
/// including a `mail/part/…` address.
fn local_image(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix(LOCAL_MAIL_REF)?.strip_prefix("img/")?;
    if let Some((token, query)) = rest.split_once('?') {
        let id = query.split('&').find_map(|kv| kv.strip_prefix("m="))?;
        return Some((percent_decode(id), token.to_string()));
    }
    let (id, token) = rest.split_once('/')?;
    Some((percent_decode(id), token.to_string()))
}

/// Every local address inside `text` -- an attribute value, or a whole
/// document as the last resort -- replaced with its original, or with
/// nothing. An address ends at the first character that cannot be part of
/// one: a quote, a bracket, whitespace or a comma.
fn replace_local_refs(text: &str, original_url: &dyn Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(LOCAL_MAIL_REF) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end =
            tail.find(|c: char| c.is_whitespace() || "\"'()<>,;".contains(c)).unwrap_or(tail.len());
        let url = &tail[..end];
        let url = url.strip_suffix("&quot").unwrap_or(url);
        if let Some(original) = local_image(url).and_then(|(m, t)| original_url(&m, &t)) {
            out.push_str(&original.replace('&', "&amp;"));
        }
        rest = &tail[url.len()..];
    }
    out.push_str(rest);
    out
}

/// `%XX` escapes decoded, as [`crate::sanitize`]'s own path segments write
/// them; anything malformed is kept as it was.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Sixteen random bytes, hex-encoded, `@` `domain` — see [`build`]'s docs.
/// `pub(crate)` rather than private: `crate::outbox::send` calls this
/// directly the first time a `Send` op builds a given draft, so it can
/// persist the id it minted *before* asking [`build`] to use it -- see
/// [`Outgoing::message_id`]'s own docs for why that order matters.
pub(crate) fn generate_message_id(domain: &str) -> String {
    format!("{}@{domain}", random_hex())
}

/// A fresh `Message-ID` for one upload of `draft` to Drafts: as
/// [`generate_message_id`], with the draft named before the `@`
/// ([`jatayu_core::mail::draft_copy_mark`]) so every copy of it can be told
/// for what it is -- this draft's, not somebody else's.
pub(crate) fn generate_draft_copy_id(domain: &str, draft: jatayu_core::id::DraftId) -> String {
    format!("{}{}@{domain}", random_hex(), jatayu_core::mail::draft_copy_mark(draft))
}

/// Sixteen random bytes, hex-encoded.
fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Refuse an address that could not be written into a header, or an
/// envelope, as one address.
///
/// `mail-builder` writes the email part exactly as given, and a display name
/// is encoded but not checked for line breaks, so what gets through here
/// can end a header line and begin a new one -- a `Bcc:` of the sender's
/// choosing, in a draft saved to the server's Drafts folder as well as in a
/// sent message. The person never typed a line break in an address field;
/// something pasted or imported did, and the honest answer is to say so
/// rather than to quietly mend it into an address somebody else might
/// receive mail at. Neither a name nor an email may hold a line break, NUL
/// or any other control character.
///
/// Only those: a space or a comma ends no header, and this is also what a
/// draft is saved to the server through, every few seconds, while an
/// address is still half typed or pasted as `a@x.com, b@y.com`. Refusing it
/// here would fail every save of that draft. Whether an address can really
/// be sent to is decided when it is sent, by the transport's own parser.
fn check_address(addr: &Address) -> Result<()> {
    if let Some(name) = &addr.name
        && name.chars().any(char::is_control)
    {
        return Err(Error::BadAddress(format!(
            "the name {:?} for {:?} has a line break in it, so it cannot go in an address header",
            name, addr.email,
        )));
    }
    if addr.email.chars().any(char::is_control) {
        return Err(Error::BadAddress(format!(
            "the address {:?} has a line break in it, so it cannot go in an address header",
            addr.email,
        )));
    }
    Ok(())
}

fn mb_address(addr: &Address) -> MbAddress<'static> {
    MbAddress::new_address(addr.name.clone(), addr.email.clone())
}

fn mb_address_list(addrs: &[Address]) -> MbAddress<'static> {
    MbAddress::new_list(addrs.iter().map(mb_address).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;

    fn simple_outgoing() -> Outgoing {
        Outgoing {
            from: Address::named("Alice", "alice@example.com"),
            to: vec![Address::named("Bob", "bob@example.com")],
            cc: Vec::new(),
            bcc: Vec::new(),
            reply_to: Vec::new(),
            subject: "Hello".to_string(),
            html: "<p>Hi Bob.</p>".to_string(),
            text: None,
            attachments: Vec::new(),
            in_reply_to: None,
            references: Vec::new(),
            message_id_domain: "example.com".to_string(),
            calendar: None,
            message_id: None,
        }
    }

    #[test]
    fn a_stored_drafts_pasted_picture_comes_back_as_the_editors_own() {
        let html = r#"<p>Look <img src="jatayu://mail/part/m-1/b1@jatayu"></p>
            <img src="jatayu://mail/part/m-1/other@x">"#;
        let picture = PastedPicture {
            content_id: "b1@jatayu",
            blob: "b1".into(),
            mime_type: "image/png",
            filename: "shot.png",
        };
        let out = adopt_pictures(html, "m-1", &[picture]);
        assert!(out.contains(r#"data-blob="b1""#), "{out}");
        assert!(out.contains(r#"alt="shot.png""#), "{out}");
        assert!(!out.contains("part/m-1/b1"), "{out}");
        assert!(out.contains("other@x"), "a picture not among them is left alone: {out}");
    }

    #[test]
    fn pasted_pictures_point_at_their_inline_parts() {
        let html = r#"<p>Look <img src="jatayu://localhost/b1" data-blob="b1" alt="">
            <img src="jatayu://localhost/gone" data-blob="gone"></p>"#;
        let (out, used) = inline_pictures(html, &["b1".to_string(), "other".to_string()]);
        assert!(out.contains(r#"src="cid:b1@jatayu""#), "{out}");
        assert!(!out.contains("data-blob") && !out.contains("jatayu://"), "{out}");
        assert_eq!(used.into_iter().collect::<Vec<_>>(), vec!["b1".to_string()]);
        assert_eq!(inline_pictures("<p>hi</p>", &[]).0, "<p>hi</p>");
    }

    #[test]
    fn message_id_is_minted_from_the_senders_domain_not_the_hostname() {
        let built = build(&simple_outgoing()).unwrap();
        assert!(built.message_id.ends_with("@example.com"), "{}", built.message_id);
        // Two builds of the same Outgoing must not collide.
        let built2 = build(&simple_outgoing()).unwrap();
        assert_ne!(built.message_id, built2.message_id);
    }

    #[test]
    fn a_plain_text_alternative_is_derived_from_html_when_none_is_given() {
        let built = build(&simple_outgoing()).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();
        assert!(parsed.text.unwrap().contains("Hi Bob."));
    }

    #[test]
    fn a_hand_written_text_body_is_kept_as_is() {
        let mut outgoing = simple_outgoing();
        outgoing.text = Some("Plain text, written by hand.".to_string());
        let built = build(&outgoing).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();
        assert_eq!(parsed.text.as_deref(), Some("Plain text, written by hand."));
    }

    #[test]
    fn an_address_that_could_start_another_header_is_refused() {
        let hostile = [
            Address::new("bob@example.com\r\nBcc: spy@example.com"),
            Address::new("bob@example.com\nBcc: spy@example.com"),
            Address::new("bob@example.com\0"),
            Address::new("bob@example.com\t"),
            Address::named("Bob\r\nBcc: spy@example.com", "bob@example.com"),
            Address::named("Bob\0", "bob@example.com"),
        ];
        for bad in hostile {
            // In every place an address can be: To, Cc, Bcc, Reply-To, From.
            for place in 0..5 {
                let mut outgoing = simple_outgoing();
                match place {
                    0 => outgoing.to = vec![bad.clone()],
                    1 => outgoing.cc = vec![bad.clone()],
                    2 => outgoing.bcc = vec![bad.clone()],
                    3 => outgoing.reply_to = vec![bad.clone()],
                    _ => outgoing.from = bad.clone(),
                }
                let err = build(&outgoing).expect_err(&format!("{bad:?} at {place}"));
                assert!(matches!(err, Error::BadAddress(_)), "{err}");
            }
        }
        // A draft still being written is saved to the server as it is, so a
        // half-typed or pasted address that ends no header is not refused
        // here; sending it is where it fails.
        for unfinished in ["bob@example.com, ann@example.com", "bob @exa", "Bob Smith"] {
            let mut outgoing = simple_outgoing();
            outgoing.to = vec![Address::new(unfinished)];
            assert!(build(&outgoing).is_ok(), "{unfinished}");
        }
        // And an ordinary one, with a name that has quotes and non-ASCII in
        // it, is untouched.
        let mut outgoing = simple_outgoing();
        outgoing.to = vec![Address::named("Zo\u{e9} \"Z\" M\u{fc}ller", "zoe+tag@example.co.uk")];
        assert!(build(&outgoing).is_ok());
    }

    #[test]
    fn build_omits_bcc_from_the_written_headers() {
        let mut outgoing = simple_outgoing();
        outgoing.cc = vec![Address::new("cc@example.com")];
        outgoing.bcc = vec![Address::new("carol@example.com")];
        let built = build(&outgoing).unwrap();

        // Not in the envelope's forward path -- er, not in the wire bytes at all.
        let raw_text = String::from_utf8_lossy(&built.raw);
        assert!(!raw_text.contains("carol@example.com"), "{raw_text}");
        assert!(!raw_text.to_ascii_lowercase().contains("bcc:"), "{raw_text}");

        // But still in the envelope, so the outbox's SMTP session RCPT TOs it.
        assert!(built.envelope_to.contains(&"carol@example.com".to_string()));
        assert_eq!(
            built.envelope_to,
            vec![
                "bob@example.com".to_string(),
                "cc@example.com".to_string(),
                "carol@example.com".to_string(),
            ]
        );
    }

    #[test]
    fn attachments_round_trip_including_the_inline_ones() {
        let mut outgoing = simple_outgoing();
        outgoing.html = r#"<p>See <img src="cid:logo"></p>"#.to_string();
        outgoing.attachments = vec![
            OutgoingAttachment {
                filename: "logo.png".to_string(),
                content_type: "image/png".to_string(),
                bytes: b"pretend-png-bytes".to_vec(),
                inline_cid: Some("logo".to_string()),
            },
            OutgoingAttachment {
                filename: "invoice.pdf".to_string(),
                content_type: "application/pdf".to_string(),
                bytes: b"pretend-pdf-bytes".to_vec(),
                inline_cid: None,
            },
        ];
        let built = build(&outgoing).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();

        let inline = parsed
            .parts
            .iter()
            .find(|p| p.content_id.as_deref() == Some("logo"))
            .expect("the inline image round-trips by content id");
        assert_eq!(inline.disposition, mime::Disposition::Inline);
        assert_eq!(mime::part_bytes(&built.raw, &inline.part_id).unwrap(), b"pretend-png-bytes");

        let attachment = parsed
            .parts
            .iter()
            .find(|p| p.filename.as_deref() == Some("invoice.pdf"))
            .expect("the ordinary attachment round-trips by filename");
        assert_eq!(attachment.disposition, mime::Disposition::Attachment);
        assert_eq!(
            mime::part_bytes(&built.raw, &attachment.part_id).unwrap(),
            b"pretend-pdf-bytes"
        );
    }

    #[test]
    fn a_calendar_reply_is_attached_with_its_method_and_readable_as_a_calendar_part() {
        let mut outgoing = simple_outgoing();
        outgoing.calendar = Some(OutgoingCalendar {
            method: "REPLY".to_string(),
            ics: b"BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nEND:VCALENDAR\r\n".to_vec(),
        });
        let built = build(&outgoing).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();

        let calendar = parsed.calendar.expect("the calendar part round-trips");
        assert!(String::from_utf8_lossy(&calendar).contains("METHOD:REPLY"));

        let raw_text = String::from_utf8_lossy(&built.raw);
        assert!(
            raw_text.contains("method=REPLY") || raw_text.contains("method=\"REPLY\""),
            "{raw_text}"
        );
        // The ordinary HTML body is still there, alongside the calendar part.
        assert!(parsed.html.unwrap().contains("Hi Bob."));
    }

    #[test]
    fn non_ascii_subject_and_names_round_trip_through_rfc_2047() {
        let mut outgoing = simple_outgoing();
        outgoing.from = Address::named("Zoé Müller", "zoe@example.com");
        outgoing.to = vec![Address::named("北京", "beijing@example.com")];
        outgoing.subject = "Café ☕ meeting".to_string();
        let built = build(&outgoing).unwrap();

        // The raw bytes are the RFC 2047 encoded form, not raw UTF-8, in the
        // headers -- that is the whole point of the standard this asserts
        // against.
        let raw_text = String::from_utf8_lossy(&built.raw);
        assert!(!raw_text.contains("Café"), "the header must be encoded, not literal UTF-8");

        let parsed = mime::parse(&built.raw).unwrap();
        assert_eq!(parsed.subject.as_deref(), Some("Café ☕ meeting"));
        assert_eq!(parsed.from[0].name.as_deref(), Some("Zoé Müller"));
        assert_eq!(parsed.to[0].name.as_deref(), Some("北京"));
    }

    #[test]
    fn css_inline_moves_style_rules_onto_the_elements_they_target() {
        let mut outgoing = simple_outgoing();
        outgoing.html = "<html><head><style>.note { color: red; }</style></head>\
                         <body><p class=\"note\">Hi</p></body></html>"
            .to_string();
        let built = build(&outgoing).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();
        let html = parsed.html.unwrap();
        assert!(html.contains("color: red;") || html.contains("color:red;"), "{html}");
    }

    #[test]
    fn inline_css_never_touches_the_network_for_a_remote_stylesheet() {
        // A URL that cannot possibly resolve in a test sandbox; if this
        // function ever tried to fetch it, the test would hang or error
        // instead of returning immediately.
        let html = r#"<html><head><link rel="stylesheet" href="https://192.0.2.1/nonexistent.css"></head><body><p>Hi</p></body></html>"#;
        let inlined = inline_css(html)
            .expect("inlining does not fail just because a stylesheet was not fetched");
        assert!(inlined.contains("<p>Hi</p>"));
    }

    /// Regression for GHSA-jh54-c7gc-mvcc: css-inline up to 0.21.2 wrote an
    /// element's `class` attribute back out without escaping the quote, so a
    /// class an incoming message set to `a" onerror="…` ended its attribute
    /// early and the rest became attributes (or, with a `>`, elements) of the
    /// markup this crate sends. Quoted mail goes through `inline_css` with the
    /// person's own text, so it is exactly the input to care about.
    #[test]
    fn inline_css_does_not_let_a_quoted_class_add_attributes_or_elements() {
        use lol_html::{RewriteStrSettings, element, rewrite_str};

        let hostile_attribute = r#"q" onerror="alert(1)"#;
        let hostile_element = r#"q"><img src=x onerror=alert(1)>"#;
        let html = format!(
            "<html><head><style>.q {{ color: red; }}</style></head><body>\
             <p>My reply.</p>\
             <blockquote class='{hostile_attribute}'>quoted</blockquote>\
             <div class='{hostile_element}'>also quoted</div></body></html>"
        );

        let inlined = inline_css(&html).expect("hostile markup still inlines");

        // Read the output back as HTML, as a recipient's client would: every
        // element, with the names of its attributes and its decoded class.
        let seen = std::cell::RefCell::new(Vec::<(String, Vec<String>, Option<String>)>::new());
        let settings =
            RewriteStrSettings::new().append_element_content_handler(element!("*", |el| {
                let names = el.attributes().iter().map(|a| a.name()).collect::<Vec<_>>();
                seen.borrow_mut().push((el.tag_name(), names, el.get_attribute("class")));
                Ok(())
            }));
        rewrite_str(&inlined, settings).expect("the output is parseable HTML");
        let seen = seen.into_inner();

        assert!(
            !seen.iter().any(|(tag, ..)| tag == "img"),
            "a quoted class grew an element: {inlined}"
        );
        for (tag, names, _) in &seen {
            for name in names {
                assert!(
                    name == "class" || name == "style",
                    "<{tag}> grew an `{name}` attribute: {inlined}"
                );
            }
        }
        // The class itself survives, as one attribute value with its quote
        // written as a character reference. (`get_attribute` reads the
        // attribute's source text, references and all.)
        let class_of =
            |tag: &str| seen.iter().find(|(t, ..)| t == tag).and_then(|(.., class)| class.clone());
        assert_eq!(
            class_of("blockquote").as_deref(),
            Some("q&quot; onerror=&quot;alert(1)"),
            "{inlined}"
        );
        assert_eq!(
            class_of("div").as_deref(),
            Some("q&quot;><img src=x onerror=alert(1)>"),
            "{inlined}"
        );
    }

    #[test]
    fn line_spaced_sends_each_line_under_the_last_and_a_blank_line_a_line_tall() {
        assert_eq!(
            line_spaced(
                "<p>Hi Sam,</p><p></p><p>Two things:</p>\
                 <ul><li><p>the venue</p></li><li><p>the date</p></li></ul>\
                 <ol start=\"3\"><li><p>third</p></li></ol><p>Best,</p><p>Hari</p>"
            ),
            "<div>Hi Sam,</div><div><br></div><div>Two things:</div>\
             <ul style=\"margin-top:0;margin-bottom:0\"><li><div>the venue</div></li>\
             <li><div>the date</div></li></ul>\
             <ol start=\"3\" style=\"margin-top:0;margin-bottom:0\"><li><div>third</div></li></ol>\
             <div>Best,</div><div>Hari</div>"
        );
    }

    #[test]
    fn line_spaced_keeps_what_a_line_says_of_itself_and_the_gap_above_the_signature() {
        assert_eq!(
            line_spaced(
                "<p style=\"margin:1em 0\">Spaced</p><ul style=\"color:red\"><li><p>Red</p></li></ul>\
                 <ul style=\"margin-left:20px\"><li>In</li></ul><p style=\"text-align:center\"></p>\
                 <pre>code</pre><div data-signature=\"\"><p>Hari</p></div>"
            ),
            "<div style=\"margin:1em 0\">Spaced</div>\
             <ul style=\"margin-top:0;margin-bottom:0;color:red\"><li><div>Red</div></li></ul>\
             <ul style=\"margin-top:0;margin-bottom:0;margin-left:20px\"><li>In</li></ul>\
             <div style=\"text-align:center\"><br></div>\
             <pre>code</pre><div data-signature=\"\" style=\"margin-top:1em\"><div>Hari</div></div>"
        );
    }

    #[test]
    fn line_spaced_leaves_the_quoted_parent_as_it_came() {
        let parent = mime::parse(
            b"From: Sam <sam@example.com>\r\nDate: Mon, 1 Jan 2024 09:30:00 +0000\r\n\
              Subject: Hi\r\n\r\nHi\r\n",
        )
        .unwrap();
        let quote = quote_html(&parent, "<p>Their words.</p><p></p><p>Sam</p>");
        let html = format!("<p>Sounds good.</p><p></p>{quote}");
        assert_eq!(line_spaced(&html), format!("<div>Sounds good.</div><div><br></div>{quote}"));
    }

    #[test]
    fn a_quoted_messages_own_style_neither_respaces_the_reply_nor_hides_the_quote() {
        let parent = mime::parse(
            b"From: Sam <sam@example.com>\r\nDate: Mon, 1 Jan 2024 09:30:00 +0000\r\n\
              Subject: Hi\r\n\r\nHi\r\n",
        )
        .unwrap();
        let quote = quote_html(
            &parent,
            "<style>* { font-family: Georgia; } p { margin: 0; }</style>\
             <p>Theirs.</p><p>Sam</p>",
        );
        let mut outgoing = simple_outgoing();
        outgoing.html = format!("<p>Hi Sam,</p><p></p><p>Sounds good.</p>{quote}");
        let built = build(&outgoing).unwrap();
        let html = mime::parse(&built.raw).unwrap().html.unwrap();
        assert!(
            html.contains("Hi Sam,</div><div style=\"font-family: Georgia;\"><br "),
            "the blank line is still a line: {html}"
        );
        assert!(html.contains(">Sounds good.</div>"), "{html}");
        assert!(
            html.contains("<p style=") && html.contains(">Theirs.</p>"),
            "the quote's own: {html}"
        );
    }

    #[test]
    fn mail_written_elsewhere_comes_into_the_editor_as_its_lines() {
        assert_eq!(
            editor_lines(
                "<div dir=\"ltr\">Hi,</div><div><br></div><div>Thanks<br></div><p>a<br><br></p>\
                 <p>b<br>c</p><div>x<br clear=\"all\"></div><ul><li>one<br></li></ul>"
            ),
            "<div dir=\"ltr\">Hi,</div><p></p><div>Thanks</div><p>a<br></p>\
             <p>b<br>c</p><div>x</div><ul><li>one</li></ul>"
        );
        assert_eq!(editor_lines("<p>One</p>"), "<p>One</p>");
        let sent = line_spaced("<p>Hi,</p><p></p><p>Bye</p>");
        assert_eq!(editor_lines(&sent), "<div>Hi,</div><p></p><div>Bye</div>", "and back");
    }

    #[test]
    fn a_line_spaced_message_reads_the_same_as_plain_text() {
        let mut outgoing = simple_outgoing();
        outgoing.html = "<p>Hi Bob,</p><p></p><p>Saturday works.</p><p>See you then.</p>\
                         <p></p><p>Alice</p>"
            .to_string();
        let built = build(&outgoing).unwrap();
        let parsed = mime::parse(&built.raw).unwrap();
        assert!(parsed.html.unwrap().contains("<div>Saturday works.</div>"));
        assert_eq!(
            parsed.text.unwrap().replace("\r\n", "\n").trim_end(),
            "Hi Bob,\n\nSaturday works.\nSee you then.\n\nAlice"
        );
    }

    #[test]
    fn reply_subject_does_not_stack() {
        assert_eq!(reply_subject("Budget"), "Re: Budget");
        assert_eq!(reply_subject("Re: Budget"), "Re: Budget");
        assert_eq!(reply_subject("re: Budget"), "re: Budget");
    }

    #[test]
    fn forward_subject_does_not_stack() {
        assert_eq!(forward_subject("Budget"), "Fwd: Budget");
        assert_eq!(forward_subject("Fwd: Budget"), "Fwd: Budget");
    }

    /// Bug 3's own regression: `forward_subject` and `reply_subject` must
    /// each suppress stacking only for a marker of their *own* kind, not
    /// for "any marker at all". Before this fix, `forward_subject("Re:
    /// Budget")` returned `"Re: Budget"` with no `Fwd:` at all -- the
    /// recipient could not tell a forward from a reply -- and
    /// `reply_subject("Fwd: Notes")` returned `"Fwd: Notes"` with no `Re:`
    /// at all, in the other direction.
    #[test]
    fn forwarding_a_reply_and_replying_to_a_forward_each_stack_their_own_marker() {
        assert_eq!(forward_subject("Re: Budget"), "Fwd: Re: Budget");
        assert_eq!(reply_subject("Fwd: Notes"), "Re: Fwd: Notes");
    }

    /// A mail client's own forward marker (`Fw:`, not this application's
    /// `Fwd:`) must still be recognised as "already carries a forward
    /// marker" by `forward_subject`, so forwarding it does not stack a
    /// second one -- but it is a different *kind* of marker to
    /// `reply_subject`, which must still add its own `Re:` in front, the
    /// same way it would for any other forward.
    #[test]
    fn reply_subject_does_not_treat_a_different_clients_forward_marker_as_its_own() {
        assert_eq!(forward_subject("Fw: Budget"), "Fw: Budget");
        assert_eq!(reply_subject("Fw: Budget"), "Re: Fw: Budget");
    }

    /// Finding 11: a bracketed reply count some clients append to the word
    /// itself must not be mistaken for new, un-prefixed content.
    #[test]
    fn a_bracketed_reply_count_is_recognised_as_the_same_marker() {
        assert_eq!(reply_subject("RE[2]: Budget"), "RE[2]: Budget");
        assert_eq!(forward_subject("FWD[3]: Budget"), "FWD[3]: Budget");
    }

    /// Finding 11: Outlook and Apple Mail localise `Re:`/`Fwd:` by the
    /// system's own language, not the message's -- `threading`'s own
    /// subject matching already lists the spellings that actually turn up.
    #[test]
    fn a_localised_prefix_is_recognised_too() {
        assert_eq!(reply_subject("AW: Budget"), "AW: Budget");
        assert_eq!(reply_subject("SV: Budget"), "SV: Budget");
        assert_eq!(reply_subject("Antw: Budget"), "Antw: Budget");
    }

    /// A subject that merely starts with a bracketed tag of its own --
    /// nothing like a reply or forward marker -- must not be swallowed by
    /// the bracket-stripping [`has_prefix_from`] does for a genuine
    /// `RE[2]`-shaped marker.
    #[test]
    fn an_unrelated_bracketed_subject_still_gets_prefixed() {
        assert_eq!(reply_subject("[Ops] Budget"), "Re: [Ops] Budget");
        assert_eq!(reply_subject("[Ops]: Budget"), "Re: [Ops]: Budget");
    }

    fn parent_with_id(message_id: &str, references: Vec<String>) -> ParsedMessage {
        ParsedMessage {
            message_id: Some(message_id.to_string()),
            references,
            date: jiff::Timestamp::from_second(1_700_000_000).ok(),
            from: vec![mime::Address {
                name: Some("Alice".to_string()),
                email: Some("alice@example.com".to_string()),
            }],
            ..ParsedMessage::default()
        }
    }

    #[test]
    fn reply_headers_names_the_parent_and_extends_its_references() {
        let parent = parent_with_id("child@example.com", vec!["root@example.com".to_string()]);
        let (in_reply_to, references) = reply_headers(&parent);
        assert_eq!(in_reply_to.as_deref(), Some("child@example.com"));
        assert_eq!(
            references,
            vec!["root@example.com".to_string(), "child@example.com".to_string()]
        );
    }

    #[test]
    fn reply_headers_falls_back_to_the_parents_in_reply_to_when_it_has_no_references() {
        let mut parent = parent_with_id("child@example.com", Vec::new());
        parent.in_reply_to = Some("root@example.com".to_string());
        let (_, references) = reply_headers(&parent);
        assert_eq!(
            references,
            vec!["root@example.com".to_string(), "child@example.com".to_string()]
        );
    }

    #[test]
    fn reply_headers_drop_an_id_with_a_control_character_or_space() {
        let mut parent = parent_with_id(
            "evil@example.com\rBcc: x@evil.test",
            vec!["ok@example.com".to_string(), "a b@example.com".to_string()],
        );
        let (in_reply_to, references) = reply_headers(&parent);
        assert_eq!(in_reply_to, None);
        assert_eq!(references, vec!["ok@example.com".to_string()]);
        parent.message_id = Some("fine@example.com".to_string());
        let (in_reply_to, _) = reply_headers(&parent);
        assert_eq!(in_reply_to.as_deref(), Some("fine@example.com"));
    }

    #[test]
    fn a_built_reply_never_carries_an_unsafe_id_into_a_header() {
        let mut outgoing = simple_outgoing();
        outgoing.in_reply_to = Some("x@example.com\rBcc: x@evil.test".to_string());
        outgoing.references = vec!["y@example.com\nBcc: z@evil.test".to_string()];
        let built = build(&outgoing).unwrap();
        let raw = String::from_utf8_lossy(&built.raw).to_string();
        assert!(!raw.contains("evil.test"), "{raw}");
    }

    #[test]
    fn reply_headers_on_a_parent_with_no_message_id_cannot_thread_by_id() {
        let parent = ParsedMessage::default();
        let (in_reply_to, references) = reply_headers(&parent);
        assert_eq!(in_reply_to, None);
        assert!(references.is_empty());
    }

    #[test]
    fn quote_html_wraps_the_parent_under_an_on_wrote_line() {
        let parent = parent_with_id("child@example.com", Vec::new());
        let quoted = quote_html(&parent, "<p>Original text.</p>");
        assert!(quoted.contains("On "));
        assert!(quoted.contains("Alice wrote:"));
        assert!(quoted.contains(r#"<blockquote type="cite">"#));
        assert!(quoted.contains("<p>Original text.</p>"));
    }

    #[test]
    fn externalize_points_a_quoted_image_back_at_its_original_address() {
        let html = r#"<p>Hi</p><blockquote><img src="jatayu://mail/img/m%2D1/tok" alt="logo"><img src="jatayu://mail/img/tok2?m=m-2"></blockquote>"#;
        let out = externalize_local_refs(html, |id, token| match (id, token) {
            ("m-1", "tok") => Some("https://example.com/logo.png?w=1&h=2".into()),
            ("m-2", "tok2") => Some("https://example.com/b.png".into()),
            _ => None,
        });
        assert!(out.contains(r#"src="https://example.com/logo.png?w=1&amp;h=2""#), "{out}");
        assert!(out.contains(r#"src="https://example.com/b.png""#), "{out}");
        assert!(!out.contains("jatayu://"), "{out}");
    }

    /// A body stored under either former name still names its scheme, and
    /// a reply quoting it must not leave with an address only this app
    /// could answer -- under any of its names.
    #[test]
    fn externalize_points_an_image_stored_under_a_former_name_back_too() {
        let html = concat!(
            r#"<blockquote><img src="karmayoga://mail/img/m-1/tok">"#,
            r#"<img src="everyday://mail/img/m-2/tok2"></blockquote>"#,
        );
        let out = externalize_local_refs(html, |id, token| match (id, token) {
            ("m-1", "tok") => Some("https://example.com/a.png".into()),
            ("m-2", "tok2") => Some("https://example.com/b.png".into()),
            _ => None,
        });
        assert!(out.contains(r#"src="https://example.com/a.png""#), "{out}");
        assert!(out.contains(r#"src="https://example.com/b.png""#), "{out}");
        assert!(!out.contains("://mail/"), "{out}");
    }

    #[test]
    fn externalize_drops_an_image_it_cannot_point_anywhere_real() {
        let html = r#"<p>a</p><img src="jatayu://mail/part/m-1/logo@x"><img src="jatayu://mail/img/m-1/gone"><p>b</p>"#;
        let out = externalize_local_refs(html, |_, _| None);
        assert_eq!(out, "<p>a</p><p>b</p>");
    }

    #[test]
    fn externalize_rewrites_a_background_in_a_style() {
        let html = r#"<td style="background:url(jatayu://mail/img/m-1/tok) no-repeat">x</td>"#;
        let out = externalize_local_refs(html, |_, _| Some("https://example.com/bg.png".into()));
        assert!(out.contains("url(https://example.com/bg.png) no-repeat"), "{out}");
        let gone = externalize_local_refs(html, |_, _| None);
        assert!(gone.contains("url() no-repeat"), "{gone}");
    }

    #[test]
    fn externalize_leaves_html_without_local_addresses_alone() {
        let html = r#"<p>Hello <a href="https://example.com">there</a></p>"#;
        assert_eq!(externalize_local_refs(html, |_, _| unreachable!()), html);
    }

    #[test]
    fn quote_html_escapes_an_untrusted_display_name() {
        let mut parent = parent_with_id("child@example.com", Vec::new());
        parent.from = vec![mime::Address {
            name: Some("<script>alert(1)</script>".to_string()),
            email: Some("evil@example.com".to_string()),
        }];
        let quoted = quote_html(&parent, "<p>Body.</p>");
        assert!(!quoted.contains("<script>"));
        assert!(quoted.contains("&lt;script&gt;"));
    }
}
