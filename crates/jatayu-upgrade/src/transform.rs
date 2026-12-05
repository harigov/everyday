//! Plaintext rewrites applied while a value is carried from format 1 to 1.0:
//! data still spelled in an earlier name, or in a shape the 1.0 readers no
//! longer fold. Each is the exact logic of the reader it replaces (read the
//! old code with `git show 0407ff33:<path>`), run once here instead of on
//! every read for ever.
//!
//! | transform            | where                                   | the reader it replaces |
//! |----------------------|-----------------------------------------|------------------------|
//! | `media-scheme`       | `bodies`, `drafts`, `news_bodies`       | `legacy::move_to_current_scheme` |
//! | `screen-app-id`      | `screen_spans`, `screen_apps`           | `legacy::screen_app_id` |
//! | `tracker-targets`    | `trackers`                              | `TrackerRecord -> Tracker` fold |
//! | `mail-sorting`       | `mail_sorting`                          | `MailSorting::upgrade_untouched_defaults` |
//! | `starter-template`   | `templates`                             | `meeting::template::upgrade_starter` |
//! | `health-source`      | `health_series`, `health_sources`, `health_settings` | `health::chunk::manual_sources` |
//!
//! A value no transform changes comes back byte for byte; one a transform
//! changes is parsed as JSON and written again (compact, keys sorted).

use crate::{Result, fail};
use serde_json::{Map, Value, json};

/// Rewrite `plain`, the opened value of `table.column`, if a transform
/// applies. Returns the (possibly unchanged) plaintext and the name of the
/// transform that changed it, if one did. Deterministic: `verify` calls it
/// again on the old value and compares.
pub fn apply(table: &str, column: &str, plain: Vec<u8>) -> Result<(Vec<u8>, Option<&'static str>)> {
    // A day's summary names its sources as the day itself does.
    if table == "health_series" && column == "summary" {
        return Ok(match health_source(&plain, table)? {
            Some(bytes) => (bytes, Some(HEALTH_SOURCE)),
            None => (plain, None),
        });
    }
    if column != "data" {
        return Ok((plain, None));
    }
    let changed = match table {
        "bodies" => media_scheme(&plain, table, "htmlSanitised")?,
        "drafts" => media_scheme(&plain, table, "bodyHtml")?,
        "news_bodies" => media_scheme(&plain, table, "html")?,
        "health_series" | "health_sources" | "health_settings" => {
            health_source(&plain, table)?.map(|b| (b, HEALTH_SOURCE))
        }
        "screen_spans" => {
            json_edit(&plain, "screen_spans", screen_span)?.map(|b| (b, SCREEN_APP_ID))
        }
        "screen_apps" => json_edit(&plain, "screen_apps", screen_app)?.map(|b| (b, SCREEN_APP_ID)),
        "trackers" => json_edit(&plain, "trackers", tracker_targets)?.map(|b| (b, TRACKER_TARGETS)),
        "mail_sorting" => {
            json_edit(&plain, "mail_sorting", mail_sorting)?.map(|b| (b, MAIL_SORTING))
        }
        "templates" => {
            json_edit(&plain, "templates", starter_template)?.map(|b| (b, STARTER_TEMPLATE))
        }
        _ => None,
    };
    Ok(match changed {
        Some((bytes, name)) => (bytes, Some(name)),
        None => (plain, None),
    })
}

const MEDIA_SCHEME: &str = "media-scheme";
const SCREEN_APP_ID: &str = "screen-app-id";
const TRACKER_TARGETS: &str = "tracker-targets";
const MAIL_SORTING: &str = "mail-sorting";
const STARTER_TEMPLATE: &str = "starter-template";
const HEALTH_SOURCE: &str = "health-source";

/// Parse `plain` as a JSON object, let `edit` change it, and give the new
/// bytes back only if it did. A value that is not a JSON object is an error:
/// every column this is used on holds one.
fn json_edit(
    plain: &[u8],
    table: &str,
    edit: impl FnOnce(&mut Map<String, Value>) -> Result<bool>,
) -> Result<Option<Vec<u8>>> {
    let mut value: Value =
        serde_json::from_slice(plain).map_err(|e| fail!("{table}: not JSON: {e}"))?;
    let object = value.as_object_mut().ok_or_else(|| fail!("{table}: not a JSON object"))?;
    if !edit(object)? {
        return Ok(None);
    }
    Ok(Some(serde_json::to_vec(&value).map_err(|e| fail!("{table}: {e}"))?))
}

// ---- T6: readings typed in under the earlier name -------------------------

/// The name readings typed in by hand were filed under as their source while
/// the application was Karma Yoga, and what this application files them under
/// now. Health data from before then (Every Day) had no health app.
const FORMER_MANUAL_SOURCE: &str = "Karma Yoga";
const MANUAL_SOURCE: &str = "Jatayu";

/// Every JSON string in a health record (a day's samples, a source, the
/// priority lists in the settings) that is exactly the former manual source's
/// name becomes the current one, as `health::chunk`'s readers treated it.
fn health_source(plain: &[u8], table: &str) -> Result<Option<Vec<u8>>> {
    if !plain.windows(FORMER_MANUAL_SOURCE.len()).any(|w| w == FORMER_MANUAL_SOURCE.as_bytes()) {
        return Ok(None);
    }
    let mut value: Value =
        serde_json::from_slice(plain).map_err(|e| fail!("{table}: not JSON: {e}"))?;
    fn walk(v: &mut Value) -> bool {
        match v {
            Value::String(s) if s == FORMER_MANUAL_SOURCE => {
                *s = MANUAL_SOURCE.to_string();
                true
            }
            // Every value is visited: one match must not stop the rest.
            Value::Array(items) => {
                let mut changed = false;
                for item in items {
                    changed |= walk(item);
                }
                changed
            }
            Value::Object(map) => {
                let mut changed = false;
                for item in map.values_mut() {
                    changed |= walk(item);
                }
                changed
            }
            _ => false,
        }
    }
    if !walk(&mut value) {
        return Ok(None);
    }
    Ok(Some(serde_json::to_vec(&value).map_err(|e| fail!("{table}: {e}"))?))
}

// ---- T1: the media scheme ---------------------------------------------------

/// Every address in a former media scheme, with what it becomes. Karma Yoga's
/// then Every Day's, each as a body spells an address (`karmayoga://...`) and
/// as Windows and Android spell the same scheme's origin.
const FORMER_SCHEMES: &[(&str, &str)] = &[
    ("karmayoga://", "jatayu://"),
    ("http://karmayoga.localhost", "http://jatayu.localhost"),
    ("everyday://", "jatayu://"),
    ("http://everyday.localhost", "http://jatayu.localhost"),
];

/// `html` with every former media scheme moved to the current one; `None` if
/// it held none.
fn current_scheme(html: &str) -> Option<String> {
    if !FORMER_SCHEMES.iter().any(|(old, _)| html.contains(old)) {
        return None;
    }
    let mut moved = html.to_string();
    for (old, new) in FORMER_SCHEMES {
        moved = moved.replace(old, new);
    }
    Some(moved)
}

/// Move the former schemes out of the HTML in `field` of a record. The old
/// readers touched that one field and no other (a message's plain-text part
/// quoting an address is what its sender wrote). Most records hold none, so
/// the text is searched before it is parsed.
fn media_scheme(plain: &[u8], table: &str, field: &str) -> Result<Option<(Vec<u8>, &'static str)>> {
    let text = String::from_utf8_lossy(plain);
    if !FORMER_SCHEMES.iter().any(|(old, _)| text.contains(old)) {
        return Ok(None);
    }
    let edited = json_edit(plain, table, |record| {
        let Some(Value::String(html)) = record.get_mut(field) else { return Ok(false) };
        match current_scheme(html) {
            Some(moved) => {
                *html = moved;
                Ok(true)
            }
            None => Ok(false),
        }
    })?;
    Ok(edited.map(|bytes| (bytes, MEDIA_SCHEME)))
}

// ---- T2: screen-time app ids --------------------------------------------------

/// The app ids a former name was seen under, and the id the same app has now
/// (`legacy::screen_app_ids` of both formers).
const SCREEN_APP_IDS: &[(&str, &str)] = &[
    ("karmayoga-app", "jatayu-app"),
    ("karmayoga", "jatayu"),
    ("app.karmayogi.karmayoga", "app.jatayu.jatayu"),
    ("everyday-app", "jatayu-app"),
    ("everyday", "jatayu"),
    ("org.everyday.app", "jatayu-app"),
    ("app.everyday.journal", "app.jatayu.jatayu"),
];

/// What the application was called in the name a collector sends.
const FORMER_PRODUCT_NAMES: &[&str] = &["Karma Yoga", "Every Day"];

/// The id the app has now, if `id` (trimmed, lower-cased as the old reader
/// did) is one a former name was seen under.
fn renamed_app_id(id: &str) -> Option<&'static str> {
    let id = id.trim().to_lowercase();
    SCREEN_APP_IDS.iter().find(|(old, _)| *old == id).map(|(_, new)| *new)
}

/// A display name that is exactly a former product name becomes "Jatayu".
fn rename_display(record: &mut Map<String, Value>) {
    if let Some(Value::String(name)) = record.get_mut("name")
        && FORMER_PRODUCT_NAMES.contains(&name.as_str())
    {
        *name = "Jatayu".to_string();
    }
}

fn screen_span(record: &mut Map<String, Value>) -> Result<bool> {
    // Only an application's span has an app id of ours; a site's `app` is
    // empty or a browser's.
    let Some(Value::String(app)) = record.get_mut("app") else { return Ok(false) };
    let Some(now) = renamed_app_id(app) else { return Ok(false) };
    *app = now.to_string();
    rename_display(record);
    Ok(true)
}

fn screen_app(record: &mut Map<String, Value>) -> Result<bool> {
    // A label's key is `app:<id>` for an application.
    let Some(Value::String(key)) = record.get_mut("key") else { return Ok(false) };
    let Some(id) = key.strip_prefix("app:") else { return Ok(false) };
    let Some(now) = renamed_app_id(id) else { return Ok(false) };
    *key = format!("app:{now}");
    rename_display(record);
    Ok(true)
}

// ---- T3: tracker targets ------------------------------------------------------

fn tracker_targets(record: &mut Map<String, Value>) -> Result<bool> {
    use jatayu_core::tracker::{Period, Target};
    let cadence = record.remove("cadence");
    let target = record.remove("target");
    if cadence.is_none() && target.is_none() {
        return Ok(false);
    }
    let has_targets =
        record.get("targets").and_then(Value::as_array).is_some_and(|t| !t.is_empty());
    if !has_targets {
        let mut targets = Vec::new();
        // The cadence first: it was what drove the habit's streak.
        if let Some(c) = cadence.as_ref().filter(|c| !c.is_null()) {
            let times = c
                .get("times")
                .and_then(Value::as_u64)
                .and_then(|t| u32::try_from(t).ok())
                .ok_or_else(|| fail!("tracker cadence without a count of times: {c}"))?;
            let per = match c.get("per") {
                None | Some(Value::Null) => Period::Day,
                Some(p) => serde_json::from_value::<Period>(p.clone())
                    .map_err(|e| fail!("tracker cadence period: {e}"))?,
            };
            if times > 0 {
                targets.push(Target::days(times, per));
            }
        }
        if let Some(t) = target.as_ref().and_then(Value::as_f64)
            && t.is_finite()
            && t > 0.0
        {
            targets.push(Target::at_least(t, Period::Day));
        }
        let targets: Vec<Value> = targets
            .iter()
            .map(|t| serde_json::to_value(t).map_err(|e| fail!("tracker target: {e}")))
            .collect::<Result<_>>()?;
        record.insert("targets".to_string(), Value::Array(targets));
    }
    Ok(true)
}

// ---- T4: mail sorting ---------------------------------------------------------

/// The list this application started with from Pitches until Promotions had its own category.
const SECOND_STARTING_CATEGORIES: &[(&str, &str, &str, &str)] = &[
    (
        "needs-you",
        "Needs you",
        "A real person directly asks you to do, answer or decide something; a deadline or a \
             time-sensitive matter involves you; or someone is waiting on you. Not: FYI updates, \
             anything automated, threads you are only cc'd on, or a pitch from somebody you have \
             never written to, however personal or urgent it sounds.",
        "priority",
    ),
    (
        "people",
        "People",
        "Written by a real person, to you, and worth reading: conversations, replies, \
             introductions and updates from people you know or work with, that do not need \
             anything from you soon. Not: sales, recruiting or partnership pitches from people \
             you have never written to.",
        "important",
    ),
    (
        "newsletters",
        "Newsletters",
        "Mail you subscribed to or were added to a list for: newsletters, digests, blog \
             posts, announcements, marketing and promotions.",
        "newsletter",
    ),
    (
        "receipts",
        "Receipts",
        "Orders, receipts, invoices, payment confirmations, bills and shipping or delivery \
             updates.",
        "notification",
    ),
    (
        "notifications",
        "Notifications",
        "Automated messages from apps and services: alerts, account and security notices, \
             sign-in codes, calendar notices, comments and mentions.",
        "notification",
    ),
    (
        "pitches",
        "Pitches",
        "Unsolicited mail from somebody you have never written to who wants something from \
             you: sales, partnerships, investment or advertising offers, recruiting, link \
             building, PR, podcast or event pitches, requests for a demo or a quick call, and \
             their \"just following up\" emails.",
        "other",
    ),
    ("other", "Other", "Anything that fits none of the other categories.", "other"),
];
/// The list this application started with before Pitches, word for word: what
/// [`MailSorting::upgrade_untouched_defaults`] recognises a list nobody ever
/// edited by. Never changed -- it is a record of what was saved, not of what
/// is wanted.
/// The list this application started with before Pitches.
const FIRST_STARTING_CATEGORIES: &[(&str, &str, &str, &str)] = &[
    (
        "needs-you",
        "Needs you",
        "A real person directly asks you to do, answer or decide something; a \
             deadline or a time-sensitive matter involves you; or someone is waiting on \
             you. Not: FYI updates, anything automated, threads you are only cc'd on.",
        "priority",
    ),
    (
        "people",
        "People",
        "Written by a real person, to you, and worth reading: conversations, \
             replies, introductions and updates from people you know or work with, that \
             do not need anything from you soon.",
        "important",
    ),
    (
        "newsletters",
        "Newsletters",
        "Mail you subscribed to or were added to a list for: newsletters, digests, \
             blog posts, announcements, marketing and promotions.",
        "newsletter",
    ),
    (
        "receipts",
        "Receipts",
        "Orders, receipts, invoices, payment confirmations, bills and shipping or \
             delivery updates.",
        "notification",
    ),
    (
        "notifications",
        "Notifications",
        "Automated messages from apps and services: alerts, account and security \
             notices, sign-in codes, calendar notices, comments and mentions.",
        "notification",
    ),
    ("other", "Other", "Anything that fits none of the other categories.", "other"),
];

/// What Newsletters said before Promotions had a category of their own, in
/// both lists that shipped with it.
const NEWSLETTERS_BEFORE_PROMOTIONS: &str = "Mail you subscribed to or were added to a list for: \
     newsletters, digests, blog posts, announcements, marketing and promotions.";

/// One category as the old comparison saw it: id, name, description and the
/// tab it files under. Anything else a stored category carried never took
/// part in `==`.
fn category_parts(c: &Value) -> Option<(&str, &str, &str, &str)> {
    let field = |name: &str| c.get(name).and_then(Value::as_str);
    Some((field("id")?, field("name")?, field("description").unwrap_or(""), field("treatAs")?))
}

fn is_list(categories: &[Value], list: &[(&str, &str, &str, &str)]) -> bool {
    categories.len() == list.len()
        && categories.iter().zip(list).all(|(c, l)| category_parts(c) == Some(*l))
}

/// `MailSorting::upgrade_untouched_defaults`, on the stored JSON: only the
/// `categories` are looked at and replaced.
fn mail_sorting(record: &mut Map<String, Value>) -> Result<bool> {
    use jatayu_core::mail::sorting::{
        MAX_CATEGORIES, NEWSLETTERS, promotions, starting_categories,
    };
    let to_value = |c: &jatayu_core::mail::sorting::SortCategory| {
        serde_json::to_value(c).map_err(|e| fail!("mail sorting category: {e}"))
    };
    let Some(Value::Array(categories)) = record.get_mut("categories") else { return Ok(false) };
    if is_list(categories, FIRST_STARTING_CATEGORIES)
        || is_list(categories, SECOND_STARTING_CATEGORIES)
    {
        *categories = starting_categories().iter().map(to_value).collect::<Result<_>>()?;
        return Ok(true);
    }
    let has_promotions =
        categories.iter().any(|c| c.get("treatAs").and_then(Value::as_str) == Some("promotion"));
    let old_newsletters = categories.iter().position(|c| {
        c.get("treatAs").and_then(Value::as_str) == Some("newsletter")
            && c.get("description").and_then(Value::as_str).unwrap_or("")
                == NEWSLETTERS_BEFORE_PROMOTIONS
    });
    let Some(at) = old_newsletters else { return Ok(false) };
    if has_promotions {
        return Ok(false);
    }
    let promotions = promotions();
    let named = |c: &Value| {
        c.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.trim().eq_ignore_ascii_case(&promotions.name))
    };
    let taken = categories
        .iter()
        .any(|c| c.get("id").and_then(Value::as_str) == Some(promotions.id.as_str()) || named(c));
    // Newsletters points at Promotions only when there is one to point at:
    // put in now, or one of the person's own by that name.
    let points_at = if !taken && categories.len() < MAX_CATEGORIES {
        categories.insert(at + 1, to_value(&promotions)?);
        true
    } else {
        categories.iter().any(named)
    };
    if points_at {
        categories[at]
            .as_object_mut()
            .ok_or_else(|| fail!("mail sorting category is not an object"))?
            .insert("description".to_string(), json!(NEWSLETTERS));
    }
    Ok(points_at)
}

// ---- T5: the starter template -------------------------------------------------

/// What the starter template's body used to be (`OLD_STARTER_BODIES`).
const OLD_STARTER_BODIES: &[&str] = &[
    "\
# {{title}}
{{date}}, {{start}}\u{2013}{{end}} \u{b7} {{present}}

## Summary
Three sentences: what the call was for and where it landed.

## Decisions
Bullets. Only what was actually agreed, with who agreed it.

## Action items
- [ ] Owner \u{2014} what \u{2014} by when, only if a date was said.

## Open questions
Bullets. What was raised and left unsettled.
",
    "\
## Summary
Two to four sentences: what this meeting was for, what was settled and what \
happens next. Concrete, and without listing who attended.

## Key points
Bullets, one line each: the substance of the discussion -- facts, numbers, \
options weighed and the reasons given.

## Decisions
Bullets. Only what was actually agreed, and who agreed it where that matters.

## Action items
A table, one row per action, with all of one person's rows together. Owner is \
\"Unassigned\" when nobody took it on; Due only if a date was said, else blank.

| Owner | Action | Due |
|---|---|---|

## Open questions
Bullets. What was raised and left unsettled, and who follows up if anyone said.
",
    // The topic-organised starter of the first release, before the notes
    // were told what "decided" means and to write next steps that read alone.
    "\
## {{topics}}
One section per topic that was discussed, most important first, each headed \
by what it was about in a few specific words. When people took turns giving \
their own updates, a section per person. Under each, short bullets that start \
with the point -- what was said, found, proposed or decided, and why -- \
keeping names, numbers, dates and tools, with more detail in indented \
bullets, and decisions and open questions said plainly in the topic they \
belong to.

## Next steps
One bullet per thing someone said they would do after the meeting, all of \
one person's together, as \"- **Name:** what they will do, by when\" -- the \
when only if it was said, and \"**Unassigned:**\" when nobody took it on.
",
];

fn starter_template(record: &mut Map<String, Value>) -> Result<bool> {
    use jatayu_core::meeting::template::{STARTER_BODY, STARTER_TEMPLATE_UUID};
    if record.get("id").and_then(Value::as_str) != Some(STARTER_TEMPLATE_UUID.to_string().as_str())
    {
        return Ok(false);
    }
    let Some(Value::String(body)) = record.get_mut("body") else { return Ok(false) };
    if !OLD_STARTER_BODIES.contains(&body.as_str()) {
        return Ok(false);
    }
    *body = STARTER_BODY.to_string();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(table: &str, json: &Value) -> (Value, Option<&'static str>) {
        let (bytes, name) = apply(table, "data", serde_json::to_vec(json).unwrap()).unwrap();
        (serde_json::from_slice(&bytes).unwrap(), name)
    }

    /// `apply` twice is `apply` once, and the second changes nothing.
    fn once_and_again(table: &str, json: &Value) -> (Value, Option<&'static str>) {
        let (first, name) = run(table, json);
        let (second, again) = run(table, &first);
        assert_eq!(first, second, "{table}: not idempotent");
        assert_eq!(again, None, "{table}: changed twice");
        (first, name)
    }

    /// The bytes come back untouched when nothing applies.
    fn untouched(table: &str, json: &str) {
        let (out, name) = apply(table, "data", json.as_bytes().to_vec()).unwrap();
        assert_eq!((out.as_slice(), name), (json.as_bytes(), None), "{table}");
    }

    #[test]
    fn other_tables_and_columns_pass_through() {
        untouched("entries", r#"{"body":"everyday://x"}"#);
        let (out, name) = apply("bodies", "summary", b"everyday://x".to_vec()).unwrap();
        assert_eq!((out.as_slice(), name), (b"everyday://x".as_slice(), None));
    }

    #[test]
    fn media_addresses_move_to_the_current_scheme() {
        let body = json!({
            "messageId": "m",
            "htmlSanitised": "<img src=\"everyday://mail/img/1\"><img src=\"karmayoga://mail/img/2\"><img src=\"http://karmayoga.localhost/mail/img/3\"><img src=\"http://everyday.localhost/mail/img/4\">",
            "textPlain": "see everyday://mail/img/1 as I wrote it",
        });
        let (out, name) = once_and_again("bodies", &body);
        assert_eq!(name, Some("media-scheme"));
        assert_eq!(
            out["htmlSanitised"],
            "<img src=\"jatayu://mail/img/1\"><img src=\"jatayu://mail/img/2\"><img src=\"http://jatayu.localhost/mail/img/3\"><img src=\"http://jatayu.localhost/mail/img/4\">"
        );
        // Only the HTML field moves: what somebody wrote stays as they wrote it.
        assert_eq!(out["textPlain"], body["textPlain"]);
        assert_eq!(out["messageId"], "m");
    }

    #[test]
    fn drafts_and_stories_have_their_own_html_field() {
        let (draft, name) = once_and_again(
            "drafts",
            &json!({"bodyHtml": "<img src=\"karmayoga://localhost/abc\">", "subject": "karmayoga://s"}),
        );
        assert_eq!(
            (draft["bodyHtml"].as_str(), draft["subject"].as_str(), name),
            (
                Some("<img src=\"jatayu://localhost/abc\">"),
                Some("karmayoga://s"),
                Some("media-scheme")
            )
        );
        let (story, name) = once_and_again(
            "news_bodies",
            &json!({"storyId": "s", "html": "<img src=\"everyday://news/img/9\">"}),
        );
        assert_eq!(
            (story["html"].as_str(), name),
            (Some("<img src=\"jatayu://news/img/9\">"), Some("media-scheme"))
        );
    }

    #[test]
    fn a_body_with_no_old_address_is_untouched_byte_for_byte() {
        untouched("bodies", r#"{ "htmlSanitised" : "<p>jatayu://x</p>", "z":1,"a":2 }"#);
        // An old address in another field only: nothing to do either.
        untouched("bodies", r#"{"htmlSanitised":"<p>hi</p>","textPlain":"everyday://x"}"#);
    }

    #[test]
    fn a_body_that_is_not_json_is_refused_when_it_would_be_changed() {
        assert!(apply("bodies", "data", b"<p>everyday://x</p>".to_vec()).is_err());
    }

    #[test]
    fn screen_spans_of_the_old_app_ids_are_the_app_now() {
        for (old, now) in SCREEN_APP_IDS {
            let span = json!({"id": "s", "app": old, "name": "Karma Yoga", "kind": "app", "title": "karmayoga window"});
            let (out, name) = once_and_again("screen_spans", &span);
            assert_eq!(name, Some("screen-app-id"), "{old}");
            assert_eq!(out["app"], *now);
            assert_eq!(out["name"], "Jatayu");
            assert_eq!(out["title"], "karmayoga window", "titles are never touched");
        }
        // The old reader lower-cased and trimmed first.
        let (out, _) = run("screen_spans", &json!({"app": " KarmaYoga-App ", "name": "Every Day"}));
        assert_eq!(
            (out["app"].as_str(), out["name"].as_str()),
            (Some("jatayu-app"), Some("Jatayu"))
        );
        // A name somebody chose is theirs; another app is none of this.
        let (out, _) = run("screen_spans", &json!({"app": "everyday", "name": "My timer"}));
        assert_eq!(out["name"], "My timer");
        untouched("screen_spans", r#"{"app":"org.mozilla.firefox","name":"Karma Yoga"}"#);
        untouched("screen_spans", r#"{"app":"jatayu-app","name":"Jatayu"}"#);
        untouched("screen_spans", r#"{"app":"","kind":"site","host":"everyday.example"}"#);
    }

    #[test]
    fn screen_app_labels_follow_their_key() {
        let (out, name) = once_and_again(
            "screen_apps",
            &json!({"key": "app:karmayoga-app", "kind": "app", "name": "Every Day", "ignored": true}),
        );
        assert_eq!(name, Some("screen-app-id"));
        assert_eq!(
            (out["key"].as_str(), out["name"].as_str(), out["ignored"].as_bool()),
            (Some("app:jatayu-app"), Some("Jatayu"), Some(true))
        );
        untouched("screen_apps", r#"{"key":"site:everyday","kind":"site","name":"Every Day"}"#);
        untouched("screen_apps", r#"{"key":"app:org.gnome.ptyxis","kind":"app"}"#);
    }

    fn tracker(extra: Value) -> Value {
        let mut t = json!({"id": "t", "name": "Walk", "kind": "number", "createdAt": "2026-01-01T00:00:00Z"});
        t.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        t
    }

    fn target_json(t: jatayu_core::tracker::Target) -> Value {
        serde_json::to_value(t).unwrap()
    }

    #[test]
    fn a_daily_target_becomes_a_target() {
        use jatayu_core::tracker::{Period, Target};
        let (out, name) = once_and_again("trackers", &tracker(json!({"target": 30.0})));
        assert_eq!(name, Some("tracker-targets"));
        assert_eq!(out["targets"], json!([target_json(Target::at_least(30.0, Period::Day))]));
        assert!(out.get("target").is_none() && out.get("cadence").is_none());
        assert_eq!(out["name"], "Walk");
    }

    #[test]
    fn a_cadence_comes_first_then_the_daily_amount() {
        use jatayu_core::tracker::{Period, Target};
        let (out, _) = once_and_again(
            "trackers",
            &tracker(json!({"target": 5, "cadence": {"times": 3, "per": "week"}})),
        );
        assert_eq!(
            out["targets"],
            json!([
                target_json(Target::days(3, Period::Week)),
                target_json(Target::at_least(5.0, Period::Day))
            ])
        );
        // `per` defaults to a day; no times is no cadence.
        let (out, _) = run("trackers", &tracker(json!({"cadence": {"times": 2}})));
        assert_eq!(out["targets"], json!([target_json(Target::days(2, Period::Day))]));
        let (out, name) =
            run("trackers", &tracker(json!({"cadence": {"times": 0, "per": "week"}, "target": 0})));
        assert_eq!((out["targets"].clone(), name), (json!([]), Some("tracker-targets")));
    }

    #[test]
    fn a_tracker_with_targets_keeps_them_and_loses_the_old_keys() {
        let mine = json!([{"min": 1.0, "per": "week"}]);
        let (out, name) = once_and_again(
            "trackers",
            &tracker(json!({"targets": mine, "target": 9, "cadence": {"times": 3}})),
        );
        assert_eq!((out["targets"].clone(), name), (mine, Some("tracker-targets")));
        assert!(out.get("target").is_none() && out.get("cadence").is_none());
    }

    #[test]
    fn a_tracker_without_the_old_keys_is_untouched() {
        untouched("trackers", r#"{"id":"t","targets":[],"name":"Walk"}"#);
        untouched("trackers", r#"{"id":"t","name":"Walk"}"#);
    }

    #[test]
    fn a_cadence_without_a_count_is_refused() {
        assert!(apply("trackers", "data", br#"{"cadence":{"per":"week"}}"#.to_vec()).is_err());
    }

    fn category_json((id, name, description, treat_as): &(&str, &str, &str, &str)) -> Value {
        json!({"id": id, "name": name, "description": description, "treatAs": treat_as})
    }

    fn sorting(categories: Vec<Value>) -> Value {
        json!({"categories": categories, "windowDays": 7, "followUp": {"enabled": true}})
    }

    fn current() -> Vec<Value> {
        jatayu_core::mail::sorting::starting_categories()
            .iter()
            .map(|c| serde_json::to_value(c).unwrap())
            .collect()
    }

    #[test]
    fn an_untouched_old_list_becomes_todays() {
        for list in [FIRST_STARTING_CATEGORIES, SECOND_STARTING_CATEGORIES] {
            let (out, name) =
                once_and_again("mail_sorting", &sorting(list.iter().map(category_json).collect()));
            assert_eq!(name, Some("mail-sorting"));
            assert_eq!(out["categories"], Value::Array(current()));
            // The window and the follow-up settings are the person's.
            assert_eq!(
                (out["windowDays"].clone(), out["followUp"].clone()),
                (json!(7), json!({"enabled": true}))
            );
        }
    }

    #[test]
    fn an_edited_list_is_left_alone() {
        let mut list: Vec<Value> = FIRST_STARTING_CATEGORIES.iter().map(category_json).collect();
        list[0]["name"] = json!("Mine");
        let edited = sorting(list);
        // Newsletters still says marketing belongs there, so Promotions goes in
        // after it, and nothing else moves.
        let (out, name) = once_and_again("mail_sorting", &edited);
        assert_eq!(name, Some("mail-sorting"));
        let categories = out["categories"].as_array().unwrap();
        assert_eq!(categories.len(), 7);
        assert_eq!(categories[0]["name"], "Mine");
        let at = categories.iter().position(|c| c["id"] == "newsletters").unwrap();
        assert_eq!(categories[at]["description"], jatayu_core::mail::sorting::NEWSLETTERS);
        assert_eq!(categories[at + 1]["treatAs"], "promotion");
        // A list that already says its own thing is not touched at all.
        let mut own: Vec<Value> = FIRST_STARTING_CATEGORIES.iter().map(category_json).collect();
        own[2]["description"] = json!("My own words");
        let own = serde_json::to_string(&sorting(own)).unwrap();
        untouched("mail_sorting", &own);
        untouched("mail_sorting", &serde_json::to_string(&sorting(current())).unwrap());
    }

    #[test]
    fn promotions_stay_gone_and_a_full_list_is_not_overfilled() {
        use jatayu_core::mail::sorting::MAX_CATEGORIES;
        // Already has a promotions category: nothing to add.
        let mut with: Vec<Value> = FIRST_STARTING_CATEGORIES.iter().map(category_json).collect();
        with[2]["name"] = json!("Reading");
        with.push(json!({"id": "x", "name": "Sales", "description": "", "treatAs": "promotion"}));
        untouched("mail_sorting", &serde_json::to_string(&sorting(with)).unwrap());
        // A full list has no room: left as it is, description and all.
        let mut full: Vec<Value> = SECOND_STARTING_CATEGORIES.iter().map(category_json).collect();
        full[0]["name"] = json!("Mine");
        while full.len() < MAX_CATEGORIES {
            full.push(json!({"id": format!("c{}", full.len()), "name": format!("C{}", full.len()), "description": "", "treatAs": "other"}));
        }
        untouched("mail_sorting", &serde_json::to_string(&sorting(full.clone())).unwrap());
        // ... unless one of the person's own is already called Promotions.
        full[4]["name"] = json!(" promotions ");
        let (out, _) = run("mail_sorting", &sorting(full));
        let at = out["categories"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["id"] == "newsletters")
            .unwrap();
        assert_eq!(out["categories"][at]["description"], jatayu_core::mail::sorting::NEWSLETTERS);
    }

    fn template(id: impl std::fmt::Display, body: &str) -> Value {
        json!({"id": id.to_string(), "name": "Meeting notes", "body": body, "uses": ["meetings"]})
    }

    #[test]
    fn an_untouched_starter_template_is_current() {
        use jatayu_core::meeting::template::{STARTER_BODY, STARTER_TEMPLATE_UUID};
        for old in OLD_STARTER_BODIES {
            let (out, name) = once_and_again("templates", &template(STARTER_TEMPLATE_UUID, old));
            assert_eq!(
                (out["body"].as_str(), name),
                (Some(STARTER_BODY), Some("starter-template"))
            );
            assert_eq!(out["name"], "Meeting notes");
        }
    }

    #[test]
    fn an_edited_or_other_template_is_left_alone() {
        use jatayu_core::meeting::template::{STARTER_BODY, STARTER_TEMPLATE_UUID};
        untouched(
            "templates",
            &serde_json::to_string(&template(STARTER_TEMPLATE_UUID, "my own")).unwrap(),
        );
        untouched(
            "templates",
            &serde_json::to_string(&template(STARTER_TEMPLATE_UUID, STARTER_BODY)).unwrap(),
        );
        untouched(
            "templates",
            &serde_json::to_string(&template(
                "01980000-0000-7000-8000-000000000001",
                OLD_STARTER_BODIES[0],
            ))
            .unwrap(),
        );
    }
    #[test]
    fn readings_typed_in_under_the_earlier_name_are_filed_under_jatayu() {
        let day = br#"{"samples":[{"v":70.5,"source":"Karma Yoga"},{"v":71.0,"source":"Watch"}],"note":"Karma Yoga class"}"#;
        let (out, name) = apply("health_series", "data", day.to_vec()).unwrap();
        assert_eq!(name, Some(HEALTH_SOURCE));
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["samples"][0]["source"], "Jatayu");
        assert_eq!(v["samples"][1]["source"], "Watch");
        assert_eq!(v["note"], "Karma Yoga class", "only an exact source name");
        let (again, name) = apply("health_series", "data", out.clone()).unwrap();
        assert_eq!((again, name), (out, None), "once");
        let settings = br#"{"priority":{"weight":["Karma Yoga","Watch"]}}"#;
        let (out, _) = apply("health_settings", "data", settings.to_vec()).unwrap();
        assert!(String::from_utf8(out).unwrap().contains(r#"["Jatayu","Watch"]"#));
        let summary = br#"{"sources":["Karma Yoga"]}"#;
        assert_eq!(
            apply("health_series", "summary", summary.to_vec()).unwrap().1,
            Some(HEALTH_SOURCE)
        );
    }
}
