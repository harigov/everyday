//! Turning a stored message into what a sandboxed frame shows, and answering
//! the two other things a rendered message can ask for afterwards: one of
//! its own parts, and a remote image nobody has fetched yet.
//!
//! Shared by both transports -- `jatayu-app/src/protocol.rs`'s
//! `jatayu://` scheme and `jatayu-server`'s equivalent HTTP routes both
//! call the functions in this file directly, the same way they already
//! share [`crate::service::Service::blob_len`] and
//! [`crate::service::Service::blob_range`] for an ordinary attachment.
//! Nothing here is a [`crate::command::Command`] in the ordinary table: a
//! rendered body is bytes served over a byte-serving route, not a JSON
//! result, and duplicating that logic per transport is exactly the mistake
//! `docs/plans/mail.md`'s "Rendering a message" warns against. The three
//! functions a transport actually calls are [`body_document`], [`part`] and
//! [`remote_image`]; the rest of this file is what they are built from, plus
//! the small settings surface `domains::mailview` wraps as commands.
//!
//! # The three walls around a message's HTML
//!
//! `jatayu-mail::sanitize` already did the hard work at sync time --
//! `<script>`, event handlers, `javascript:` links and everything else with
//! behaviour is gone before a byte of this file ever runs. What is added
//! here is the second and third wall the plan's "Risks" table promises: a
//! frame with no script capability at all (the caller wraps the string this
//! module returns in `<iframe sandbox srcdoc>`, never `allow-scripts`), and
//! a `Content-Security-Policy` meta tag inside the document itself, so that
//! even a sanitiser bug that let something slip through still has nowhere
//! to phone home to. Nothing in this module ever writes `<script`, and a
//! test in this file's own `tests` module asserts that a document never
//! contains it whatever a message's HTML looked like on the way in.
//!
//! # Why remote images are a separate, later fetch
//!
//! [`sanitize::sanitize`](jatayu_mail::sanitize::sanitize) already turned
//! every `<img src="https://…">` into `jatayu://mail/img/{token}` at sync
//! time, which is what stops a message phoning home the moment it is
//! opened. [`remote_image`] is what a request to that address actually
//! does: check the sender against the standing allow-list or a one-off
//! grant for this message, and only then fetch -- through the one shared
//! client (`crate::http`), with a size cap, a timeout, and the SSRF check
//! below, because the far end of that fetch is a URL a stranger wrote, not
//! one the person chose.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, LazyLock, Mutex};

use jatayu_core::Vault;
use jatayu_core::id::{BlobId, MailMessageId};
use jatayu_core::mail::{Body, PartRef, RemoteImageSettings};
use jatayu_core::media;

use crate::error::{CommandError, CommandResult, codes};
use crate::http;
use crate::service::blocking;

/// A blob's picture made smaller for a small slot (`?w=`), which both
/// transports serve beside what this module answers, the way they share
/// `Service::blob_range`. Made in `crate::covers`, which is not public.
pub use crate::covers::width_tier;

/// `bytes` gzipped at `level` (0 to 9), for a transport compressing a text
/// answer -- a rendered body, a command's JSON -- for a client on another
/// machine. Here because this crate carries the encoder and the server does
/// not. `None` only if the encoder fails, which writing to memory does not.
pub fn gzip(bytes: &[u8], level: u32) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(
        Vec::with_capacity(bytes.len() / 4),
        flate2::Compression::new(level.min(9)),
    );
    encoder.write_all(bytes).ok()?;
    encoder.finish().ok()
}

// ---- the document -----------------------------------------------------------

/// A rendered body, ready to be handed to the transport as the content of an
/// `jatayu://mail/body/{id}` (or the server's equivalent) response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyDocument {
    pub html: String,
    /// True when this message has at least one proxied remote image and
    /// `allow_remote` was `false` for this render -- what the interface
    /// reads to show "Images hidden — show / always show from this
    /// sender", *without* it having to parse the document to find out.
    pub images_hidden: bool,
}

/// The `Content-Security-Policy` every rendered body carries, inside a
/// `<meta http-equiv>` tag rather than only in the transport's own header,
/// because `srcdoc` content has no response of its own for a header to
/// attach to on some platforms and this document must be safe wherever it
/// ends up.
///
/// * `default-src 'none'` — the floor. Nothing loads that is not named
///   below.
/// * `img-src jatayu: http://jatayu.localhost data:` — exactly the two
///   ways a webview can address this application's own custom scheme
///   (`tauri.conf.json`'s own `img-src` already lists both: `jatayu:` is
///   how Linux and macOS's WebKit backends see it, `http://jatayu.localhost`
///   is how Windows' WebView2 sees the same scheme, because WebView2 will
///   not register a bare custom scheme and Tauri answers on a synthetic
///   `https`-shaped origin instead) plus `data:` for the rare inline raster
///   image `sanitize::sanitize` left alone (see that module's own docs on
///   why `data:image/*` survives). Never `http:`/`https:` directly: every
///   remote image was already rewritten to the app's own scheme at sync, so
///   there is nothing legitimate for a bare web address to be doing here.
/// * `style-src 'unsafe-inline'` — sanitised mail keeps its own `<style>`
///   block and `style=""` attributes (`sanitize.rs`'s own reasoning: dropping
///   them would leave a newsletter's layout in pieces), and there is no
///   external stylesheet to prefer instead. `'unsafe-inline'` for style is a
///   far smaller grant than for script -- it can misdraw a page, not run
///   code -- and CSS injection through it is exactly the CSS-hazard surface
///   `sanitize::scrub_css` already scrubbed for `url()`, `@import` and
///   `expression()` before this document ever sees the markup.
/// * `font-src data:` — a `data:` embedded font is inert (no network fetch);
///   a remote one was already reduced to nothing by `sanitize::scrub_css`,
///   which classifies (and mostly refuses) every `url()` a `<style>` block
///   or a `style=""` attribute names, fonts included.
///
/// No `script-src` at all: `default-src 'none'` already forbids it, and
/// there is deliberately no directive that could be read as inviting one
/// back. See `tauri.conf.json`'s own `frame-src` for why the *parent*
/// document may embed this one as `srcdoc` at all -- that is the other half
/// of the platform research this constant's neighbours in `protocol.rs`
/// document.
pub(crate) const CSP: &str = "default-src 'none'; img-src jatayu: http://jatayu.localhost data:; \
     style-src 'unsafe-inline'; font-src data:";

/// The style every rendered body starts from. Deliberately plain CSS baked
/// into the document rather than a `<link>` to a stylesheet -- there is
/// nowhere `img-src`-shaped for a stylesheet to load from inside this CSP,
/// and a rendered message is exactly the one place in this application that
/// should not depend on the theme file `ui/src/styles/theme.css` ships,
/// because that file can change shape and this document has to keep working
/// on its own.
///
/// The colours are the same ones `theme.css` chose (light and dark), copied
/// rather than shared, for the same reason: this document has no build step
/// and no access to a CSS custom property defined outside itself. Setting
/// them on `body` rather than on every element is what "respect the email's
/// own colours, but give plain-text and unstyled mail the app's colours"
/// (the plan's own words) comes down to in practice -- CSS inheritance does
/// the rest. A sanitised message with its own `style=""` or `<style>` block
/// wins by ordinary specificity; the `<pre>` this module builds for a
/// plain-text message carries no styling of its own at all, so it falls
/// straight through to these.
const BASE_STYLE: &str = r#"
:root { color-scheme: light dark; }
body {
  margin: 0;
  padding: 16px;
  font-family: 'Source Sans 3 Variable', 'Source Sans Pro', 'Seravek', 'Ubuntu',
    'Segoe UI Variable Text', 'Segoe UI', -apple-system, BlinkMacSystemFont, system-ui,
    'Noto Sans', sans-serif;
  font-size: 15px;
  line-height: 1.45;
  color: #1c1a17;
  background: #f7f6f3;
  overflow-wrap: break-word;
}
a { color: inherit; }
pre {
  white-space: pre-wrap;
  overflow-wrap: break-word;
  font-family: inherit;
  margin: 0 0 1em;
}
details { margin: 0.5em 0; }
summary { cursor: default; color: #8b857c; }
img { max-width: 100%; height: auto; }
table { max-width: 100%; }
@media (prefers-color-scheme: dark) {
  body { color: #eceaf0; background: #17161a; }
  summary { color: #7d7a86; }
}
"#;

/// Wraps the stored, sanitised body of `message_id` in a complete,
/// self-contained document -- see the module docs for the three walls this
/// builds on top of what `jatayu-mail::sanitize` already did.
///
/// `allow_remote` is decided by the caller (`remote_images_allowed`, below,
/// applied against whichever sender and one-off state it has in hand) and
/// changes nothing about the markup: an `<img src="jatayu://mail/img/…">`
/// is written into the document exactly the same either way, because the
/// decision about whether that address actually answers with a picture is
/// [`remote_image`]'s, made fresh on its own request. All `allow_remote`
/// does here is decide [`BodyDocument::images_hidden`], which is what tells
/// the interface whether to offer "show images" at all.
pub fn body_document(
    vault: &Vault,
    message_id: MailMessageId,
    allow_remote: bool,
) -> CommandResult<BodyDocument> {
    let body = vault.body(message_id)?;
    let images_hidden = !allow_remote && !body.remote_images.is_empty();

    let inner = if body.html_sanitised.trim().is_empty() {
        plain_text_body(&body)
    } else {
        // Already sanitised at sync; nothing here parses or rewrites it
        // again. `sanitize::sanitize`'s ammonia pass is what makes putting
        // this straight into the document safe.
        body.html_sanitised.clone()
    };

    Ok(BodyDocument { html: page(&inner, ""), images_hidden })
}

/// `inner` -- markup already safe to draw: sanitised, or built here from
/// escaped text -- in the complete document every rendered body is: the
/// [`CSP`] meta tag, [`BASE_STYLE`], and links that leave for a new window.
/// `style` is added after the base style, for a caller drawing something
/// that is not a message (`crate::mail::preview`'s attachments).
pub(crate) fn page(inner: &str, style: &str) -> String {
    format!(
        "<!DOCTYPE html>\n\
         <html>\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\n\
         <base target=\"_blank\">\n\
         <style>{BASE_STYLE}{style}</style>\n\
         </head>\n\
         <body>\n{inner}\n</body>\n\
         </html>\n",
        csp = escape_attribute(CSP),
    )
}

/// A plain-text message: escaped, linkified, and with `Body::quoted_ranges`
/// collapsed behind a script-free `<details>` -- see the plan's own words
/// under "Rendering a message" for both requirements.
///
/// `quoted_ranges` are byte offsets into [`Body::text`]
/// (`crate::mail::records`'s own docs on the field), not into `html_sanitised`
/// -- there is no sound way to splice a `<details>` into arbitrary sanitised
/// HTML at a text-byte offset without risking landing inside a tag, so this is
/// only for a plain-text message. An HTML message's quoting (a `blockquote`, an
/// "On ... wrote:" line) is found where it is read instead, from the markup
/// itself: `ui/src/lib/mailbody.ts`, which also folds the tail of what is built
/// here.
fn plain_text_body(body: &Body) -> String {
    let mut out = String::new();
    for segment in split_by_ranges(&body.text, &body.quoted_ranges) {
        let rendered = format!("<pre>{}</pre>", linkify(segment.text));
        if segment.quoted {
            out.push_str("<details><summary>Quoted text</summary>");
            out.push_str(&rendered);
            out.push_str("</details>");
        } else {
            out.push_str(&rendered);
        }
    }
    out
}

struct Segment<'a> {
    text: &'a str,
    quoted: bool,
}

/// Splits `text` into segments tagged by whether they fall inside one of
/// `ranges`, covering the whole string, in order. Ranges are clamped to
/// `text`'s length and merged where they touch or overlap -- the same
/// defensive clamping [`Body::model_text`](jatayu_core::mail::Body::model_text)
/// applies, and for the same reason: a range computed against a slightly
/// different encoding at sync time must not panic a render years later.
fn split_by_ranges<'a>(text: &'a str, ranges: &[(u32, u32)]) -> Vec<Segment<'a>> {
    let len = text.len();
    let mut cuts: Vec<(usize, usize)> = ranges
        .iter()
        .map(|&(a, b)| (a as usize, b as usize))
        .map(|(a, b)| (a.min(len), b.min(len)))
        .filter(|(a, b)| a < b)
        .collect();
    cuts.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in cuts.drain(..) {
        if let Some(last) = merged.last_mut()
            && a <= last.1
        {
            last.1 = last.1.max(b);
            continue;
        }
        merged.push((a, b));
    }

    let mut out = Vec::new();
    let mut pos = 0usize;
    for (start, end) in merged {
        let start = char_boundary_at_or_before(text, start.max(pos));
        if start > pos {
            out.push(Segment { text: &text[pos..start], quoted: false });
        }
        let end = char_boundary_at_or_before(text, end.max(start));
        if end > start {
            out.push(Segment { text: &text[start..end], quoted: true });
        }
        pos = end;
    }
    if pos < len {
        let pos = char_boundary_at_or_before(text, pos);
        out.push(Segment { text: &text[pos..len], quoted: false });
    }
    out
}

fn char_boundary_at_or_before(s: &str, at: usize) -> usize {
    let at = at.min(s.len());
    (0..=at).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0)
}

/// Escapes `text` and wraps every `http://`/`https://` run in an `<a>`, so a
/// plain-text message's links are clickable without this module ever
/// parsing HTML back out of text it just built.
///
/// Deliberately hand-rolled rather than a regex crate: the grammar is "a
/// scheme, then non-whitespace", which is the same shape
/// `jatayu-mail::sanitize`'s own hand-rolled CSS scanner argues for over a
/// dependency -- a few lines of a state machine are less surface than a new
/// crate for one job this small.
///
/// Carries `rel="noopener noreferrer"`, the same as every `<a>` ammonia
/// leaves behind in an HTML body's own sanitised markup (see the module
/// docs' list of what ammonia's allow-list does) -- without it, a plain-text
/// message's own links would be the one path through this file that handed
/// a clicked link's new tab an `Opener` reference back into this
/// application, or leaked a `Referer` naming it, purely because the message
/// happened to be plain text rather than HTML.
pub(crate) fn linkify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at_boundary = true;
    let mut rest = text;
    while !rest.is_empty() {
        if at_boundary && (rest.starts_with("http://") || rest.starts_with("https://")) {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let (url, tail) = rest.split_at(end);
            let escaped = escape_html(url);
            out.push_str("<a href=\"");
            out.push_str(&escaped);
            out.push_str("\" rel=\"noopener noreferrer\">");
            out.push_str(&escaped);
            out.push_str("</a>");
            rest = tail;
            at_boundary = false;
            continue;
        }
        let ch = rest.chars().next().expect("rest is non-empty");
        at_boundary = ch.is_whitespace();
        escape_char(ch, &mut out);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

pub(crate) fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        escape_char(ch, &mut out);
    }
    out
}

fn escape_char(ch: char, out: &mut String) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(ch),
    }
}

/// Escapes a string for use inside a *double-quoted* HTML attribute. `CSP`
/// is a fixed constant with no `"` in it today, but this is what stands
/// between that staying true and a meta tag silently truncating its own
/// policy. Only `&` and `"` are special inside a double-quoted attribute --
/// `'`, unlike in [`escape_html`]'s text-node use, needs no escaping here,
/// and leaving it alone is what keeps a CSP source expression like
/// `'none'` readable in the document rather than turned into `&#39;none&#39;`.
fn escape_attribute(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

// ---- a part -----------------------------------------------------------------

/// One part of a message, from the blob store, with the headers a
/// transport should answer with.
#[derive(Debug, Clone)]
pub struct PartResponse {
    pub content_type: String,
    pub bytes: Vec<u8>,
    /// `true` when the transport must send `Content-Disposition: attachment`
    /// -- see [`part`] and [`remote_image`] for when each sets it.
    pub attachment: bool,
    pub filename: Option<String>,
}

/// Safe to show inline in an `<img>` inside the sandboxed frame. SVG is
/// never in this list -- see the plan's "Risks": an SVG document can carry
/// its own script and its own references, sanitiser or not, and that stays
/// true of an attachment nobody has rewritten at all.
const INLINE_IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// One part of `message_id`'s body -- an attachment, or an inline image a
/// sanitised `cid:` reference points at -- addressed by
/// [`PartRef::cid`](jatayu_core::mail::PartRef::cid) when the part has
/// one, or by its position in [`Body::parts`] (as a plain base-ten string)
/// for an ordinary attachment that does not. That second form is what an
/// attachment chip's download link uses; `cid:` addressing exists only for
/// what `sanitize::sanitize` already rewrote into the message's own HTML.
///
/// The type served is decided from the *bytes*, not the claimed
/// `mime_type`, on [`jatayu_core::media::sniff_mime`]'s own reasoning
/// (`crate::websearch::fetch_image`'s docs make the same argument for a
/// fetched cover): what a message's own header says a part is, is a claim
/// by whoever sent it. `text/html` and `image/svg+xml` -- sniffed or
/// claimed -- are never sent inline whatever `mime_type` said, because both
/// can carry their own script; everything else that is not one of
/// [`INLINE_IMAGE_TYPES`] is sent as `application/octet-stream` with
/// `Content-Disposition: attachment`, which is what stops a webview or an
/// OS file handler deciding to open a downloaded attachment as something
/// more capable than a file to save.
pub fn part(
    vault: &Vault,
    message_id: MailMessageId,
    identifier: &str,
) -> CommandResult<PartResponse> {
    let body = vault.body(message_id)?;
    let found = find_part(&body, identifier)
        .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "no such part of this message"))?;
    let blob_id = found.blob.ok_or_else(|| {
        CommandError::new(codes::NOT_FOUND, "that attachment has not finished syncing yet")
    })?;
    let bytes = vault.with_store(|s| s.get_blob(blob_id))?;

    // Skips a leading UTF-8 BOM and ASCII whitespace before sniffing --
    // `media::sniff_mime`'s own signatures (including its `<svg`/`<?xml`
    // match for `image/svg+xml`) only ever match at offset 0, so an SVG
    // exported with a byte-order mark, a blank line, a leading XML comment,
    // or a `<!DOCTYPE svg` prelude would otherwise sniff as
    // `application/octet-stream` and fall through to being served under
    // whatever this part's *declared* type claims -- see below for why that
    // is never allowed for `text/html` or `image/svg+xml` regardless of what
    // sniffing found.
    let sniffed = media::sniff_mime(skip_bom_and_whitespace(&bytes));
    let declared = found.mime_type.trim().to_ascii_lowercase();

    // Never serve a declared-or-sniffed `text/html`, `application/xhtml+xml`
    // or `image/svg+xml` attachment under that type: all three can carry
    // their own script, sanitiser or not (see the plan's "Risks", and this
    // function's own docs on `mime_type` being a claim by whoever sent the
    // message, not a fact). `sniffed == "text/html"` can never actually
    // match -- `media::sniff_mime` has no signature that returns it -- but
    // it costs nothing to check and keeps this condition legible as "either
    // way we found out, force octet-stream" rather than silently depending
    // on `sniff_mime` never changing shape. `Content-Disposition: attachment`
    // is set regardless of `mime_type`, but forcing the *type* too is what
    // stops a webview or an OS handler that reopens a downloaded attachment
    // by its `Content-Type` from choosing to render it instead of saving it.
    const NEVER_INLINE_AS_DECLARED: [&str; 3] =
        ["text/html", "application/xhtml+xml", "image/svg+xml"];
    if NEVER_INLINE_AS_DECLARED.contains(&sniffed)
        || NEVER_INLINE_AS_DECLARED.contains(&declared.as_str())
    {
        return Ok(PartResponse {
            content_type: "application/octet-stream".to_string(),
            bytes,
            attachment: true,
            filename: found.filename.clone(),
        });
    }

    if INLINE_IMAGE_TYPES.contains(&sniffed) {
        return Ok(PartResponse {
            content_type: sniffed.to_string(),
            bytes,
            attachment: false,
            filename: found.filename.clone(),
        });
    }

    // Whatever it actually is, keep the declared type for a sensible
    // download (a `.pdf` saved as a `.pdf`) rather than flattening every
    // attachment to `octet-stream` -- only HTML and SVG, above, are forced
    // to that, because only they can act on their own once opened.
    let content_type = if sniffed != "application/octet-stream" {
        sniffed.to_string()
    } else if declared.is_empty() {
        "application/octet-stream".to_string()
    } else {
        declared
    };
    Ok(PartResponse { content_type, bytes, attachment: true, filename: found.filename.clone() })
}

/// Strips a leading UTF-8 byte-order mark and ASCII whitespace, so
/// `media::sniff_mime`'s offset-0 signatures see the same first real byte a
/// browser's own, far more lenient sniffer would. Deliberately local to this
/// module rather than a change to [`media::sniff_mime`] itself -- that
/// function's contract (match at offset 0, exactly) is right for the blob
/// route, which serves whatever bytes were actually stored; skipping ahead
/// is specific to *this* caller's reason for sniffing at all, which is
/// "decide whether this is safe to render inline," not "identify the file."
fn skip_bom_and_whitespace(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes).trim_ascii_start()
}

/// Whether a person would call this part an attachment: what gets a chip under a
/// message, and what its `has_attachments` flag says at sync, so the paperclip
/// and the chips cannot disagree.
///
/// [`Body::parts`] holds every leaf of the message, which is rather more than its
/// attachments. Left out:
///
/// * A cryptographic signature, which is nothing a person can read.
/// * A picture the body already shows -- a signature's logo, an image pasted
///   into the text. Sent with a name more often than not (Outlook's
///   `image001.png`), so it is told by the `cid:` reference to it.
/// * The message's own text. Its `text/plain` and `text/html` alternatives are
///   parts with no name, and so is a calendar invitation, which is drawn as its
///   own card. Any other nameless text is a file: a `text/csv` is not the body.
/// * A picture with a `Content-ID` and no name. Nobody attaches a file with no
///   name, so this is one meant for the body whose reference did not survive,
///   such as a tracking pixel the sanitiser removed.
///
/// What the sender marked as an attachment stays, and so does a named part with a
/// `Content-ID` that nothing refers to: Apple Mail gives an ordinary attachment
/// one, and leaving it out would hide the file.
pub(crate) fn is_attachment(
    part: &PartRef,
    html_sanitised: &str,
    message_id: MailMessageId,
) -> bool {
    let mime = part.mime_type.trim().to_ascii_lowercase();
    if matches!(
        mime.as_str(),
        "application/pgp-signature"
            | "application/pkcs7-signature"
            | "application/x-pkcs7-signature"
    ) {
        return false;
    }
    if let Some(cid) = part.cid.as_deref()
        && jatayu_mail::sanitize::references_part(html_sanitised, &message_id.to_string(), cid)
    {
        return false;
    }
    if part.attached {
        return true;
    }
    if part.filename.is_none()
        && matches!(mime.as_str(), "text/plain" | "text/html" | "text/calendar")
    {
        return false;
    }
    part.cid.is_none() || part.filename.is_some() || !mime.starts_with("image/")
}

fn find_part<'a>(body: &'a Body, identifier: &str) -> Option<&'a PartRef> {
    body.parts
        .iter()
        .find(|p| p.cid.as_deref() == Some(identifier))
        .or_else(|| identifier.parse::<usize>().ok().and_then(|i| body.parts.get(i)))
}

// ---- remote images ------------------------------------------------------

/// Is `message_id` allowed to load its remote images right now -- the
/// standing allow-list, or a one-off grant the caller already knows about
/// for this session (`Service::remote_images_allowed_once`, kept in memory
/// rather than in this function, because it is session state and this
/// module has no session of its own).
///
/// Called by a transport before [`body_document`] (to decide
/// `allow_remote`) and, independently, inside [`remote_image`] itself for
/// every actual fetch -- the two calls are deliberately not required to
/// agree: a person can click "show images" after a document has already
/// been rendered, and the next `mail/img` request must see that change
/// without the document being rebuilt first.
pub fn remote_images_allowed(
    vault: &Vault,
    message_id: MailMessageId,
    one_off_allowed: bool,
) -> CommandResult<bool> {
    if one_off_allowed {
        return Ok(true);
    }
    let message = vault.mail_message(message_id)?;
    let settings = vault.remote_image_settings()?;
    Ok(settings.allows(&message.from.email))
}

/// Largest remote image fetched. Generous for a photograph in a newsletter,
/// and finite for the reason every cap in this application is: a server
/// that never stops sending must not be believed.
const MAX_REMOTE_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// What this module sends instead of a name that would tell an image's host
/// which application, and which build of it, just asked -- see the module
/// docs on why the fetch happens through the app's own proxy at all. Not
/// blank: several image hosts refuse a request with no `User-Agent` at all
/// rather than answering it.
const REMOTE_IMAGE_USER_AGENT: &str = "Mozilla/5.0";

/// A transparent 1×1 PNG, the well-known 68-byte encoding of "nothing to
/// see here" every image-blocking tool answers with. Decoded once, from a
/// fixed constant checked by this module's own tests, rather than built
/// byte by byte inline.
const PLACEHOLDER_PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4nGNgAAIAAAUAAen63NgAAAAASUVORK5CYII=";

pub(crate) fn placeholder_pixel() -> PartResponse {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(PLACEHOLDER_PNG_BASE64)
        .expect("PLACEHOLDER_PNG_BASE64 is a fixed, valid constant -- see this module's tests");
    PartResponse { content_type: "image/png".to_string(), bytes, attachment: false, filename: None }
}

/// Are `bytes` the pixel a refused picture is answered with ([`remote_image`],
/// and the Feed's twin)? What a client that keeps pictures it was sent checks,
/// so a refusal never stands in for the real picture once it is allowed.
pub fn is_placeholder(bytes: &[u8]) -> bool {
    static PIXEL: LazyLock<Vec<u8>> = LazyLock::new(|| placeholder_pixel().bytes);
    bytes == PIXEL.as_slice()
}

/// Answers an `jatayu://mail/img/{token}` request (or the server's
/// equivalent) for `message_id`.
///
/// Three things happen, in order, and the order is the security of it.
/// First, permission: [`remote_images_allowed`], checked fresh on every call
/// rather than trusted from whatever a document was built with -- a person
/// can grant it after the frame already loaded, and the next request for
/// the same token must see that. Refused permission is not an error: it is
/// the same transparent pixel a blocked tracking pixel would have been,
/// which is what keeps a refusal indistinguishable, from the sender's side,
/// from an image that loaded normally -- nothing about *why* nothing was
/// fetched should be observable from outside this process, and there is
/// nothing to observe regardless, because nothing left it.
///
/// Second, the cache: a `RemoteImage` already carrying `cached_blob` is
/// served from the blob store and the network is never touched, which is
/// what makes reopening a message free.
///
/// Third, the fetch itself. Callers pass [`crate::http::public_client`], whose
/// resolver and redirect policy refuse private addresses at every hop, and
/// [`resolve_and_check`] refuses them once more before the request so the
/// error is a sentence rather than a transport failure,
/// [`MAX_REMOTE_IMAGE_BYTES`] behind [`crate::http::read_capped`], and the
/// result content-sniffed and refused unless it is a raster image. A
/// successful fetch is cached into the blob store and `Body::remote_images`
/// is updated to name it, in the same write, so the second person to open
/// the message -- or the same person reopening it -- pays for the fetch
/// exactly once.
///
/// `pictures` is the asking person's own [`RemotePictures`]: the fetches in
/// flight and the write-back queue are theirs and nobody else's.
pub(crate) async fn remote_image(
    pictures: &RemotePictures,
    vault: &Arc<Vault>,
    client: &reqwest::Client,
    message_id: MailMessageId,
    token: &str,
    one_off_allowed: bool,
) -> CommandResult<PartResponse> {
    remote_image_inner(pictures, vault, client, message_id, token, one_off_allowed, false).await
}

impl crate::service::Service {
    /// [`remote_image`] over this person's own fetches and write-backs.
    pub async fn remote_image(
        &self,
        vault: &Arc<Vault>,
        client: &reqwest::Client,
        message_id: MailMessageId,
        token: &str,
        one_off_allowed: bool,
    ) -> CommandResult<PartResponse> {
        remote_image(&self.state.mail_pictures, vault, client, message_id, token, one_off_allowed)
            .await
    }
}

/// The one door this module opens for a test to walk a real fetch through a
/// local server on `127.0.0.1` without weakening [`remote_image`] itself.
/// Only ever compiled into a test binary -- see [`resolve_and_check`] for
/// where `allow_loopback` actually changes anything.
#[cfg(test)]
async fn remote_image_allowing_loopback_for_test(
    vault: &Arc<Vault>,
    client: &reqwest::Client,
    message_id: MailMessageId,
    token: &str,
    one_off_allowed: bool,
) -> CommandResult<PartResponse> {
    remote_image_inner(&TEST_PICTURES, vault, client, message_id, token, one_off_allowed, true)
        .await
}

/// The state the tests share, as the process-wide statics once were: the
/// tests below look at it directly.
#[cfg(test)]
static TEST_PICTURES: LazyLock<RemotePictures> = LazyLock::new(RemotePictures::default);

enum Ready {
    Placeholder,
    Cached(Vec<u8>),
    Fetch { url: String },
}

/// What a shared fetch hands everyone who asked: the picture, and whether it is
/// still being kept -- when it is, whoever keeps it lets the fetch go once the
/// body says where it is, so nobody fetches it again in between.
#[derive(Clone)]
pub(crate) struct Fetched {
    pub(crate) bytes: Vec<u8>,
    pub(crate) keeping: bool,
}

/// A fetch somebody has started, shared with whoever else asks while it is out.
/// The frame asks for a message's pictures, and so does the window working out how
/// tall the frame should be, usually in the same moment. The sender's server should
/// see one request, and the same answer goes to both, a failure included. Held
/// while the fetch is out and, after one that brought a picture, until the
/// picture is kept.
pub(crate) type SharedFetch = Arc<tokio::sync::OnceCell<CommandResult<Fetched>>>;
pub(crate) type Fetches<K> = Mutex<HashMap<K, SharedFetch>>;

/// Join the fetch out for `key`, or start one with `fetch` -- which is handed
/// the shared fetch, to let go of once what it brought is kept. Let go here
/// otherwise: after a failure, or a picture somebody else had kept already.
pub(crate) async fn shared_fetch<K, F, Fut>(
    fetches: &Fetches<K>,
    key: K,
    fetch: F,
) -> CommandResult<Vec<u8>>
where
    K: Clone + Eq + Hash,
    F: FnOnce(SharedFetch) -> Fut,
    Fut: Future<Output = CommandResult<Fetched>>,
{
    let shared = fetches.lock().unwrap().entry(key.clone()).or_default().clone();
    let outcome = shared.get_or_init(|| fetch(shared.clone())).await.clone();
    if !matches!(outcome, Ok(Fetched { keeping: true, .. })) {
        let_go(fetches, &key, &shared);
    }
    outcome.map(|fetched| fetched.bytes)
}

/// Forget the fetch for `key`, unless a newer one has already taken its place.
pub(crate) fn let_go<K: Eq + Hash>(fetches: &Fetches<K>, key: &K, shared: &SharedFetch) {
    let mut fetches = fetches.lock().unwrap();
    if fetches.get(key).is_some_and(|held| Arc::ptr_eq(held, shared)) {
        fetches.remove(key);
    }
}

/// Pictures put in the blob store and waiting to be written into the body that
/// names them. A body is read, changed and saved whole, so two pictures of one
/// message saved apart would each forget the other was kept: they are written
/// one body at a time, and whatever of one body's arrived meanwhile in the
/// same write -- one read and one save for a newsletter's worth, not one each.
pub(crate) struct Keeping<K> {
    waiting: Mutex<HashMap<K, Vec<(String, BlobId)>>>,
    turn: tokio::sync::Mutex<()>,
}

impl<K: Copy + Eq + Hash> Default for Keeping<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + Eq + Hash> Keeping<K> {
    pub(crate) fn new() -> Self {
        Self { waiting: Mutex::default(), turn: tokio::sync::Mutex::const_new(()) }
    }

    /// Note that the picture `token` names under `key` is `blob`, and, on this
    /// caller's turn, have `write` write everything waiting for `key` (on the
    /// blocking pool). Returns once `token` is written, by this caller or one
    /// whose turn came first -- or that write failed.
    pub(crate) async fn keep(
        &self,
        key: K,
        token: String,
        blob: BlobId,
        write: impl FnOnce(Vec<(String, BlobId)>) -> CommandResult<()> + Send + 'static,
    ) -> CommandResult<()> {
        self.waiting.lock().unwrap().entry(key).or_default().push((token, blob));
        let _turn = self.turn.lock().await;
        let batch = self.waiting.lock().unwrap().remove(&key).unwrap_or_default();
        if batch.is_empty() {
            return Ok(());
        }
        blocking(move || write(batch)).await
    }
}

/// Messages whose pictures a test is holding back from being kept, to look at
/// what happens in between.
#[cfg(test)]
static HELD: LazyLock<Mutex<std::collections::HashSet<MailMessageId>>> =
    LazyLock::new(Mutex::default);

/// The fetch itself. Looks once more first: this may have been decided on just as
/// somebody else's fetch was kept.
#[allow(clippy::too_many_arguments)] // the person's pictures joined the seven it had
async fn fetch_once(
    pictures: &RemotePictures,
    vault: &Arc<Vault>,
    client: &reqwest::Client,
    message_id: MailMessageId,
    token: &str,
    url: String,
    allow_loopback: bool,
    shared: SharedFetch,
) -> CommandResult<Fetched> {
    let cached = {
        let vault = vault.clone();
        let token = token.to_string();
        blocking(move || {
            let body = vault.body(message_id)?;
            match body.remote_images.iter().find(|r| r.token == token).and_then(|r| r.cached_blob) {
                Some(blob) => Ok(Some(vault.with_store(|s| s.get_blob(blob))?)),
                None => Ok(None),
            }
        })
        .await?
    };
    if let Some(bytes) = cached {
        return Ok(Fetched { bytes, keeping: false });
    }
    let fetched = fetch_remote_image(client, &url, allow_loopback).await?;
    keep_later(pictures, vault, message_id, token.to_string(), fetched.clone(), shared);
    Ok(Fetched { bytes: fetched, keeping: true })
}

/// Keep a fetched picture -- into the blob store, then into its message's body
/// -- and only then let its fetch go. Behind the response rather than in front
/// of it: the picture is shown as soon as it arrives, and the writing, a body's
/// read and save and the fsyncs of both, follows. Best effort: a vault that
/// cannot be written still showed the picture, and pays for it next time.
fn keep_later(
    pictures: &RemotePictures,
    vault: &Arc<Vault>,
    message_id: MailMessageId,
    token: String,
    bytes: Vec<u8>,
    shared: SharedFetch,
) {
    let vault = vault.clone();
    let fetching = pictures.fetching.clone();
    let keeping = pictures.keeping.clone();
    tokio::spawn(async move {
        #[cfg(test)]
        while HELD.lock().unwrap().contains(&message_id) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let kept = async {
            let stored = vault.clone();
            let blob = blocking(move || Ok(stored.put_blob(&bytes)?)).await?;
            keeping
                .keep(*message_id.as_uuid(), token.clone(), blob, move |batch| {
                    let mut body = vault.body(message_id)?;
                    for (token, blob) in batch {
                        if let Some(entry) =
                            body.remote_images.iter_mut().find(|r| r.token == token)
                        {
                            entry.cached_blob = Some(blob);
                        }
                    }
                    vault.save_body(&body)?;
                    Ok(())
                })
                .await
        }
        .await;
        if let Err(e) = kept {
            tracing::info!(error = %e, "could not keep a message's picture");
        }
        let_go(&fetching, &(*message_id.as_uuid(), token), &shared);
    });
}

async fn remote_image_inner(
    pictures: &RemotePictures,
    vault: &Arc<Vault>,
    client: &reqwest::Client,
    message_id: MailMessageId,
    token: &str,
    one_off_allowed: bool,
    allow_loopback: bool,
) -> CommandResult<PartResponse> {
    let plan = {
        let vault = vault.clone();
        let token = token.to_string();
        blocking(move || {
            if !remote_images_allowed(&vault, message_id, one_off_allowed)? {
                return Ok(Ready::Placeholder);
            }
            let body = vault.body(message_id)?;
            let Some(found) = body.remote_images.iter().find(|r| r.token == token) else {
                return Err(CommandError::new(codes::NOT_FOUND, "no such remote image"));
            };
            if let Some(blob) = found.cached_blob {
                let bytes = vault.with_store(|s| s.get_blob(blob))?;
                return Ok(Ready::Cached(bytes));
            }
            Ok(Ready::Fetch { url: found.original_url.clone() })
        })
        .await?
    };

    let bytes = match plan {
        Ready::Placeholder => return Ok(placeholder_pixel()),
        Ready::Cached(bytes) => bytes,
        Ready::Fetch { url } => {
            shared_fetch(&pictures.fetching, (*message_id.as_uuid(), token.to_string()), |shared| {
                fetch_once(pictures, vault, client, message_id, token, url, allow_loopback, shared)
            })
            .await?
        }
    };

    let content_type = media::sniff_mime(&bytes).to_string();
    Ok(PartResponse { content_type, bytes, attachment: false, filename: None })
}

pub(crate) async fn fetch_remote_image(
    client: &reqwest::Client,
    url: &str,
    allow_loopback: bool,
) -> CommandResult<Vec<u8>> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| CommandError::new(codes::INVALID, "that is not a web address"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(CommandError::new(codes::FORBIDDEN, "only http and https images are fetched"));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| CommandError::new(codes::INVALID, "that address has no host"))?;
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| CommandError::new(codes::INVALID, "that address has no port"))?;

    resolve_and_check(host, port, allow_loopback).await?;

    let response = client
        .get(parsed)
        .header(reqwest::header::ACCEPT, "image/*")
        .header(reqwest::header::USER_AGENT, REMOTE_IMAGE_USER_AGENT)
        .send()
        .await
        .map_err(|e| {
            CommandError::new(
                codes::NETWORK,
                format!("the image could not be fetched: {}", http::strip_url(&e.to_string())),
            )
        })?;

    if !response.status().is_success() {
        return Err(CommandError::new(
            codes::NETWORK,
            format!("the image server answered {}", response.status()),
        ));
    }

    let bytes = http::read_capped(response, MAX_REMOTE_IMAGE_BYTES, || {
        format!(
            "that image is larger than {} MB, which is more than this application will fetch",
            MAX_REMOTE_IMAGE_BYTES / 1_048_576
        )
    })
    .await?;

    let mime = media::sniff_mime(&bytes);
    if !mime.starts_with("image/") || mime == "image/svg+xml" {
        return Err(CommandError::new(
            codes::NOT_AN_IMAGE,
            "that address did not return a picture, so nothing has been shown",
        ));
    }
    Ok(bytes)
}

/// Resolves `host` and refuses to go on if any answer is a private,
/// link-local or loopback address -- the wall against SSRF the plan's
/// "Build" section asks for by name: a message can name any URL it likes,
/// including one that resolves to this machine's own loopback interface or
/// to an address on whatever network this process happens to be running on,
/// and answering that request the normal way would let a message probe a
/// person's home router or a work laptop's internal services from inside an
/// application that is supposed to make only the request the person chose.
///
/// `allow_loopback` is always `false` in this module's own production
/// callers -- see [`remote_image`] -- and exists only so that
/// [`remote_image_allowing_loopback_for_test`] can point a real fetch at a
/// test server bound to `127.0.0.1` without weakening the check every other
/// caller relies on.
async fn resolve_and_check(host: &str, port: u16, allow_loopback: bool) -> CommandResult<()> {
    // `Url::host_str` hands back an IPv6 literal host with its brackets
    // still on (`"[::1]"`), because that is the slice of the URL's own
    // serialisation, brackets included -- `crate::http`'s redirect policy
    // already strips them for the identical reason before parsing. Left on,
    // `lookup_host` cannot parse `"[::1]"` as an address or resolve it as a
    // name, so it always errors -- failing closed, never open, but it also
    // means this branch of the SSRF filter below never actually ran for an
    // IPv6 literal: every one was refused for looking unresolvable, not for
    // being private.
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let addrs = tokio::net::lookup_host((host, port)).await.map_err(|_| {
        CommandError::new(codes::NETWORK, "that image's address could not be resolved")
    })?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if crate::http::is_forbidden_address(addr.ip(), allow_loopback) {
            return Err(CommandError::new(
                codes::FORBIDDEN,
                "that address points at a private network and will not be fetched",
            ));
        }
    }
    if !saw_any {
        return Err(CommandError::new(
            codes::NETWORK,
            "that image's address did not resolve to anything",
        ));
    }
    Ok(())
}

// ---- the standing allow-list ---------------------------------------------

/// Adds `sender` and/or `domain` to the standing, sealed allow-list --
/// `domains::mailview::allow_remote_images`' wrapper for the persisted half
/// of that command. The one-off, per-message grant the same command can
/// also express is deliberately not here: it lives in memory, on
/// [`crate::service::Service`], because it must not outlive the session
/// that granted it.
pub fn allow_remote_images(
    vault: &Vault,
    sender: Option<&str>,
    domain: Option<&str>,
) -> CommandResult<()> {
    let mut settings = vault.remote_image_settings()?;
    if let Some(sender) = sender {
        settings.allow_sender(sender);
    }
    if let Some(domain) = domain {
        settings.allow_domain(domain);
    }
    vault.save_remote_image_settings(&settings)?;
    Ok(())
}

pub fn list_remote_image_allowances(vault: &Vault) -> CommandResult<RemoteImageSettings> {
    Ok(vault.remote_image_settings()?)
}

pub fn revoke_remote_image_allowance(
    vault: &Vault,
    sender: Option<&str>,
    domain: Option<&str>,
) -> CommandResult<()> {
    let mut settings = vault.remote_image_settings()?;
    settings.revoke(sender, domain);
    vault.save_remote_image_settings(&settings)?;
    Ok(())
}

/// One person's remote pictures being fetched, and their write-back queue.
///
/// Held per `Service` in [`crate::userstate::UserState`] -- one for mail
/// bodies and one for Feed stories, so a message's picture and a story's never
/// meet. Keyed by the message's or story's id as a plain UUID, which is how the
/// two kinds share the one type: the ids are random, so they cannot collide.
/// Per person, because [`Keeping::keep`] takes a turn that serialises every
/// body write that goes through it: a turn shared by everyone on a server would
/// make one person's slow disk everybody's wait.
#[derive(Default)]
pub struct RemotePictures {
    /// Fetches out, shared with whoever else asks meanwhile.
    pub(crate) fetching: Arc<Fetches<(uuid::Uuid, String)>>,
    /// Pictures waiting to be written into their body, a body at a time.
    pub(crate) keeping: Arc<Keeping<uuid::Uuid>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::AccountId;
    use jatayu_core::mail::{
        Address, CategorySource, Mailbox, MailboxRole, Message, MessageFlags, PartRef, RemoteImage,
    };
    use jatayu_core::packstore::PackRef;
    use jatayu_core::store::mail::IngestMessage;

    fn test_vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = jatayu_core::VaultConfig {
            password: Some("correct horse battery".into()),
            kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
            ..Default::default()
        };
        let vault = jatayu_vault::create(dir.path(), cfg).unwrap();
        (dir, vault)
    }

    use jiff::Timestamp;

    /// A message with no meaningful pack address -- every test here reads
    /// a message's headers and its `Body`, never its raw bytes in the pack
    /// store, so an empty [`PackRef`] is a fine stand-in.
    fn fresh_message(account: AccountId, from: &str) -> Message {
        let id = MailMessageId::new();
        Message {
            id,
            account_id: account,
            thread_id: jatayu_core::id::ThreadId::new(),
            message_id_header: format!("<{id}@mailview.example>"),
            date: Timestamp::now(),
            from: Address::bare(from),
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            reply_to: Vec::new(),
            subject: "hi".into(),
            snippet: String::new(),
            flags: MessageFlags::default(),
            labels: Vec::new(),
            has_attachments: false,
            size: 0,
            category: None,
            category_source: CategorySource::Rules,
            pack: PackRef {
                account: account.to_string(),
                pack: jatayu_core::id::PackId::new(),
                offset: 0,
                len: 0,
            },
            gmail: None,
            invite: None,
            unsubscribe: None,
        }
    }

    fn seeded_message(vault: &Vault, from: &str, html: &str, text: &str) -> MailMessageId {
        let account = AccountId::new();
        let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
        vault.save_mailbox(&mailbox).unwrap();
        let message = fresh_message(account, from);
        vault
            .ingest_mail(
                account,
                vec![IngestMessage { message: message.clone(), mailbox: mailbox.id, uid: 1 }],
            )
            .unwrap();
        let body = Body {
            message_id: message.id,
            html_sanitised: html.to_string(),
            text: text.to_string(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        vault.save_body(&body).unwrap();
        message.id
    }

    /// What a browser on web access relies on: `allowWebOrigin` in
    /// `ui/src/lib/mailview.ts` adds the page's own origin to this document's
    /// `img-src`, which it finds inside the CSP meta tag -- the address a
    /// body's pictures are rewritten to in a browser is not one of the two
    /// origins named here. Reword the policy freely; keep it in that tag,
    /// with an `img-src`, or every picture in a browser goes blank.
    #[test]
    fn the_csp_is_in_a_meta_tag_with_an_img_src_a_browser_can_extend() {
        let doc = page("<p>hi</p>", "");
        let tag = "<meta http-equiv=\"Content-Security-Policy\" content=\"";
        let start = doc.find(tag).expect("the CSP meta tag") + tag.len();
        let content = &doc[start..start + doc[start..].find('"').expect("the attribute's end")];
        assert!(content.contains("img-src "), "{content}");
    }

    #[test]
    fn a_body_document_never_contains_script_and_always_carries_the_csp() {
        // Run through the real sync-time sanitiser first -- exactly what a
        // message's `html_sanitised` is in production -- so this test
        // exercises the whole pipeline rather than assuming `body_document`
        // re-sanitises anything itself. It does not: see this module's own
        // docs on why sanitising once, at sync, is the point.
        let sanitised = jatayu_mail::sanitize::sanitize(
            r#"<p onclick="x">hi</p><script>alert(1)</script>"#,
            &jatayu_mail::sanitize::Rewrite::new("msg-1@example.com"),
        );
        assert!(!sanitised.html.to_ascii_lowercase().contains("<script"));

        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", &sanitised.html, "");
        let doc = body_document(&vault, id, false).unwrap();
        assert!(!doc.html.to_ascii_lowercase().contains("<script"), "{}", doc.html);
        assert!(doc.html.contains("Content-Security-Policy"));
        assert!(doc.html.contains("default-src 'none'"));
    }

    /// A body stored while the application had a former name still names
    /// that name's scheme. The document served draws its pictures from
    /// today's -- the only one its CSP allows -- so mail synced before
    /// either rename does not open with every picture blank.
    #[test]
    fn a_body_stored_under_a_former_name_is_served_in_the_current_scheme() {
        let (_dir, vault) = test_vault();
        let stored = concat!(
            r#"<p>Hi</p><img src="karmayoga://mail/img/m/a">"#,
            r#"<img src="everyday://mail/part/m/1">"#,
        );
        let id = seeded_message(&vault, "a@example.com", stored, "");
        let doc = body_document(&vault, id, false).unwrap();
        assert!(doc.html.contains("jatayu://mail/img/m/a"), "{}", doc.html);
        assert!(doc.html.contains("jatayu://mail/part/m/1"), "{}", doc.html);
        assert!(
            !doc.html.contains("karmayoga:") && !doc.html.contains("everyday:"),
            "{}",
            doc.html
        );
    }

    #[test]
    fn plain_text_is_escaped() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "", "<b>not bold</b> & friends");
        let doc = body_document(&vault, id, false).unwrap();
        assert!(!doc.html.contains("<b>not bold</b>"));
        assert!(doc.html.contains("&lt;b&gt;not bold&lt;/b&gt;"));
        assert!(doc.html.contains("&amp; friends"));
    }

    #[test]
    fn a_plain_text_link_is_linkified() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "", "see https://example.com/x for it");
        let doc = body_document(&vault, id, false).unwrap();
        assert!(doc.html.contains(
            r#"<a href="https://example.com/x" rel="noopener noreferrer">https://example.com/x</a>"#
        ));
    }

    /// Finding 8: a plain-text message's own links must carry the same
    /// `rel="noopener noreferrer"` ammonia already adds to every `<a>` in an
    /// HTML body -- see `jatayu-mail::sanitize`'s module docs -- so which
    /// rendering path a message takes is not also a difference in what a
    /// clicked link's opened tab can reach back into.
    #[test]
    fn a_plain_text_link_carries_rel_noopener_noreferrer() {
        let out = linkify("visit https://example.com/x now");
        assert!(out.contains(r#"rel="noopener noreferrer""#), "{out}");
    }

    #[test]
    fn quoted_text_is_collapsed_behind_details() {
        let (_dir, vault) = test_vault();
        let account = AccountId::new();
        let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
        vault.save_mailbox(&mailbox).unwrap();
        let message = fresh_message(account, "a@example.com");
        vault
            .ingest_mail(
                account,
                vec![IngestMessage { message: message.clone(), mailbox: mailbox.id, uid: 1 }],
            )
            .unwrap();
        let text = "Sure thing.\n\n> the original message";
        let quote_start = text.find("> the original message").unwrap() as u32;
        let body = Body {
            message_id: message.id,
            html_sanitised: String::new(),
            text: text.to_string(),
            quoted_ranges: vec![(quote_start, text.len() as u32)],
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        vault.save_body(&body).unwrap();

        let doc = body_document(&vault, message.id, false).unwrap();
        assert!(doc.html.contains("<details>"));
        assert!(doc.html.contains("the original message"));
        // The unquoted line sits outside any `<details>`.
        let before_details = doc.html.split("<details>").next().unwrap();
        assert!(before_details.contains("Sure thing."));
    }

    #[test]
    fn a_part_refuses_html_inline() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        let blob = vault.put_blob(b"<script>alert(1)</script>").unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: Some("evil".into()),
            filename: Some("evil.html".into()),
            mime_type: "text/html".into(),
            size: 10,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "evil").unwrap();
        assert_eq!(served.content_type, "application/octet-stream");
        assert!(served.attachment);
    }

    #[test]
    fn a_part_refuses_svg_inline() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        let blob =
            vault.put_blob(br#"<svg onload="alert(1)"><script>alert(2)</script></svg>"#).unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: Some("evil.svg".into()),
            filename: Some("evil.svg".into()),
            mime_type: "image/svg+xml".into(),
            size: 10,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "evil.svg").unwrap();
        assert_eq!(served.content_type, "application/octet-stream");
        assert!(served.attachment);
    }

    /// Finding 7, half one: an SVG whose bytes start with something other
    /// than `<svg` at offset 0 -- here, a UTF-8 BOM, the shape a real export
    /// tool routinely produces -- must still not be served as
    /// `image/svg+xml` just because that is what the sender declared it as.
    /// Before this fix, `sniff_mime` (offset-0 only) missed it, and the
    /// declared type was never checked for `image/svg+xml` at all, so this
    /// fell all the way through to being served as the sender's own claimed
    /// type.
    #[test]
    fn a_bom_prefixed_svg_is_still_refused_inline() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"<svg onload="alert(1)"></svg>"#);
        let blob = vault.put_blob(&bytes).unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: Some("evil.svg".into()),
            filename: Some("evil.svg".into()),
            mime_type: "image/svg+xml".into(),
            size: bytes.len() as u64,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "evil.svg").unwrap();
        assert_eq!(served.content_type, "application/octet-stream");
        assert!(served.attachment);
    }

    /// Finding 7, half two: even when sniffing genuinely fails (arbitrary
    /// bytes, nothing recognisable), a part *declared* `image/svg+xml` must
    /// not be served under that declared type -- only octet-stream is safe
    /// for a claim this module cannot verify.
    #[test]
    fn a_declared_svg_with_unrecognisable_bytes_is_still_refused_its_declared_type() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        let blob = vault.put_blob(b"not actually svg content").unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: Some("weird.svg".into()),
            filename: Some("weird.svg".into()),
            mime_type: "image/svg+xml".into(),
            size: 10,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "weird.svg").unwrap();
        assert_eq!(served.content_type, "application/octet-stream");
        assert!(served.attachment);
    }

    #[test]
    fn a_part_serves_a_safe_image_inline() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        // A minimal PNG header is enough for `sniff_mime` to recognise it.
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0u8; 16]);
        let blob = vault.put_blob(&png).unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: Some("logo".into()),
            filename: None,
            mime_type: "image/png".into(),
            size: png.len() as u64,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "logo").unwrap();
        assert_eq!(served.content_type, "image/png");
        assert!(!served.attachment);
    }

    #[test]
    fn a_part_is_addressable_by_index_when_it_has_no_content_id() {
        let (_dir, vault) = test_vault();
        let id = seeded_message(&vault, "a@example.com", "<p>hi</p>", "hi");
        let blob = vault.put_blob(b"some file").unwrap();
        let mut body = vault.body(id).unwrap();
        body.parts.push(PartRef {
            cid: None,
            filename: Some("notes.txt".into()),
            mime_type: "text/plain".into(),
            size: 9,
            blob: Some(blob),
            attached: false,
        });
        vault.save_body(&body).unwrap();

        let served = part(&vault, id, "0").unwrap();
        assert!(served.attachment);
        assert_eq!(served.filename.as_deref(), Some("notes.txt"));
    }

    // ---- remote-image permission and the placeholder ----------------------

    fn seeded_with_remote_image(
        vault: &Vault,
        from: &str,
        image_url: &str,
    ) -> (MailMessageId, String) {
        let id = seeded_message(vault, from, "<img src=\"jatayu://mail/img/tok\">", "");
        let mut body = vault.body(id).unwrap();
        let token = "tok".to_string();
        body.remote_images.push(RemoteImage {
            original_url: image_url.to_string(),
            token: token.clone(),
            cached_blob: None,
        });
        vault.save_body(&body).unwrap();
        (id, token)
    }

    #[tokio::test]
    async fn a_remote_image_is_refused_without_permission() {
        let (_dir, vault) = test_vault();
        let vault = std::sync::Arc::new(vault);
        let (id, token) =
            seeded_with_remote_image(&vault, "a@example.com", "https://example.com/x.png");
        let client = http::client().unwrap();
        let served = remote_image(&TEST_PICTURES, &vault, client, id, &token, false).await.unwrap();
        // Refused permission answers with the placeholder, not an error --
        // see `remote_image`'s own docs on why a refusal must not be
        // distinguishable from an ordinary blocked image.
        assert_eq!(served.content_type, "image/png");
        assert_eq!(served.bytes.len(), 68);
    }

    #[tokio::test]
    async fn a_remote_image_is_allowed_once_permitted() {
        let server = spawn_test_image_server().await;
        let (_dir, vault) = test_vault();
        let vault = std::sync::Arc::new(vault);
        let (id, token) = seeded_with_remote_image(
            &vault,
            "a@example.com",
            &format!("http://{}/x.png", server.addr),
        );
        let client = http::client().unwrap();

        let served = remote_image_allowing_loopback_for_test(&vault, client, id, &token, true)
            .await
            .unwrap();
        assert_eq!(served.content_type, "image/png");
        assert_eq!(server.hits(), 1);

        // A second request is served from the cache and never reaches the
        // test server again.
        let _ = remote_image_allowing_loopback_for_test(&vault, client, id, &token, true)
            .await
            .unwrap();
        assert_eq!(server.hits(), 1, "a cached image must not be refetched");
    }

    #[tokio::test]
    async fn an_oversize_response_is_aborted() {
        let server = spawn_test_oversize_server().await;
        let (_dir, vault) = test_vault();
        let vault = std::sync::Arc::new(vault);
        let (id, token) = seeded_with_remote_image(
            &vault,
            "a@example.com",
            &format!("http://{}/big.png", server.addr),
        );
        let client = http::client().unwrap();

        let err = remote_image_allowing_loopback_for_test(&vault, client, id, &token, true)
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::TOO_LARGE);
    }

    // ---- SSRF -----------------------------------------------------------

    #[test]
    fn loopback_and_private_addresses_are_forbidden() {
        let forbidden = [
            "127.0.0.1",
            "127.5.5.5",
            "10.0.0.1",
            "10.255.255.255",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fc00::1",
        ];
        for addr in forbidden {
            let ip: std::net::IpAddr = addr.parse().unwrap();
            assert!(crate::http::is_forbidden_address(ip, false), "{addr} should be forbidden");
        }
    }

    #[test]
    fn ordinary_public_addresses_are_allowed() {
        let allowed = ["93.184.216.34", "8.8.8.8", "2001:4860:4860::8888"];
        for addr in allowed {
            let ip: std::net::IpAddr = addr.parse().unwrap();
            assert!(!crate::http::is_forbidden_address(ip, false), "{addr} should be allowed");
        }
    }

    /// Finding 9's `mail/view.rs` half: an IPv6 literal host arrives from
    /// `Url::host_str` with its brackets still on (`"[::1]"`), and without
    /// stripping them `lookup_host` cannot resolve it at all -- this would
    /// have failed with a `NETWORK` error ("could not be resolved") every
    /// time, never actually reaching `is_forbidden_address` to answer
    /// `FORBIDDEN`. This asserts it is `FORBIDDEN`, not just "an error",
    /// which is what proves the brackets were stripped before resolution.
    #[tokio::test]
    async fn a_bracketed_ipv6_loopback_literal_is_recognised_as_forbidden() {
        let err = resolve_and_check("[::1]", 80, false).await.unwrap_err();
        assert_eq!(err.code, codes::FORBIDDEN, "got {err:?}");
    }

    #[test]
    fn the_loopback_override_only_ever_lifts_loopback_itself() {
        let loopback: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        assert!(!crate::http::is_forbidden_address(loopback, true));
        let private: std::net::IpAddr = "10.0.0.1".parse().unwrap();
        assert!(
            crate::http::is_forbidden_address(private, true),
            "the override must not also lift private ranges"
        );
    }

    #[test]
    fn the_placeholder_pixel_decodes_to_a_valid_small_png() {
        let placeholder = placeholder_pixel();
        assert_eq!(placeholder.content_type, "image/png");
        assert!(placeholder.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn remote_image_settings_allows_by_sender_and_by_domain() {
        let mut settings = RemoteImageSettings::default();
        settings.allow_sender("Newsletter@Example.com");
        settings.allow_domain("trusted.example");
        assert!(settings.allows("newsletter@example.com"));
        assert!(settings.allows("anyone@trusted.example"));
        assert!(settings.allows("anyone@mail.trusted.example"));
        assert!(!settings.allows("anyone@evil-trusted.example"));
        assert!(!settings.allows("stranger@example.org"));
    }

    // ---- asking twice at once ---------------------------------------------

    /// The frame and the window working out how tall to make it ask for a picture
    /// in the same moment. A slow server, so the two really do overlap.
    async fn spawn_slow_test_server(status: u16) -> TestServer {
        spawn_test_server(move |hits| {
            hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(100));
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            png.extend_from_slice(&[0u8; 16]);
            response(status, "image/png", &png)
        })
        .await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_asking_at_once_is_one_request_to_the_senders_server() {
        let server = spawn_slow_test_server(200).await;
        let (_dir, vault) = test_vault();
        let vault = Arc::new(vault);
        let url = format!("http://{}/x.png", server.addr);
        let (id, token) = seeded_with_remote_image(&vault, "a@example.com", &url);
        let client = http::client().unwrap();

        let (first, second) = tokio::join!(
            remote_image_allowing_loopback_for_test(&vault, client, id, &token, true),
            remote_image_allowing_loopback_for_test(&vault, client, id, &token, true),
        );

        assert_eq!(first.unwrap().bytes, second.unwrap().bytes);
        assert_eq!(server.hits(), 1);
        kept(id).await;
        assert!(vault.body(id).unwrap().remote_images[0].cached_blob.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_asking_at_once_share_a_failure_too() {
        let server = spawn_slow_test_server(404).await;
        let (_dir, vault) = test_vault();
        let vault = Arc::new(vault);
        let url = format!("http://{}/x.png", server.addr);
        let (id, token) = seeded_with_remote_image(&vault, "a@example.com", &url);
        let client = http::client().unwrap();

        let (first, second) = tokio::join!(
            remote_image_allowing_loopback_for_test(&vault, client, id, &token, true),
            remote_image_allowing_loopback_for_test(&vault, client, id, &token, true),
        );

        assert!(first.is_err() && second.is_err());
        assert_eq!(server.hits(), 1);
        // Nothing to keep, so let go at once.
        assert!(
            TEST_PICTURES
                .fetching
                .lock()
                .unwrap()
                .keys()
                .all(|(message, _)| *message != *id.as_uuid())
        );
    }

    /// A body is read, changed and saved whole, so without a turn each of these
    /// forgets the other was cached, and the next open fetches it again.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_pictures_of_one_message_arriving_together_are_both_remembered() {
        let server = spawn_test_image_server().await;
        let (_dir, vault) = test_vault();
        let vault = Arc::new(vault);
        let url = format!("http://{}/x.png", server.addr);
        let (id, token) = seeded_with_remote_image(&vault, "a@example.com", &url);
        let mut body = vault.body(id).unwrap();
        for other in 0..8 {
            body.remote_images.push(RemoteImage {
                original_url: format!("{url}?{other}"),
                token: format!("tok{other}"),
                cached_blob: None,
            });
        }
        vault.save_body(&body).unwrap();
        let client = http::client().unwrap();

        let tokens: Vec<String> =
            std::iter::once(token).chain((0..8).map(|n| format!("tok{n}"))).collect();
        let asked = tokens
            .iter()
            .map(|t| remote_image_allowing_loopback_for_test(&vault, client, id, t, true));
        for served in futures::future::join_all(asked).await {
            served.unwrap();
        }

        kept(id).await;
        let body = vault.body(id).unwrap();
        assert!(body.remote_images.iter().all(|r| r.cached_blob.is_some()));
    }

    /// Keeping a picture -- the blob's fsync, the body's read and save -- is
    /// behind the response, not in front of it; and while it is under way, a
    /// picture asked for again joins the fetch that brought it rather than
    /// going back to the sender's server.
    #[tokio::test(flavor = "multi_thread")]
    async fn pictures_are_answered_before_they_are_kept_and_fetched_once_all_the_same() {
        let server = spawn_test_image_server().await;
        let (_dir, vault) = test_vault();
        let vault = Arc::new(vault);
        let url = format!("http://{}/x.png", server.addr);
        let (id, token) = seeded_with_remote_image(&vault, "a@example.com", &url);
        let mut body = vault.body(id).unwrap();
        for other in 0..9 {
            body.remote_images.push(RemoteImage {
                original_url: format!("{url}?{other}"),
                token: format!("tok{other}"),
                cached_blob: None,
            });
        }
        vault.save_body(&body).unwrap();
        let client = http::client().unwrap();
        let tokens: Vec<String> =
            std::iter::once(token).chain((0..9).map(|n| format!("tok{n}"))).collect();

        HELD.lock().unwrap().insert(id);
        let asked = tokens
            .iter()
            .map(|t| remote_image_allowing_loopback_for_test(&vault, client, id, t, true));
        for served in futures::future::join_all(asked).await {
            assert_eq!(served.unwrap().content_type, "image/png");
        }
        assert_eq!(server.hits(), 10, "ten pictures, one request each");
        assert!(
            vault.body(id).unwrap().remote_images.iter().all(|r| r.cached_blob.is_none()),
            "answered before any of them was kept"
        );
        // Asked again while they are still being kept: no second request.
        let again = remote_image_allowing_loopback_for_test(&vault, client, id, &tokens[3], true);
        assert_eq!(again.await.unwrap().content_type, "image/png");
        assert_eq!(server.hits(), 10);

        HELD.lock().unwrap().remove(&id);
        kept(id).await;
        assert!(vault.body(id).unwrap().remote_images.iter().all(|r| r.cached_blob.is_some()));
        for t in &tokens {
            remote_image_allowing_loopback_for_test(&vault, client, id, t, true).await.unwrap();
        }
        assert_eq!(server.hits(), 10, "kept pictures are not fetched again");
    }

    /// Until every picture of `id` that was fetched has been kept: its fetches
    /// are let go only once the body says where the picture is.
    async fn kept(id: MailMessageId) {
        for _ in 0..1000 {
            if TEST_PICTURES
                .fetching
                .lock()
                .unwrap()
                .keys()
                .all(|(message, _)| *message != *id.as_uuid())
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("the pictures of {id} were never kept");
    }

    /// Two people's pictures are two sets of state: a fetch one has out is not
    /// one the other joins.
    #[test]
    fn each_person_has_their_own_fetches() {
        let (mine, theirs) = (RemotePictures::default(), RemotePictures::default());
        mine.fetching.lock().unwrap().insert((uuid::Uuid::nil(), "t".into()), Default::default());
        assert_eq!(mine.fetching.lock().unwrap().len(), 1);
        assert!(theirs.fetching.lock().unwrap().is_empty());
    }

    #[test]
    fn only_the_refusal_pixel_is_the_placeholder() {
        assert!(is_placeholder(&placeholder_pixel().bytes));
        assert!(!is_placeholder(b"\x89PNG\r\n\x1a\n"));
        assert!(!is_placeholder(&[]));
    }

    // ---- a tiny local HTTP server, for the fetch tests above -------------

    struct TestServer {
        addr: std::net::SocketAddr,
        hits: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl TestServer {
        fn hits(&self) -> usize {
            self.hits.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    async fn spawn_test_image_server() -> TestServer {
        spawn_test_server(|hits| {
            hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            png.extend_from_slice(&[0u8; 16]);
            response(200, "image/png", &png)
        })
        .await
    }

    async fn spawn_test_oversize_server() -> TestServer {
        spawn_test_server(|hits| {
            hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut body = b"\x89PNG\r\n\x1a\n".to_vec();
            body.extend(std::iter::repeat_n(0u8, MAX_REMOTE_IMAGE_BYTES + 1));
            response(200, "image/png", &body)
        })
        .await
    }

    fn response(status: u16, content_type: &str, body: &[u8]) -> Vec<u8> {
        let reason = if status == 200 { "OK" } else { "Error" };
        let mut out = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    /// A one-shot-per-connection HTTP server on `127.0.0.1`, just capable
    /// enough to answer the fetch tests above: it reads (and discards) one
    /// request line and its headers, then writes whatever `handler` built.
    async fn spawn_test_server(
        handler: impl Fn(&Arc<std::sync::atomic::AtomicUsize>) -> Vec<u8> + Send + Sync + 'static,
    ) -> TestServer {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_task = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let hits = hits_task.clone();
                let out = handler(&hits);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    // Best-effort: read whatever the client sent so far and
                    // move on: this is a test double, not a parser.
                    let _ = socket.read(&mut buf).await;
                    let _ = socket.write_all(&out).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        TestServer { addr, hits }
    }
}
