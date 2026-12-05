//! Table group 3: the assistant (conversations, memories, skills, settings),
//! jobs, connections, meetings, the Feed / news tables and backup settings.
//!
//! Every value here is sealed with the data key itself (no subkeys). The
//! labels are spelled out as literals on purpose: the shipped crates drop the
//! old spellings in phase 2, and this tool must keep reading format 1.

#[allow(unused_imports)]
use super::{Aad, Family, KeyRef, Label, Plain, Row, Sealed, Table};

/// A singleton whose one `data` column is sealed under a key-less label.
macro_rules! singleton {
    ($name:literal, $label:expr, $note:literal) => {
        Table { name: $name, sealed: &[Sealed::dek("data", $label, Plain::Json)], note: $note }
    };
}

pub const TABLES: &[Table] = &[
    Table {
        name: "conversations",
        sealed: &[Sealed::dek("data", Label::everyday("conversation.v1", &["id"]), Plain::Json)],
        note: "assistant conversations; jatayu-core/src/store/agent.rs:conversation_aad",
    },
    Table {
        name: "messages",
        sealed: &[Sealed::dek("data", Label::everyday("message.v1", &["id"]), Plain::Json)],
        note: "assistant messages (conversation_id is clear, not in the AAD); store/agent.rs:message_aad",
    },
    Table {
        name: "memories",
        sealed: &[Sealed::dek("data", Label::everyday("memory.v1", &["id"]), Plain::Json)],
        note: "assistant memories; store/agent.rs:memory_aad",
    },
    Table {
        name: "skills",
        sealed: &[Sealed::dek("data", Label::everyday("skill.v1", &["id"]), Plain::Json)],
        note: "assistant skills; store/agent.rs:skill_aad",
    },
    singleton!(
        "agent_settings",
        Label::everyday("agent-settings.v1", &[]),
        "singleton (id = 1); store/agent.rs:settings_aad"
    ),
    singleton!(
        "agent_secret",
        Label::everyday("agent-secret.v1", &[]),
        "singleton (id = 1), a JSON string holding the API key; store/agent.rs:secret_aad"
    ),
    singleton!(
        "chat_settings",
        Label::everyday("chat-settings.v1", &[]),
        "singleton (id = 1); store/agent.rs:chat_settings_aad"
    ),
    singleton!(
        "model_settings",
        Label::everyday("model-settings.v1", &[]),
        "singleton (id = 1); llm.rs:model_settings_aad"
    ),
    Table {
        name: "jobs",
        sealed: &[Sealed::dek("data", Label::everyday("job.v1", &["id"]), Plain::Json)],
        note: "background jobs; store/jobs.rs:job_aad",
    },
    Table {
        name: "connections",
        sealed: &[
            Sealed::dek("settings", Label::karmayoga("connection-settings.v1", &[]), Plain::Json),
            Sealed::dek("states", Label::karmayoga("connection-states.v1", &[]), Plain::Json),
        ],
        note: "MCP connections singleton, both columns nullable; connection.rs:settings_aad/states_aad",
    },
    Table {
        name: "recordings",
        sealed: &[Sealed::dek("data", Label::everyday("recording.v1", &["id"]), Plain::Json)],
        note: "meeting recordings; meeting.rs:recording_aad",
    },
    Table {
        name: "transcripts",
        sealed: &[Sealed::dek("data", Label::everyday("transcript.v1", &["id"]), Plain::Json)],
        note: "meeting transcripts (keyed by its own id, not note_id); meeting.rs:transcript_aad",
    },
    Table {
        name: "voiceprints",
        sealed: &[Sealed::dek("data", Label::everyday("voiceprint.v1", &["id"]), Plain::Json)],
        note: "speaker voiceprints; meeting.rs:voiceprint_aad",
    },
    singleton!(
        "meeting_settings",
        Label::everyday("meeting-settings.v1", &[]),
        "singleton (id = 1); meeting.rs:SETTINGS_AAD"
    ),
    Table {
        name: "news_bodies",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("story_body.v1", &["story_id"]),
            Plain::Json,
        )],
        note: "a story's body, keyed by its story's id under its own word; store/news.rs:story_body_aad",
    },
    Table {
        name: "news_fetch",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("news_fetch.v1", &["source_id"]),
            Plain::Json,
        )],
        note: "per-source fetch state, keyed by source_id; store/news.rs:fetch_state_aad",
    },
    Table {
        name: "news_sources",
        sealed: &[Sealed::dek("data", Label::everyday("news_source.v1", &["id"]), Plain::Json)],
        note: "Feed sources (word has an underscore); store/news.rs:source_aad",
    },
    Table {
        name: "news_stories",
        sealed: &[Sealed::dek("data", Label::everyday("story.v1", &["id"]), Plain::Json)],
        note: "Feed stories (dedupe_key is a clear keyed token); store/news.rs:story_aad",
    },
    Table {
        name: "news_story_files",
        sealed: &[],
        note: "clear side table: which stories link a file; nothing sealed",
    },
    Table {
        name: "feed_consumed",
        sealed: &[Sealed::dek("data", Label::karmayoga("consumption.v1", &["id"]), Plain::Json)],
        note: "Feed consumption (target is clear, not in the AAD); store/news.rs:consumption_aad",
    },
    Table {
        name: "feed_queue",
        sealed: &[Sealed::dek("data", Label::karmayoga("queue_entry.v1", &["id"]), Plain::Json)],
        note: "Up Next queue (target is clear, not in the AAD); store/news.rs:queue_entry_aad",
    },
    Table {
        name: "feed_ranks",
        sealed: &[Sealed::dek("data", Label::karmayoga("rank.v1", &["target"]), Plain::Json)],
        note: "Feed ranks, keyed by target = ContentRef::key(); store/news.rs:rank_aad",
    },
    singleton!(
        "feed_settings",
        Label::karmayoga("feed_settings.v1", &[]),
        "singleton (id = 1); store/news.rs:feed_settings_aad"
    ),
    Table {
        name: "backup_settings",
        sealed: &[
            Sealed::dek("settings", Label::karmayoga("backup-settings.v1", &[]), Plain::Json),
            Sealed::dek("status", Label::karmayoga("backup-status.v1", &[]), Plain::Json),
        ],
        note: "backup singleton, both columns nullable; backup.rs:settings_aad/status_aad",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::types::Value;

    const ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    fn row(cols: &[(&str, Value)]) -> Row {
        Row { cols: cols.iter().map(|(n, v)| (n.to_string(), v.clone())).collect() }
    }

    fn table(name: &str) -> &'static Table {
        TABLES.iter().find(|t| t.name == name).unwrap()
    }

    fn check(table_name: &str, column: &str, r: &Row, old: &str, new: &str) {
        let s = table(table_name).sealed.iter().find(|s| s.column == column).unwrap();
        assert_eq!(s.key, KeyRef::Dek);
        assert_eq!(s.aad.old(r).unwrap(), old.as_bytes(), "{table_name}.{column} old");
        assert_eq!(s.aad.new(r).unwrap(), new.as_bytes(), "{table_name}.{column} new");
    }

    #[test]
    fn id_keyed_tables() {
        let r = row(&[("id", Value::Text(ID.into()))]);
        check(
            "conversations",
            "data",
            &r,
            "everyday.conversation.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.conversation.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        check(
            "jobs",
            "data",
            &r,
            "everyday.job.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.job.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        check(
            "voiceprints",
            "data",
            &r,
            "everyday.voiceprint.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.voiceprint.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn transcript_is_keyed_by_its_own_id_not_the_note() {
        let r = row(&[
            ("id", Value::Text(ID.into())),
            ("note_id", Value::Text("ffffffff-ffff-ffff-ffff-ffffffffffff".into())),
        ]);
        check(
            "transcripts",
            "data",
            &r,
            "everyday.transcript.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.transcript.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn news_words_differ_from_their_table_names() {
        let src = row(&[("id", Value::Text(ID.into()))]);
        check(
            "news_sources",
            "data",
            &src,
            "everyday.news_source.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.news_source.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        check(
            "news_stories",
            "data",
            &src,
            "everyday.story.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.story.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        let body = row(&[("story_id", Value::Text(ID.into()))]);
        check(
            "news_bodies",
            "data",
            &body,
            "everyday.story_body.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.story_body.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        let fetch = row(&[("source_id", Value::Text(ID.into()))]);
        check(
            "news_fetch",
            "data",
            &fetch,
            "everyday.news_fetch.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.news_fetch.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn feed_tables_are_karmayoga_labels() {
        let r = row(&[("id", Value::Text(ID.into())), ("target", Value::Text("story:abc".into()))]);
        check(
            "feed_queue",
            "data",
            &r,
            "karmayoga.queue_entry.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.queue_entry.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        check(
            "feed_consumed",
            "data",
            &r,
            "karmayoga.consumption.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.consumption.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
        check("feed_ranks", "data", &r, "karmayoga.rank.v1:story:abc", "jatayu.rank.v1:story:abc");
    }

    #[test]
    fn singletons_have_no_key_part() {
        let r = row(&[("id", Value::Integer(1))]);
        check(
            "agent_settings",
            "data",
            &r,
            "everyday.agent-settings.v1",
            "jatayu.agent-settings.v1",
        );
        check(
            "meeting_settings",
            "data",
            &r,
            "everyday.meeting-settings.v1",
            "jatayu.meeting-settings.v1",
        );
        check("feed_settings", "data", &r, "karmayoga.feed_settings.v1", "jatayu.feed_settings.v1");
        check(
            "connections",
            "states",
            &r,
            "karmayoga.connection-states.v1",
            "jatayu.connection-states.v1",
        );
        check(
            "backup_settings",
            "status",
            &r,
            "karmayoga.backup-status.v1",
            "jatayu.backup-status.v1",
        );
    }
}
