//! Table group 1: the journal, notes, tasks, trackers, library, purpose,
//! routine, proposal and singleton-book tables.
//!
//! Every AAD below is spelled out here as a literal word, copied from the
//! format-1 code (`crates/jatayu-core/src/store/*.rs` and friends), never
//! from `jatayu_core`: once the shipped crates say `jatayu.*` everywhere,
//! these must still read what format 1 wrote.
//!
//! Every key column here is an `id TEXT` bound as `id.to_string()` (a Uuid
//! newtype's lowercase hyphenated form, which is what the AAD's `{id}`
//! formats), so the stored text is the AAD text and no table needs
//! [`Aad::Custom`]. The singletons (`id INTEGER = 1`) have constant labels
//! with no `:` part at all.
//!
//! Three things in the labels are not what a table's name suggests, and are
//! kept as format 1 had them: an area seals as `role`, a routine run as
//! `run`, and a handful of newer labels were already spelled `jatayu.`
//! (`assistant-book`, `setup-progress`, `notice-*`, `trash*`).

use super::{Label, Plain, Sealed, Table};

const fn rec(word: &'static str) -> Sealed {
    Sealed::dek("data", Label::everyday(word, &["id"]), Plain::Json)
}

/// A singleton's one `data` column, under a constant label.
const fn single(label: Label) -> Sealed {
    Sealed::dek("data", label, Plain::Json)
}

/// `summary` beside `data`: the same label, a smaller document (what a list
/// draws without opening the whole record).
const fn summary(word: &'static str) -> Sealed {
    Sealed::dek("summary", Label::everyday(word, &["id"]), Plain::Json)
}

pub const TABLES: &[Table] = &[
    Table {
        name: "entries",
        sealed: &[rec("entry.v1"), summary("entry.v1")],
        note: "journal entries; data and summary both sealed under entry_aad (jatayu-core store.rs:entry_aad; jatayu-store-sql lib.rs:seal_entry)",
    },
    Table {
        name: "journals",
        sealed: &[rec("journal.v1")],
        note: "journals (store.rs:journal_aad)",
    },
    Table {
        name: "notes",
        sealed: &[rec("note.v1"), summary("note.v1")],
        note: "notes; data and summary both sealed under note_aad (store/notes.rs:note_aad; store-sql notes.rs:seal_note)",
    },
    Table {
        name: "templates",
        sealed: &[rec("template.v1")],
        note: "journal/note/meeting templates (store/notes.rs:template_aad)",
    },
    Table { name: "tasks", sealed: &[rec("task.v1")], note: "tasks (store/tasks.rs:task_aad)" },
    Table {
        name: "projects",
        sealed: &[rec("project.v1")],
        note: "projects (store/tasks.rs:project_aad)",
    },
    Table {
        name: "time_blocks",
        sealed: &[rec("block.v1")],
        note: "time blocks; the word is block, not time_block (store/tasks.rs:block_aad)",
    },
    Table {
        name: "trackers",
        sealed: &[rec("tracker.v1")],
        note: "habit/metric trackers (store/trackers.rs:tracker_aad)",
    },
    Table {
        name: "readings",
        sealed: &[rec("reading.v1")],
        note: "tracker readings (store/trackers.rs:reading_aad)",
    },
    Table {
        name: "items",
        sealed: &[rec("item.v1")],
        note: "library items (store/library.rs:item_aad)",
    },
    Table {
        name: "kinds",
        sealed: &[rec("kind.v1")],
        note: "library shelves (store/library.rs:kind_aad)",
    },
    Table {
        name: "logs",
        sealed: &[rec("log.v1")],
        note: "library log entries (store/library.rs:log_aad)",
    },
    Table {
        name: "keep_in_touch",
        sealed: &[single(Label::everyday("keep_in_touch.v1", &[]))],
        note: "singleton id=1, the keep-in-touch record; constant label (store/library.rs:keep_in_touch_aad)",
    },
    Table {
        name: "purposes",
        sealed: &[],
        note: "pointer table (record_kind, record_id, purpose_kind, purpose_id), all clear; kind words are values, not AAD",
    },
    Table {
        name: "roles",
        sealed: &[rec("role.v1")],
        note: "areas: the table and the AAD word are still `role` (store/purpose.rs:area_aad)",
    },
    Table { name: "goals", sealed: &[rec("goal.v1")], note: "goals (store/purpose.rs:goal_aad)" },
    Table {
        name: "routines",
        sealed: &[rec("routine.v1")],
        note: "routines (store/routines.rs:routine_aad)",
    },
    Table {
        name: "routine_runs",
        sealed: &[rec("run.v1")],
        note: "routine runs; the word is run, not routine_run (store/routines.rs:run_aad)",
    },
    Table {
        name: "profile",
        sealed: &[single(Label::everyday("profile.v1", &[]))],
        note: "singleton id=1, About you; constant label (profile.rs:profile_aad)",
    },
    Table {
        name: "karma_book",
        sealed: &[single(Label::karmayoga("karma-book.v1", &[]))],
        note: "singleton id=1, the karma book; sealed under the karmayoga family (karma.rs:book_aad)",
    },
    Table {
        name: "assistant_book",
        sealed: &[single(Label::jatayu("assistant-book.v1", &[]))],
        note: "singleton id=1; already spelled jatayu. in format 1 (agent/proactive.rs:book_aad)",
    },
    Table {
        name: "setup_progress",
        sealed: &[single(Label::jatayu("setup-progress.v1", &[]))],
        note: "singleton id=1, onboarding progress; already spelled jatayu. in format 1 (setup.rs:setup_aad)",
    },
    Table {
        name: "trash",
        sealed: &[
            Sealed::dek("summary", Label::jatayu("trash_summary.v1", &["id"]), Plain::Json),
            Sealed::dek("data", Label::jatayu("trash.v1", &["id"]), Plain::Json),
        ],
        note: "Recently deleted; summary and data sealed apart, both already jatayu. in format 1 (trash/mod.rs:trash_aad, trash_summary_aad)",
    },
    Table {
        name: "proposals",
        sealed: &[rec("proposal.v1")],
        note: "assistant proposals (store/proposals.rs:proposal_aad)",
    },
    Table {
        name: "proposal_traces",
        sealed: &[single(Label::everyday("proposal_traces.v1", &[]))],
        note: "singleton id=1; constant label (store/proposals.rs:proposal_traces_aad)",
    },
    Table {
        name: "notices",
        sealed: &[
            Sealed::dek("settings", Label::jatayu("notice-settings.v1", &[]), Plain::Json),
            Sealed::dek("log", Label::jatayu("notice-log.v1", &[]), Plain::Json),
        ],
        note: "singleton id=1 with two NULLABLE sealed halves, either may be absent; already jatayu. (notice.rs:settings_aad, log_aad)",
    },
    Table {
        name: "writing_assists",
        sealed: &[rec("writing_assist.v1")],
        note: "writing-help uses (store/writing.rs:writing_assist_aad)",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{KeyRef, Row};
    use rusqlite::types::Value;

    const ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    fn row(cols: &[(&str, Value)]) -> Row {
        Row { cols: cols.iter().map(|(n, v)| (n.to_string(), v.clone())).collect() }
    }

    fn id_row() -> Row {
        row(&[("id", Value::Text(ID.into())), ("data", Value::Blob(vec![]))])
    }

    fn table(name: &str) -> &'static Table {
        TABLES.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no table {name}"))
    }

    fn check(name: &str, column: &str, row: &Row, old: &str, new: &str) {
        let s = table(name).sealed.iter().find(|s| s.column == column).expect("sealed column");
        assert_eq!(s.key, KeyRef::Dek);
        assert_eq!(s.aad.old(row).unwrap(), old.as_bytes(), "{name}.{column} old");
        assert_eq!(s.aad.new(row).unwrap(), new.as_bytes(), "{name}.{column} new");
    }

    #[test]
    fn entries_seal_data_and_summary_under_the_same_label() {
        let r = id_row();
        let old = format!("everyday.entry.v1:{ID}");
        let new = format!("jatayu.entry.v1:{ID}");
        check("entries", "data", &r, &old, &new);
        check("entries", "summary", &r, &old, &new);
        check(
            "notes",
            "summary",
            &r,
            &format!("everyday.note.v1:{ID}"),
            &format!("jatayu.note.v1:{ID}"),
        );
    }

    #[test]
    fn areas_and_runs_keep_their_legacy_words() {
        let r = id_row();
        check(
            "roles",
            "data",
            &r,
            &format!("everyday.role.v1:{ID}"),
            &format!("jatayu.role.v1:{ID}"),
        );
        check(
            "routine_runs",
            "data",
            &r,
            &format!("everyday.run.v1:{ID}"),
            &format!("jatayu.run.v1:{ID}"),
        );
        check(
            "time_blocks",
            "data",
            &r,
            &format!("everyday.block.v1:{ID}"),
            &format!("jatayu.block.v1:{ID}"),
        );
    }

    #[test]
    fn singletons_have_no_key_part() {
        let r = row(&[("id", Value::Integer(1)), ("data", Value::Blob(vec![]))]);
        check("profile", "data", &r, "everyday.profile.v1", "jatayu.profile.v1");
        check("karma_book", "data", &r, "karmayoga.karma-book.v1", "jatayu.karma-book.v1");
        check("keep_in_touch", "data", &r, "everyday.keep_in_touch.v1", "jatayu.keep_in_touch.v1");
        check(
            "proposal_traces",
            "data",
            &r,
            "everyday.proposal_traces.v1",
            "jatayu.proposal_traces.v1",
        );
    }

    #[test]
    fn labels_already_spelled_jatayu_stay_jatayu() {
        let r = row(&[("id", Value::Integer(1))]);
        check("assistant_book", "data", &r, "jatayu.assistant-book.v1", "jatayu.assistant-book.v1");
        check("setup_progress", "data", &r, "jatayu.setup-progress.v1", "jatayu.setup-progress.v1");
        check("notices", "settings", &r, "jatayu.notice-settings.v1", "jatayu.notice-settings.v1");
        check("notices", "log", &r, "jatayu.notice-log.v1", "jatayu.notice-log.v1");
        let t = id_row();
        check(
            "trash",
            "data",
            &t,
            &format!("jatayu.trash.v1:{ID}"),
            &format!("jatayu.trash.v1:{ID}"),
        );
        check(
            "trash",
            "summary",
            &t,
            &format!("jatayu.trash_summary.v1:{ID}"),
            &format!("jatayu.trash_summary.v1:{ID}"),
        );
    }

    #[test]
    fn writing_assist_and_proposal_words_are_underscored_or_plain() {
        let r = id_row();
        check(
            "writing_assists",
            "data",
            &r,
            &format!("everyday.writing_assist.v1:{ID}"),
            &format!("jatayu.writing_assist.v1:{ID}"),
        );
        check(
            "proposals",
            "data",
            &r,
            &format!("everyday.proposal.v1:{ID}"),
            &format!("jatayu.proposal.v1:{ID}"),
        );
    }

    #[test]
    fn every_table_is_listed_once_and_clear_tables_seal_nothing() {
        let mut names: Vec<_> = TABLES.iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 27);
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 27);
        assert!(table("purposes").sealed.is_empty());
    }
}
