//! Table group 2: accounts, calendars and mail.
//!
//! Every label here is spelled as format 1 spelled it (`everyday.*`), as a
//! literal: nothing calls jatayu_core's `*_aad` functions, which will change
//! to `jatayu.*` in 1.0. Keys are all text forms of typed ids (a `Uuid`
//! newtype's Display is lowercase hyphenated, exactly what the store binds
//! into the clear `id` column via `id.to_string()`).

#[cfg(test)]
use super::{Aad, Family, KeyRef, Row};
use super::{Label, Plain, Sealed, Table};

pub const TABLES: &[Table] = &[
    Table {
        name: "accounts",
        sealed: &[Sealed::dek("data", Label::everyday("account.v1", &["id"]), Plain::Json)],
        note: "one mail/calendar account; AAD from crates/jatayu-core/src/store/accounts.rs:account_aad (RecordKind::Account 'account')",
    },
    Table {
        name: "account_calendars",
        sealed: &[],
        note: "join: which calendars an account feeds; clear ids only, nothing sealed",
    },
    Table {
        name: "calendars",
        sealed: &[Sealed::dek("data", Label::everyday("calendar.v1", &["id"]), Plain::Json)],
        note: "one calendar; AAD crates/jatayu-core/src/store/calendars.rs:calendar_aad",
    },
    Table {
        name: "events",
        sealed: &[Sealed::dek("data", Label::everyday("event.v1", &["id"]), Plain::Json)],
        note: "one calendar event; AAD crates/jatayu-core/src/store/calendars.rs:event_aad",
    },
    Table {
        name: "mailboxes",
        sealed: &[Sealed::dek("data", Label::everyday("mailbox.v1", &["id"]), Plain::Json)],
        note: "one IMAP mailbox/folder; AAD crates/jatayu-core/src/store/mail.rs:mailbox_aad",
    },
    Table {
        name: "threads",
        sealed: &[Sealed::dek("data", Label::everyday("thread.v1", &["id"]), Plain::Json)],
        note: "one conversation thread; AAD crates/jatayu-core/src/store/mail.rs:thread_aad",
    },
    Table {
        name: "thread_mailboxes",
        sealed: &[],
        note: "join: thread filed in mailbox, with clear sort/flag columns; nothing sealed",
    },
    Table {
        name: "hidden_thread_mailboxes",
        sealed: &[],
        note: "join: threads hidden from a mailbox; clear ids only, nothing sealed",
    },
    Table {
        name: "mail_messages",
        sealed: &[Sealed::dek("data", Label::everyday("mail_message.v1", &["id"]), Plain::Json)],
        note: "one message header record (word mail_message, not message); AAD store/mail.rs:message_aad",
    },
    Table {
        name: "message_mailboxes",
        sealed: &[],
        note: "join: message in mailbox with IMAP uid; clear only, nothing sealed",
    },
    Table {
        name: "bodies",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("mail_body.v1", &["message_id"]),
            Plain::Json,
        )],
        note: "one message body record, bound to the message id (column message_id, not id); AAD store/mail.rs:body_aad",
    },
    Table {
        name: "drafts",
        sealed: &[Sealed::dek("data", Label::everyday("draft.v1", &["id"]), Plain::Json)],
        note: "one draft; AAD crates/jatayu-core/src/store/mail.rs:draft_aad",
    },
    Table {
        name: "ops",
        sealed: &[Sealed::dek("data", Label::everyday("op.v1", &["id"]), Plain::Json)],
        note: "one queued mail operation; AAD crates/jatayu-core/src/store/mail.rs:op_aad",
    },
    Table {
        name: "mail_category_rules",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("mail_category_rules.v1", &["account_id"]),
            Plain::Json,
        )],
        note: "one account's category rules, keyed by account_id; AAD store/mail.rs:category_rules_aad",
    },
    Table {
        name: "mail_contacts",
        sealed: &[Sealed::dek("data", Label::everyday("mail_contacts.v1", &[]), Plain::Json)],
        note: "singleton row (ContactBook), fixed AAD with no id; AAD store/mail.rs:contacts_aad",
    },
    Table {
        name: "mail_draft_recounted_accounts",
        sealed: &[],
        note: "bookkeeping: accounts whose draft counts were recounted once; clear only",
    },
    Table {
        name: "mail_keyed_accounts",
        sealed: &[],
        note: "bookkeeping: accounts whose message keys were built; clear only",
    },
    Table {
        name: "mail_message_keys",
        sealed: &[],
        note: "lookup: (account, keyed Message-ID hash) -> message; keyed with subkey everyday.mail.message-id.v1, the column itself is not sealed",
    },
    Table {
        name: "mail_packs",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("mailpack.row.v1", &["account_id", "id"]),
            Plain::Bytes,
        )],
        note: "raw message bytes in a table (Postgres backend; empty on SQLite); AAD crates/jatayu-store-sql/src/packs.rs:row_aad binds account then id",
    },
    Table {
        name: "mail_remote_image_settings",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("mail_remote_image_settings.v1", &[]),
            Plain::Json,
        )],
        note: "singleton row (remote-image allow-list), fixed AAD with no id; AAD store/mail.rs:remote_image_settings_aad",
    },
    Table {
        name: "mail_sorting",
        sealed: &[Sealed::dek("data", Label::everyday("mail_sorting.v1", &[]), Plain::Json)],
        note: "singleton row (sorting settings), fixed AAD with no id; AAD store/mail.rs:mail_sorting_aad",
    },
    Table {
        name: "mail_voice_learning",
        sealed: &[Sealed::dek("data", Label::everyday("mail_voice_learning.v1", &[]), Plain::Json)],
        note: "singleton row (voice learning), fixed AAD with no id; AAD store/mail.rs:voice_learning_aad",
    },
    Table {
        name: "mail_writing",
        sealed: &[Sealed::dek("data", Label::everyday("mail_writing.v1", &[]), Plain::Json)],
        note: "singleton row (writing settings), fixed AAD with no id; AAD store/mail.rs:mail_writing_aad",
    },
    Table {
        name: "record_secrets",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("record-secret.v1", &["owner_kind", "owner_id"]),
            Plain::Bytes,
        )],
        note: "per-record secrets (refresh tokens...); AAD crates/jatayu-core/src/store/secrets.rs:record_secret_aad binds kind then owner",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::types::Value;

    const ID: &str = "01234567-89ab-cdef-0123-456789abcdef";
    const ACC: &str = "fedcba98-7654-3210-fedc-ba9876543210";

    fn row(cols: &[(&str, &str)]) -> Row {
        Row {
            cols: cols.iter().map(|(n, v)| (n.to_string(), Value::Text(v.to_string()))).collect(),
        }
    }

    fn table(name: &str) -> &'static Table {
        TABLES.iter().find(|t| t.name == name).unwrap()
    }

    fn check(name: &str, r: &Row, old: &str, new: &str) {
        let t = table(name);
        assert_eq!(t.sealed.len(), 1, "{name}");
        assert_eq!(t.sealed[0].key, KeyRef::Dek);
        assert_eq!(t.sealed[0].aad.old(r).unwrap(), old.as_bytes(), "{name} old");
        assert_eq!(t.sealed[0].aad.new(r).unwrap(), new.as_bytes(), "{name} new");
    }

    #[test]
    fn mail_message_is_not_message() {
        check(
            "mail_messages",
            &row(&[("id", ID)]),
            "everyday.mail_message.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.mail_message.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn body_is_bound_to_message_id() {
        check(
            "bodies",
            &row(&[("message_id", ID)]),
            "everyday.mail_body.v1:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.mail_body.v1:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn category_rules_by_account() {
        check(
            "mail_category_rules",
            &row(&[("account_id", ACC)]),
            "everyday.mail_category_rules.v1:fedcba98-7654-3210-fedc-ba9876543210",
            "jatayu.mail_category_rules.v1:fedcba98-7654-3210-fedc-ba9876543210",
        );
    }

    #[test]
    fn pack_row_binds_account_then_id() {
        check(
            "mail_packs",
            &row(&[("id", ID), ("account_id", ACC)]),
            "everyday.mailpack.row.v1:fedcba98-7654-3210-fedc-ba9876543210:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.mailpack.row.v1:fedcba98-7654-3210-fedc-ba9876543210:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn record_secret_binds_kind_then_owner() {
        check(
            "record_secrets",
            &row(&[("owner_kind", "account"), ("owner_id", ID)]),
            "everyday.record-secret.v1:account:01234567-89ab-cdef-0123-456789abcdef",
            "jatayu.record-secret.v1:account:01234567-89ab-cdef-0123-456789abcdef",
        );
    }

    #[test]
    fn singletons_have_no_key_part() {
        let r = Row { cols: vec![("id".into(), Value::Integer(1))] };
        check("mail_sorting", &r, "everyday.mail_sorting.v1", "jatayu.mail_sorting.v1");
        check("mail_contacts", &r, "everyday.mail_contacts.v1", "jatayu.mail_contacts.v1");
        check(
            "mail_remote_image_settings",
            &r,
            "everyday.mail_remote_image_settings.v1",
            "jatayu.mail_remote_image_settings.v1",
        );
        check(
            "mail_voice_learning",
            &r,
            "everyday.mail_voice_learning.v1",
            "jatayu.mail_voice_learning.v1",
        );
        check("mail_writing", &r, "everyday.mail_writing.v1", "jatayu.mail_writing.v1");
    }

    #[test]
    fn plain_record_ids() {
        let r = row(&[("id", ID)]);
        for (name, word) in [
            ("accounts", "account"),
            ("calendars", "calendar"),
            ("events", "event"),
            ("mailboxes", "mailbox"),
            ("threads", "thread"),
            ("drafts", "draft"),
            ("ops", "op"),
        ] {
            check(name, &r, &format!("everyday.{word}.v1:{ID}"), &format!("jatayu.{word}.v1:{ID}"));
        }
    }

    #[test]
    fn every_table_listed_once() {
        assert_eq!(TABLES.len(), 24);
        let _ = (Family::Everyday, Plain::Json);
        let _: Option<Aad> = None;
    }
}
