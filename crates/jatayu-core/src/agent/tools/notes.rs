//! Notes: writing that is not filed under a day.

use serde_json::{Value, json};

use super::{
    Args, Built, Hears, Keeps, Recoverable, Tool, ToolContext, delete_built, describe_by_id, done,
    empty_schema, flag, limit_arg, list, load_by_id, run_delete, schema, text,
};
use crate::error::{Error, Result};
use crate::id::{NoteId, TemplateId};
use crate::note::{Note, NoteOrigin, NoteSummary};
use crate::proposal::{About, AboutKind, Payload, ProposalKind, ProposedRecord};
use crate::richtext::RichDoc;
use crate::store::notes::{NoteQuery, NoteSort};
use crate::template::{Context, Template};
use crate::timestamped::Timestamped;

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "list_notes",
            Read,
            Notes,
            schema(
                vec![
                    ("tags", list("Keep only notes carrying every one of these tags.")),
                    ("pinned", flag("Keep only pinned notes.")),
                    limit_arg(),
                ],
                &[]
            ),
            "Notes matching a filter, most recently changed first. Returns summaries \u{2014} \
             id, title, tags, the first line \u{2014} not the text. Call get_note for the body, \
             or search to find one by what it says rather than by tag.",
            run_list_notes
        )
    },
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "get_note",
            Read,
            Notes,
            schema(vec![("note_id", text("Id from list_notes or search."))], &["note_id"]),
            "One note in full, its body rendered as Markdown.",
            run_get_note
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_templates",
            Read,
            Notes,
            empty_schema(),
            "The templates they keep: shapes a journal entry, a note or a meeting's notes \
             start from, each with where it is offered and its text. In the text, {{date}}, \
             {{weekday}}, {{week}} and the like are filled in for the day it is used, and the \
             line under each heading is a prompt the writer answers. To start writing from \
             one, pass its name to create_entry or create_note as `template`.",
            run_list_templates
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "create_note",
            Write,
            Notes,
            schema(
                vec![
                    ("title", text("What to call it. Worth setting: notes are found by name.")),
                    (
                        "body",
                        text(
                            "The text. Markdown: paragraphs, headings, lists, tables. Required \
                             unless a template is given, after whose text it goes."
                        )
                    ),
                    (
                        "template",
                        text(
                            "Start it from this template, by name or id from list_templates, \
                             filled in for today."
                        )
                    ),
                    ("tags", list("Tags to attach.")),
                    ("pinned", flag("Keep it at the top of the list.")),
                ],
                &[]
            ),
            "Write a note. This is where anything longer than a couple of paragraphs \
             belongs \u{2014} a report, a plan, a summary, a list of what you found. Prefer it \
             to a journal entry for writing of your own: an entry is somebody's record of \
             a day they lived, and filling their journal with your reports spoils it.",
            run_create_note,
            None,
            Some(build_create_note)
        )
    },
    Tool {
        destructive_when: Some(replaces_note_text),
        keeps: Some(Keeps::No),
        ..tool!(
            "update_note",
            Write,
            Notes,
            schema(
                vec![
                    ("note_id", text("Id of the note to change.")),
                    ("body", text("Replaces the whole body. Markdown. Omit to leave it alone.")),
                    ("title", text("Replaces the title. Omit to leave it alone.")),
                    ("tags", list("Replaces the tags entirely. Omit to leave them alone.")),
                    ("pinned", flag("Pin or unpin it.")),
                ],
                &["note_id"]
            ),
            "Change an existing note. Every field is optional and omitted fields are left \
             alone \u{2014} but `body` and `tags` replace rather than append, so read the note \
             first if you mean to add to it. Replacing the text of a note that has some is \
             confirmed first, since there is no undo.",
            run_update_note,
            Some(describe_update_note),
            Some(build_update_note)
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "delete_note",
            Destructive,
            Notes,
            schema(vec![("note_id", text("Id of the note to delete."))], &["note_id"]),
            "Delete a note. It goes to Recently deleted, where the person can put it back \
             for 30 days. Only do this when explicitly asked to delete that specific note.",
            run_delete_note,
            Some(describe_delete_note),
            Some(build_delete_note)
        )
    },
];

fn describe_delete_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    describe_by_id::<NoteId, Note>(
        args,
        "note_id",
        "note",
        |id| ctx.vault.note(id),
        |n| n.display_title(),
    )
}

/// An `update_note` that would replace words a note already holds is a loss,
/// and is confirmed like a deletion -- see [`Tool::destructive_when`] and
/// [`super::replaces_text`].
///
/// Except in a note the assistant wrote itself. A research job writes its
/// answer into the note it opened, and a job started again after the app
/// closed under it rewrites that note whole with what it has now: a job
/// refuses anything destructive, so counting that as a loss would leave every
/// interrupted job unable to finish. What this guards is the person's own
/// words, and a meeting's, which nobody could write again.
///
/// Only a note whose recorded [`Note::origin`] field says so is the
/// assistant's here, never [`Note::origin()`]'s reading of its tags: a note
/// saved before origins were kept has none, is guessed at from a `research`
/// tag, and a tag is a plain write -- a model could tag the person's note,
/// then overwrite it unasked.
fn replaces_note_text(ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    let Some(body) = args.opt_str("body") else { return false };
    let Ok(Some(id)) = args.opt_id::<NoteId>("note_id", "note") else { return false };
    ctx.vault.note(id).is_ok_and(|note| {
        note.origin != Some(NoteOrigin::Assistant)
            && super::replaces_text(&note.body.to_markdown(), body)
    })
}

fn describe_update_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    let id: NoteId = args.opt_id("note_id", "note").ok()??;
    let note = ctx.vault.note(id).ok()?;
    Some(super::replacement_subject(
        &note.display_title(),
        &note.body.to_markdown(),
        args.opt_str("body"),
    ))
}

/// Whether the words of a note are left out for this caller: it is one the
/// assistant wrote, and the caller is one that may not see what the
/// assistant could have quoted in it. See
/// [`ToolContext::hides_assistants_writing`]. Read from the guessed origin,
/// which is the cautious one: a note tagged like the assistant's is hidden
/// even if a person happened to write it.
fn hides_words_of(ctx: &ToolContext<'_>, origin: NoteOrigin) -> bool {
    origin == NoteOrigin::Assistant && ctx.hides_assistants_writing()
}

fn note_json(ctx: &ToolContext<'_>, n: &NoteSummary) -> Value {
    let mut out = json!({
        "origin": n.origin().as_str(),
        "id": n.id.to_string(),
        "title": n.title,
        "tags": n.tags,
        "pinned": n.pinned,
        "updated": n.updated_at.to_string(),
    });
    if hides_words_of(ctx, n.origin()) {
        out["withheld"] = json!(ctx.withheld_note());
    } else {
        out["excerpt"] = json!(n.excerpt);
    }
    out
}

fn run_list_notes(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let query = NoteQuery {
        tags: args.strings("tags"),
        pinned: args.opt_bool("pinned"),
        sort: NoteSort::UpdatedDesc,
        offset: 0,
        limit: Some(args.limit()),
    };
    let notes = ctx.vault.notes(&query)?;
    Ok(json!({
        "count": notes.len(),
        "notes": notes.iter().map(|n| note_json(ctx, n)).collect::<Vec<_>>(),
    }))
}

fn run_get_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let n: Note = load_by_id(args, "note_id", "note", |id| ctx.vault.note(id))?;
    let mut out = json!({
        "id": n.id.to_string(),
        // Who started it, so a note the assistant or a recording wrote is not
        // taken for the person's own words.
        "origin": n.origin().as_str(),
        "title": n.display_title(),
        "tags": n.tags,
        "pinned": n.pinned,
        "created": n.created_at.to_string(),
        "updated": n.updated_at.to_string(),
    });
    if hides_words_of(ctx, n.origin()) {
        out["withheld"] = json!(ctx.withheld_note());
    } else {
        // Markdown rather than the ProseMirror document, for the reason
        // `get_entry` gives: the model reads and writes prose, and the
        // editor's own tree is not its business.
        out["body"] = json!(n.body.to_markdown());
    }
    Ok(out)
}

fn run_list_templates(ctx: &ToolContext<'_>, _args: &Args<'_>) -> Result<Value> {
    let templates = ctx.vault.templates()?;
    Ok(json!({
        "count": templates.len(),
        "templates": templates.iter().map(|t| json!({
            "id": t.id.to_string(),
            "name": t.name,
            "for": t.uses,
            "title": t.title,
            "tags": t.tags,
            "text": t.body,
        })).collect::<Vec<_>>(),
    }))
}

/// A template named by id or by name -- case and spacing aside, the way
/// `read_skill` finds a skill.
pub(super) fn find_template(ctx: &ToolContext<'_>, wanted: &str) -> Result<Template> {
    let all = ctx.vault.templates()?;
    if let Ok(id) = TemplateId::parse(wanted.trim())
        && let Some(t) = all.iter().find(|t| t.id == id)
    {
        return Ok(t.clone());
    }
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    all.into_iter().find(|t| norm(&t.name) == norm(wanted)).ok_or_else(|| {
        Error::Invalid(format!("there is no template called {wanted:?}: list_templates names them"))
    })
}

/// A template's text filled in for `ctx`, with `body` after it -- the body
/// of an entry or a note started from one. Markdown.
pub(super) fn templated_body(template: &Template, ctx: &Context, body: Option<&str>) -> String {
    let filled = crate::template::fill(&template.body, ctx);
    match body.map(str::trim).filter(|b| !b.is_empty()) {
        Some(body) => format!("{}\n\n{body}", filled.trim_end()),
        None => filled,
    }
}

/// Everything `create_note` does to build the record, without saving it --
/// the half `run_create_note` and `build_create_note` share.
fn note_from_create_args(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Note> {
    let title = args.opt_str("title").unwrap_or_default();
    let mut note = match args.opt_str("template") {
        Some(wanted) => {
            let template = find_template(ctx, wanted)?;
            let today = crate::model::local_date_in(jiff::Timestamp::now(), ctx.tz);
            let fill = Context { date: today, journal: None };
            let mut note = Note::written_by(
                NoteOrigin::Assistant,
                if title.is_empty() {
                    crate::template::fill(&template.title, &fill).trim().to_string()
                } else {
                    title.to_string()
                },
                &templated_body(&template, &fill, args.opt_str("body")),
            );
            note.tags = template.tags.clone();
            note
        }
        None => Note::written_by(NoteOrigin::Assistant, title, args.str("body")?),
    };
    crate::template::merge_tags(&mut note.tags, args.strings("tags"));
    note.pinned = args.bool_or("pinned", false);
    Ok(note)
}

fn run_create_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let note = note_from_create_args(ctx, args)?;
    ctx.vault.save_note(&note, None)?;
    done("created", "note", &note.display_title(), note.id.to_string())
}

fn build_create_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    let note = note_from_create_args(ctx, args)?;
    let caption = format!("Create note: {}", note.display_title());
    Ok(Built {
        payload: Payload::Create { record: ProposedRecord::Note(note) },
        caption,
        about: None,
    })
}

/// Everything `update_note` does to the loaded record, without saving it --
/// the half `run_update_note` and `build_update_note` share.
fn apply_update_note_args(args: &Args<'_>, mut note: Note) -> Result<Note> {
    if let Some(body) = args.opt_str("body") {
        // The same refusal `update_entry` makes, for the same reason: a body
        // arrives whole or not at all, and the model was handed Markdown, in
        // which a photograph is a link it cannot put back.
        if !note.body.blob_refs().is_empty() {
            return Err(Error::Invalid(
                "this note has photographs or files in it, and replacing its text would \
                 take them off the page. Edit it in the app, or say what to change and \
                 leave the body alone."
                    .into(),
            ));
        }
        note.body = RichDoc::from_markdown(body);
    }
    if let Some(title) = args.opt_str("title") {
        note.title = title.to_string();
    }
    if args.has_key("tags") {
        note.tags = args.strings("tags");
    }
    if let Some(pinned) = args.opt_bool("pinned") {
        note.pinned = pinned;
    }
    // Stamped here for the reason `update_entry` gives: every writer owns its
    // own `updated_at`, and an editor still holding this note would otherwise
    // keep matching the version it loaded and overwrite this edit silently.
    note.touch();
    Ok(note)
}

fn run_update_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let note: Note = load_by_id(args, "note_id", "note", |id| ctx.vault.note(id))?;
    let note = apply_update_note_args(args, note)?;

    // Unconditional, as `update_entry` is: the other writer here is the
    // person sitting in front of it, and a failed tool call they would have
    // to resolve by hand is worse than the last write winning.
    ctx.vault.overwrite_note(&note)?;
    done("updated", "note", &note.display_title(), note.id.to_string())
}

fn build_update_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    let original: Note = load_by_id(args, "note_id", "note", |id| ctx.vault.note(id))?;
    let expected_updated_at = original.updated_at;
    let note = apply_update_note_args(args, original)?;
    let caption = format!("Change note: {}", note.display_title());
    let about = About { kind: AboutKind::Note, id: note.id.to_string() };
    Ok(Built {
        payload: Payload::Replace { record: ProposedRecord::Note(note), expected_updated_at },
        caption,
        about: Some(about),
    })
}

fn run_delete_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    // Read it first, so the confirmation card and the reply can name what
    // went rather than quoting an id at somebody.
    run_delete::<NoteId, Note>(
        args,
        "note_id",
        "note",
        |id| ctx.vault.note(id),
        |id| ctx.vault.delete_note(id),
        |note| note.display_title(),
    )
}

fn build_delete_note(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    delete_built::<NoteId, Note>(
        args,
        "note_id",
        "note",
        ProposalKind::Note,
        AboutKind::Note,
        |id| ctx.vault.note(id),
        |note: Note| format!("Delete note: {}", note.display_title()),
    )
}
