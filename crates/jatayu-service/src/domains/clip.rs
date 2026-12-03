//! Clipping from the browser: a link put on the Library's Articles shelf to
//! read later, and a web page kept as a note. What the browser extension's
//! "Save to Library" and "Save as note" call, through the loopback listener
//! or a sharing server (`jatayu_server::extension`). See
//! `docs/plans/browser-extension.md`, "Clipping".
//!
//! Both are under [`Scope::Clip`](crate::ctx::Scope::Clip), which writes and
//! never reads: neither answers with anything but the id it made and the
//! title it gave, so a token that leaks from a browser profile learns nothing
//! of the shelf or the notes.
//!
//! # What is a stranger's here
//!
//! Everything the extension sends -- the address, the page, what the page
//! says its title and author are -- came from a web page. A note made from it
//! is [`NoteOrigin::Web`](jatayu_core::note::NoteOrigin::Web), so the
//! assistant reads it as it reads a page (fenced, arming the taint), never as
//! the person's own words. The page's HTML is never kept as HTML: the article
//! is found in it, sanitised as the Feed sanitises a story, and turned into
//! the note's rich text -- pictures become links, nothing is fetched.

use crate::command;
use crate::ctx::Ctx;
use crate::domains::news::{articles_shelf, same_address};
use crate::error::{CommandError, CommandResult, codes};
use crate::news::{extract, sanitize};
use crate::service::{Service, blocking};
use jatayu_core::id::{ItemId, NoteId, StoryId};
use jatayu_core::library::Item;
use jatayu_core::news::{BodyOrigin, NewsImage};
use jatayu_core::note::{MAX_TITLE_BYTES, Note, NoteOrigin};
use jatayu_core::richtext::RichDoc;
use jatayu_core::store::library::ItemQuery;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The longest address `clip_link` and `clip_page` take, in bytes. Browsers
/// allow more; an address this long is a page carrying its state in the URL,
/// and the Feed's canonical form would not make it one item anyway.
const MAX_URL_BYTES: usize = 2048;

/// The most of a link's title, author, publication or summary kept, in
/// characters. A page can say anything about itself.
const MAX_FIELD_CHARS: usize = 500;

/// The most of a page's HTML `clip_page` reads. A page past this is an
/// application, not an article.
pub const MAX_PAGE_HTML_BYTES: usize = 6 * 1024 * 1024;

/// What `clip_link` takes: the address, and what the page said about itself.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipLink {
    /// `http` or `https` only.
    pub url: String,
    /// The page's title. Empty: the address is the item's title.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    /// The site's name for itself (`og:site_name`).
    #[serde(default)]
    pub publication: String,
    /// The page's description of itself (`og:description`).
    #[serde(default)]
    pub summary: String,
}

/// What `clip_link` answers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClippedLink {
    pub item_id: ItemId,
    /// The same address was already on the shelf, and nothing was added.
    pub existed: bool,
}

/// What `clip_page` takes.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipPage {
    /// `http` or `https` only.
    pub url: String,
    /// The page's title, used when the article has none of its own.
    #[serde(default)]
    pub title: String,
    /// The page as the browser has it (`document.documentElement.outerHTML`),
    /// at most [`MAX_PAGE_HTML_BYTES`]. The article is found in it.
    #[serde(default)]
    pub html: String,
    /// What the person had selected, as HTML. When given, that is what is
    /// kept, not the article.
    #[serde(default)]
    pub selection: String,
}

/// What `clip_page` answers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClippedPage {
    pub note_id: NoteId,
    /// The title the note was given.
    pub title: String,
}

/// Put a link on the Articles shelf, to read later.
///
/// The same address twice is one item (compared as the Feed's
/// `add_story_to_library` compares). A wishlist item, the address as its
/// `url` fact, the title as its name, the author as its creator and fact,
/// the publication as its fact and the summary as its summary -- a field with
/// nothing to say left out. Nothing is fetched: no network, one write.
async fn clip_link(svc: Arc<Service>, _ctx: Ctx, args: ClipLink) -> CommandResult<ClippedLink> {
    let url = web_address(&args.url)?;
    let vault = svc.require()?;
    blocking(move || {
        let shelf = articles_shelf(&vault)?;
        let on_shelf = vault.items(&ItemQuery::on_shelf(shelf))?;
        let same =
            on_shelf.iter().find(|i| i.facts.get("url").is_some_and(|u| same_address(u, &url)));
        if let Some(item) = same {
            return Ok(ClippedLink { item_id: item.id, existed: true });
        }
        let field = |text: &str| cut_chars(&one_line(text), MAX_FIELD_CHARS);
        let (title, author, publication) =
            (field(&args.title), field(&args.author), field(&args.publication));
        let mut item = Item::new(shelf, if title.is_empty() { url.as_str() } else { &title });
        item.creator = author.clone();
        item.summary = cut_chars(args.summary.trim(), MAX_FIELD_CHARS);
        for (key, value) in
            [("url", url.as_str()), ("author", &author), ("publication", &publication)]
        {
            if !value.is_empty() {
                item.facts.insert(key.to_string(), value.to_string());
            }
        }
        vault.save_item(&item)?;
        Ok(ClippedLink { item_id: item.id, existed: false })
    })
    .await
}

/// Keep a web page as a note: the article in it (or the selection), as rich
/// text, under the page's own title, with a line at the top saying where it
/// came from, tagged `web` and marked [`NoteOrigin::Web`].
///
/// [`NoteOrigin::Web`]: jatayu_core::note::NoteOrigin::Web
async fn clip_page(svc: Arc<Service>, _ctx: Ctx, args: ClipPage) -> CommandResult<ClippedPage> {
    let url = web_address(&args.url)?;
    if args.html.len() > MAX_PAGE_HTML_BYTES || args.selection.len() > MAX_PAGE_HTML_BYTES {
        return Err(CommandError::new(
            codes::INVALID,
            format!(
                "that page is larger than {} MB, which is more than a note is made from",
                MAX_PAGE_HTML_BYTES / 1_048_576
            ),
        ));
    }
    let vault = svc.require()?;
    let today = svc.today();
    blocking(move || {
        let clipped = clip(&args, &url)?;
        let heading = source_line(&url, today);
        let markdown = format!("{heading}\n\n{}", clipped.markdown);
        let mut note = Note::new(clipped.title.clone());
        note.body = RichDoc::from_markdown(&markdown);
        note.tags = vec!["web".to_string()];
        note.origin = Some(NoteOrigin::Web);
        vault.save_note(&note, None)?;
        Ok(ClippedPage { note_id: note.id, title: clipped.title })
    })
    .await
}

/// What a page comes to as a note, before the heading is put on it.
struct Clipped {
    title: String,
    markdown: String,
}

/// The CPU half of `clip_page`: find the article (or take the selection),
/// make it safe, and write it as Markdown. Pure.
fn clip(args: &ClipPage, url: &str) -> CommandResult<Clipped> {
    let selection = args.selection.trim();
    let (body, found_title) = if selection.is_empty() {
        if args.html.trim().is_empty() {
            return Err(nothing_to_keep());
        }
        let read = extract::article(&args.html, url).map_err(|_| nothing_to_keep())?;
        (read.body, read.title)
    } else {
        // The selection is a stranger's markup like the page is: through the
        // same sanitiser, never straight to Markdown.
        (sanitize::body(StoryId::new(), selection, url, BodyOrigin::Extracted), None)
    };
    if body.text.trim().is_empty() {
        return Err(nothing_to_keep());
    }
    let markdown =
        jatayu_mail::text::html_to_markdown(&pictures_as_links(&body.html, &body.images));
    if markdown.trim().is_empty() {
        return Err(nothing_to_keep());
    }

    // The article's own title first; the selection has none, so it is the
    // page's.
    let page_title = one_line(&args.title);
    let title = found_title
        .into_iter()
        .chain((!page_title.is_empty()).then_some(page_title))
        .next()
        .unwrap_or_else(|| host_of(url));
    Ok(Clipped { title: cut_bytes(&title, MAX_TITLE_BYTES), markdown })
}

fn nothing_to_keep() -> CommandError {
    CommandError::new(codes::INVALID, "nothing on that page could be kept as a note")
}

/// `html` with every picture turned into a link to it, and every link that
/// is not to a web address left as plain text.
///
/// A note must never reference a remote picture: opening it would be a
/// request to a stranger's server, sent whenever the note is drawn. The
/// sanitiser has already rewritten each picture's address to
/// `jatayu://news/img/<story>/<token>`; `images` says which token was which
/// address, and the link goes to that. A picture whose address is not
/// `http(s)`, or that the sanitiser held back, is dropped.
fn pictures_as_links(html: &str, images: &[NewsImage]) -> String {
    let doc = dom_query::Document::fragment(html);
    for image in doc.select("img").nodes().to_vec() {
        let src = image.attr("src").map(|s| s.trim().to_string()).unwrap_or_default();
        let original = src
            .rsplit('/')
            .next()
            .and_then(|token| images.iter().find(|i| i.token == token))
            .map(|i| i.url.as_str())
            .filter(|url| is_web(url));
        match original {
            Some(url) => {
                let alt = image.attr("alt").map(|a| one_line(&a)).unwrap_or_default();
                let label = if alt.is_empty() { "Picture".to_string() } else { alt };
                image.replace_with_html(format!(
                    "<a href=\"{}\">{}</a>",
                    escape_html(url),
                    escape_html(&label)
                ));
            }
            None => image.remove_from_parent(),
        }
    }
    for link in doc.select("a[href]").nodes().to_vec() {
        let href = link.attr("href").unwrap_or_default();
        if !is_web(href.trim()) {
            link.remove_attr("href");
        }
    }
    // Belt and braces: the sanitiser keeps none of these, and a note is no
    // place for one if it ever did.
    doc.select("script, style, iframe, object, embed, picture, source, video, audio, svg").remove();
    doc.html_root().inner_html().to_string()
}

fn is_web(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The first line of a clipped note: where it came from, and when.
///
/// The address is written so Markdown reads it back whole: spaces and
/// parentheses in it would end the link early.
fn source_line(url: &str, today: jiff::civil::Date) -> String {
    let href = url.replace(' ', "%20").replace('(', "%28").replace(')', "%29");
    let host = host_of(url).replace(['[', ']'], "");
    format!("Saved from [{host}]({href}) on {}", today.strftime("%-d %B %Y"))
}

/// `url`'s host, or the address itself when it has none.
fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.strip_prefix("www.").unwrap_or(h).to_string()))
        .unwrap_or_else(|| url.to_string())
}

/// `raw` as an `http` or `https` address no longer than [`MAX_URL_BYTES`].
fn web_address(raw: &str) -> CommandResult<String> {
    let url = raw.trim();
    if url.len() > MAX_URL_BYTES {
        return Err(CommandError::new(
            codes::INVALID,
            format!("that address is longer than {MAX_URL_BYTES} characters"),
        ));
    }
    let parsed = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
    match parsed {
        Some(u) if u.host_str().is_some() => Ok(url.to_string()),
        _ => Err(CommandError::new(
            codes::INVALID,
            "only a web address (http or https) can be saved from the browser",
        )),
    }
}

/// `text` on one line: whitespace runs made single spaces, the ends trimmed.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `text` cut to at most `max` bytes, on a character boundary.
fn cut_bytes(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "clip_link", scope: Clip, effect: Write,
        change: Item / Created,
        args: ClipLink, returns: "ClippedLink",
        signature: &[
            ("url", "string", true),
            ("title", "string", false),
            ("author", "string", false),
            ("publication", "string", false),
            ("summary", "string", false),
        ],
        run: clip_link,
    },
    command! {
        name: "clip_page", scope: Clip, effect: Write,
        change: Note / Created,
        args: ClipPage, returns: "ClippedPage",
        signature: &[
            ("url", "string", true),
            ("title", "string", false),
            ("html", "string", false),
            ("selection", "string", false),
        ],
        run: clip_page,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::Vault;

    fn service() -> (tempfile::TempDir, Arc<Service>, Arc<Vault>) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = jatayu_core::VaultConfig { password: None, ..Default::default() };
        let vault = jatayu_vault::create(dir.path(), cfg).unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        (dir, svc, vault)
    }

    fn link(url: &str) -> ClipLink {
        ClipLink {
            url: url.into(),
            title: String::new(),
            author: String::new(),
            publication: String::new(),
            summary: String::new(),
        }
    }

    fn page_args(url: &str, html: &str, selection: &str) -> ClipPage {
        ClipPage {
            url: url.into(),
            title: "Tab title".into(),
            html: html.into(),
            selection: selection.into(),
        }
    }

    /// An article inside a page of furniture, long enough for Readability.
    fn page() -> String {
        let p = "The committee met on Tuesday to discuss the harbour, the ferries and the \
            long-running question of who should pay for the new breakwater. ";
        format!(
            r#"<html><head><title>Harbour plans - The Gazette</title></head><body>
            <nav><a href="/">Home</a></nav>
            <article>
              <h1>Harbour plans</h1>
              <p>{p}{p}{p} Read <a href="https://example.org/report">the report</a>.</p>
              <p>{p}{p}{p} <a href="javascript:alert(1)">sneaky</a></p>
              <p><img src="https://tracker.example/pic.jpg" alt="The harbour at dusk"></p>
              <p>{p}{p}{p}</p>
              <iframe src="https://evil.example/frame"></iframe>
              <script>steal()</script>
              <style>p {{ color: red }}</style>
            </article>
            <footer>Copyright 2026</footer></body></html>"#
        )
    }

    #[tokio::test]
    async fn the_same_address_twice_is_one_item_on_the_shelf() {
        let (_dir, svc, vault) = service();
        let mut first = link("https://Example.com/a?utm_source=x");
        first.title = "  A  title ".into();
        first.author = "Ada".into();
        first.publication = "The Gazette".into();
        first.summary = "About a thing.".into();
        let made = clip_link(svc.clone(), Ctx::local(), first).await.unwrap();
        assert!(!made.existed);

        let again =
            clip_link(svc.clone(), Ctx::local(), link("https://example.com/a")).await.unwrap();
        assert!(again.existed);
        assert_eq!(again.item_id, made.item_id);

        let shelf = articles_shelf(&vault).unwrap();
        let items = vault.items(&ItemQuery::on_shelf(shelf)).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.title, "A title");
        assert_eq!(item.creator, "Ada");
        assert_eq!(item.summary, "About a thing.");
        assert_eq!(
            item.facts.get("url").map(String::as_str),
            Some("https://Example.com/a?utm_source=x")
        );
        assert_eq!(item.facts.get("author").map(String::as_str), Some("Ada"));
        assert_eq!(item.facts.get("publication").map(String::as_str), Some("The Gazette"));
    }

    #[tokio::test]
    async fn a_link_with_nothing_said_about_it_has_only_its_address() {
        let (_dir, svc, vault) = service();
        let made = clip_link(svc, Ctx::local(), link("https://example.com/bare")).await.unwrap();
        let item = vault.item(made.item_id).unwrap();
        assert_eq!(item.title, "https://example.com/bare");
        assert_eq!(item.facts.len(), 1, "{:?}", item.facts);
        assert!(item.facts.contains_key("url"));
        assert_eq!(item.creator, "");
    }

    #[tokio::test]
    async fn a_library_without_an_articles_shelf_is_not_given_one() {
        let (_dir, svc, vault) = service();
        vault.save_kind(&jatayu_core::library::Kind::new("book", "Books", "Book")).unwrap();
        let err = clip_link(svc, Ctx::local(), link("https://example.com/a")).await.unwrap_err();
        assert_eq!(err.code, codes::NOT_FOUND);
        assert!(err.message.contains("Articles"), "{}", err.message);
    }

    #[tokio::test]
    async fn only_a_web_address_of_sane_length_is_taken() {
        let (_dir, svc, _vault) = service();
        for bad in
            ["", "ftp://example.com/a", "javascript:alert(1)", "example.com", "file:///etc/passwd"]
        {
            let err = clip_link(svc.clone(), Ctx::local(), link(bad)).await.unwrap_err();
            assert_eq!(err.code, codes::INVALID, "{bad}");
            let err = clip_page(svc.clone(), Ctx::local(), page_args(bad, &page(), ""))
                .await
                .unwrap_err();
            assert_eq!(err.code, codes::INVALID, "{bad}");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
        let err = clip_link(svc.clone(), Ctx::local(), link(&long)).await.unwrap_err();
        assert_eq!(err.code, codes::INVALID);
        let err = clip_page(svc, Ctx::local(), page_args(&long, &page(), "")).await.unwrap_err();
        assert_eq!(err.code, codes::INVALID);
    }

    #[tokio::test]
    async fn an_article_becomes_a_web_note_with_links_and_no_pictures() {
        let (_dir, svc, vault) = service();
        let made = clip_page(
            svc,
            Ctx::local(),
            page_args("https://www.gazette.example/2026/harbour", &page(), ""),
        )
        .await
        .unwrap();
        assert!(made.title.contains("Harbour plans"), "{}", made.title);

        let note = vault.note(made.note_id).unwrap();
        assert_eq!(note.title, made.title);
        assert_eq!(note.tags, ["web"]);
        assert_eq!(note.origin, Some(NoteOrigin::Web));
        let text = note.body.plain_text();
        assert!(text.starts_with("Saved from gazette.example"), "{text}");
        assert!(text.contains("breakwater"), "{text}");
        assert!(!text.contains("steal") && !text.contains("color: red"), "{text}");
        assert!(!text.contains("evil.example"), "{text}");

        let markdown = note.body.to_markdown();
        assert!(
            markdown.starts_with(
                "Saved from [gazette.example](https://www.gazette.example/2026/harbour) on "
            ),
            "{markdown}"
        );
        // The links the article had are kept; one that runs script is not.
        assert!(markdown.contains("[the report](https://example.org/report)"), "{markdown}");
        assert!(!markdown.contains("javascript:"), "{markdown}");
        assert!(text.contains("sneaky"), "{text}");
        // The picture is a link to where it is, not a picture.
        assert!(
            markdown.contains("[The harbour at dusk](https://tracker.example/pic.jpg)"),
            "{markdown}"
        );
        assert!(!markdown.contains("!["), "{markdown}");
        assert!(!markdown.contains("jatayu://"), "{markdown}");
        assert!(
            !serde_json::to_string(&note.body).unwrap().contains("\"image\""),
            "no picture node"
        );
    }

    #[tokio::test]
    async fn the_selection_wins_over_the_article_and_is_sanitised() {
        let (_dir, svc, vault) = service();
        let selection = "<p>Just <b>this</b> bit, <a href=\"https://example.org/x\">linked</a>.</p>\
            <script>steal()</script><img src=\"https://t.example/p.png\">";
        let made = clip_page(
            svc,
            Ctx::local(),
            page_args("https://gazette.example/a", &page(), selection),
        )
        .await
        .unwrap();
        // The selection has no title of its own: the tab's.
        assert_eq!(made.title, "Tab title");
        let note = vault.note(made.note_id).unwrap();
        let text = note.body.plain_text();
        assert!(text.contains("Just this bit"), "{text}");
        assert!(!text.contains("breakwater"), "the article is not kept: {text}");
        assert!(!text.contains("steal"), "{text}");
        let markdown = note.body.to_markdown();
        assert!(markdown.contains("[linked](https://example.org/x)"), "{markdown}");
        assert!(markdown.contains("[Picture](https://t.example/p.png)"), "{markdown}");
        assert!(!markdown.contains("!["), "{markdown}");
    }

    #[tokio::test]
    async fn a_selection_alone_needs_no_page() {
        let (_dir, svc, _vault) = service();
        let mut args = page_args("https://gazette.example/a", "", "<p>Only this.</p>");
        args.title = String::new();
        let made = clip_page(svc, Ctx::local(), args).await.unwrap();
        assert_eq!(made.title, "gazette.example", "no title anywhere: the host");
    }

    #[tokio::test]
    async fn a_page_with_nothing_to_keep_is_refused() {
        let (_dir, svc, vault) = service();
        for (html, selection) in [
            ("", ""),
            ("<html><body></body></html>", ""),
            ("<html><body><script>x()</script></body></html>", "   "),
            ("", "<script>x()</script>"),
            ("", "<img src=\"https://t.example/p.png\">"),
        ] {
            let err = clip_page(
                svc.clone(),
                Ctx::local(),
                page_args("https://gazette.example/a", html, selection),
            )
            .await
            .unwrap_err();
            assert_eq!(err.code, codes::INVALID, "{html:?} {selection:?}");
            assert!(err.message.contains("nothing on that page"), "{}", err.message);
        }
        assert!(vault.notes(&Default::default()).unwrap().is_empty(), "nothing was saved");
    }

    #[tokio::test]
    async fn a_page_past_the_limit_is_refused() {
        let (_dir, svc, _vault) = service();
        let big = "x".repeat(MAX_PAGE_HTML_BYTES + 1);
        let err = clip_page(svc.clone(), Ctx::local(), page_args("https://a.example/", &big, ""))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID);
        assert!(err.message.contains("larger"), "{}", err.message);
        let err = clip_page(svc, Ctx::local(), page_args("https://a.example/", "", &big))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID);
    }

    #[test]
    fn a_title_is_cut_on_a_character_boundary() {
        let args = page_args("https://a.example/", "", "<p>Words.</p>");
        let mut args = args;
        args.title = "é".repeat(MAX_TITLE_BYTES);
        let clipped = clip(&args, "https://a.example/").unwrap();
        assert!(clipped.title.len() <= MAX_TITLE_BYTES);
        assert!(clipped.title.chars().all(|c| c == 'é'));
    }

    #[test]
    fn the_source_line_survives_an_address_with_brackets() {
        let day = jiff::civil::date(2026, 12, 2);
        let line = source_line("https://a.example/wiki/Foo_(bar)?q=a b", day);
        assert_eq!(
            line,
            "Saved from [a.example](https://a.example/wiki/Foo_%28bar%29?q=a%20b) on 2 December 2026"
        );
    }
}
