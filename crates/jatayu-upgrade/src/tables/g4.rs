//! Table group 4: files, health, money and screen time.
//!
//! Every label here is spelled out as a literal (see the module docs of
//! `tables`): nothing calls `jatayu_core`'s `*_aad` functions, so this file
//! keeps working once the shipped crates say `jatayu.`.

#[allow(unused_imports)]
use super::{Aad, Family, KeyRef, Label, Plain, Row, Sealed, Table};
use crate::Result;

/// `everyday.file.v1:<id>#index`: the file's own label plus a suffix, so an
/// index cannot open as a record. Not of the `<word>:<cols>` shape.
fn file_idx_old(row: &Row) -> Result<Vec<u8>> {
    Ok(format!("everyday.file.v1:{}#index", row.text("id")?).into_bytes())
}

fn file_idx_new(row: &Row) -> Result<Vec<u8>> {
    Ok(format!("jatayu.file.v1:{}#index", row.text("id")?).into_bytes())
}

pub const TABLES: &[Table] = &[
    Table {
        name: "album_files",
        sealed: &[],
        note: "join table album <-> file with a position; nothing sealed (crates/jatayu-store-sql/src/files.rs)",
    },
    Table {
        name: "albums",
        sealed: &[Sealed::dek("data", Label::everyday("album.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.album.v1:<id>; crates/jatayu-core/src/store/files.rs:album_aad",
    },
    Table {
        name: "file_refs",
        sealed: &[],
        note: "what refers to a file (owner_kind, owner_id), clear; nothing sealed (crates/jatayu-store-sql/src/files.rs)",
    },
    Table {
        name: "files",
        sealed: &[
            Sealed::dek("data", Label::everyday("file.v1", &["id"]), Plain::Json),
            Sealed {
                column: "idx",
                aad: Aad::Custom { old: file_idx_old, new: file_idx_new },
                key: KeyRef::Dek,
                plain: Plain::Json,
            },
        ],
        note: "file catalog; data under everyday.file.v1:<id>, idx (NULLABLE: path+hash index, only some files) under that plus #index; crates/jatayu-store-sql/src/files.rs:index_aad, jatayu-core store/files.rs:file_aad",
    },
    Table {
        name: "files_settings",
        sealed: &[Sealed::dek("data", Label::karmayoga("files-settings.v1", &[]), Plain::Json)],
        note: "singleton id=1; label has no key and is the karmayoga family; crates/jatayu-core/src/store/files.rs:files_settings_aad",
    },
    Table {
        name: "health_allergies",
        sealed: &[Sealed::dek("data", Label::everyday("allergy.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.allergy.v1:<id>; crates/jatayu-core/src/store/health.rs:allergy_aad",
    },
    Table {
        name: "health_conditions",
        sealed: &[Sealed::dek("data", Label::everyday("condition.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.condition.v1:<id>; crates/jatayu-core/src/store/health.rs:condition_aad",
    },
    Table {
        name: "health_documents",
        sealed: &[Sealed::dek("data", Label::everyday("health_document.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.health_document.v1:<id>; crates/jatayu-core/src/store/health.rs:health_document_aad",
    },
    Table {
        name: "health_doses",
        sealed: &[Sealed::dek("data", Label::everyday("dose.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.dose.v1:<id>; crates/jatayu-core/src/store/health.rs:dose_aad",
    },
    Table {
        name: "health_foods",
        sealed: &[Sealed::dek("data", Label::everyday("food.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.food.v1:<id>; crates/jatayu-core/src/store/health.rs:food_aad",
    },
    Table {
        name: "health_labs",
        sealed: &[Sealed::dek("data", Label::everyday("lab_result.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.lab_result.v1:<id>; crates/jatayu-core/src/store/health.rs:lab_result_aad",
    },
    Table {
        name: "health_meals",
        sealed: &[Sealed::dek("data", Label::everyday("meal.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.meal.v1:<id>; crates/jatayu-core/src/store/health.rs:meal_aad",
    },
    Table {
        name: "health_medications",
        sealed: &[Sealed::dek("data", Label::everyday("medication.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.medication.v1:<id>; crates/jatayu-core/src/store/health.rs:medication_aad",
    },
    Table {
        name: "health_series",
        sealed: &[
            Sealed::dek(
                "data",
                Label::everyday("health_series.v1", &["series", "day"]),
                Plain::Json,
            ),
            Sealed::dek(
                "summary",
                Label::everyday("health_summary.v1", &["series", "day"]),
                Plain::Json,
            ),
        ],
        note: "one row per (series keyed-hash, UTC day); data and summary have different words; crates/jatayu-core/src/store/health.rs:health_series_aad, health_summary_aad",
    },
    Table {
        name: "health_settings",
        sealed: &[Sealed::dek("data", Label::everyday("health-settings.v1", &[]), Plain::Json)],
        note: "singleton id=1, hyphenated word; crates/jatayu-core/src/store/health.rs:health_settings_aad",
    },
    Table {
        name: "health_sources",
        sealed: &[Sealed::dek("data", Label::everyday("health_source.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.health_source.v1:<id>; crates/jatayu-core/src/store/health.rs:health_source_aad",
    },
    Table {
        name: "health_workouts",
        sealed: &[Sealed::dek("data", Label::everyday("workout.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.workout.v1:<id>; crates/jatayu-core/src/store/health.rs:workout_aad",
    },
    Table {
        name: "money_accounts",
        sealed: &[Sealed::dek("data", Label::everyday("bank_account.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.bank_account.v1:<id>; crates/jatayu-core/src/store/money.rs:bank_account_aad",
    },
    Table {
        name: "money_balances",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("balance.v1", &["account_id", "day"]),
            Plain::Json,
        )],
        note: "balance per account per day, key account_id:day; crates/jatayu-core/src/store/money.rs:balance_aad",
    },
    Table {
        name: "money_categories",
        sealed: &[Sealed::dek("data", Label::everyday("money_category.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.money_category.v1:<id>; crates/jatayu-core/src/store/money.rs:money_category_aad",
    },
    Table {
        name: "money_link_state",
        sealed: &[Sealed::dek(
            "data",
            Label::everyday("bank_link_state.v1", &["link_id"]),
            Plain::Json,
        )],
        note: "sync state per bank link, keyed by link_id (not id); crates/jatayu-core/src/store/money.rs:link_state_aad",
    },
    Table {
        name: "money_links",
        sealed: &[Sealed::dek("data", Label::everyday("bank_link.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.bank_link.v1:<id>; crates/jatayu-core/src/store/money.rs:bank_link_aad",
    },
    Table {
        name: "money_rules",
        sealed: &[Sealed::dek("data", Label::everyday("money_rule.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.money_rule.v1:<id>; crates/jatayu-core/src/store/money.rs:money_rule_aad",
    },
    Table {
        name: "money_txns",
        sealed: &[Sealed::dek("data", Label::everyday("txn.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.txn.v1:<id>; crates/jatayu-core/src/store/money.rs:txn_aad",
    },
    Table {
        name: "screen_apps",
        sealed: &[Sealed::dek("data", Label::everyday("screen_app.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.screen_app.v1:<id>; crates/jatayu-core/src/store/screentime.rs:screen_app_aad",
    },
    Table {
        name: "screen_categories",
        sealed: &[Sealed::dek("data", Label::everyday("screen_category.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.screen_category.v1:<id>; crates/jatayu-core/src/store/screentime.rs:screen_category_aad",
    },
    Table {
        name: "screen_settings",
        sealed: &[Sealed::dek("data", Label::everyday("screen-settings.v1", &[]), Plain::Json)],
        note: "singleton id=1, hyphenated word; crates/jatayu-core/src/store/screentime.rs:screen_settings_aad",
    },
    Table {
        name: "screen_spans",
        sealed: &[Sealed::dek("data", Label::everyday("screen_span.v1", &["id"]), Plain::Json)],
        note: "records sealed as everyday.screen_span.v1:<id>; crates/jatayu-core/src/store/screentime.rs:screen_span_aad",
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
    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }
    fn table(name: &str) -> &'static Table {
        TABLES.iter().find(|t| t.name == name).unwrap()
    }
    fn check(name: &str, col: &str, r: &Row, old: &str, new: &str) {
        let s = table(name).sealed.iter().find(|s| s.column == col).unwrap();
        assert_eq!(String::from_utf8(s.aad.old(r).unwrap()).unwrap(), old);
        assert_eq!(String::from_utf8(s.aad.new(r).unwrap()).unwrap(), new);
    }

    #[test]
    fn every_table_listed_once() {
        let mut names: Vec<_> = TABLES.iter().map(|t| t.name).collect();
        names.sort();
        let n = names.len();
        names.dedup();
        assert_eq!(n, names.len());
        assert_eq!(n, 28);
    }

    #[test]
    fn file_data_and_index() {
        let r = row(&[("id", text(ID))]);
        check(
            "files",
            "data",
            &r,
            &format!("everyday.file.v1:{ID}"),
            &format!("jatayu.file.v1:{ID}"),
        );
        check(
            "files",
            "idx",
            &r,
            &format!("everyday.file.v1:{ID}#index"),
            &format!("jatayu.file.v1:{ID}#index"),
        );
    }

    #[test]
    fn files_settings_is_karmayoga_without_key() {
        let r = row(&[("id", Value::Integer(1))]);
        check(
            "files_settings",
            "data",
            &r,
            "karmayoga.files-settings.v1",
            "jatayu.files-settings.v1",
        );
    }

    #[test]
    fn health_series_data_and_summary() {
        let r = row(&[("series", text("abc123")), ("day", text("2026-11-30"))]);
        check(
            "health_series",
            "data",
            &r,
            "everyday.health_series.v1:abc123:2026-11-30",
            "jatayu.health_series.v1:abc123:2026-11-30",
        );
        check(
            "health_series",
            "summary",
            &r,
            "everyday.health_summary.v1:abc123:2026-11-30",
            "jatayu.health_summary.v1:abc123:2026-11-30",
        );
    }

    #[test]
    fn money_balance_and_link_state() {
        let r = row(&[("account_id", text(ID)), ("day", text("2026-01-01"))]);
        check(
            "money_balances",
            "data",
            &r,
            &format!("everyday.balance.v1:{ID}:2026-01-01"),
            &format!("jatayu.balance.v1:{ID}:2026-01-01"),
        );
        let r = row(&[("link_id", text(ID))]);
        check(
            "money_link_state",
            "data",
            &r,
            &format!("everyday.bank_link_state.v1:{ID}"),
            &format!("jatayu.bank_link_state.v1:{ID}"),
        );
    }

    #[test]
    fn hyphenated_singletons_and_record_words() {
        let r = row(&[("id", Value::Integer(1))]);
        check(
            "health_settings",
            "data",
            &r,
            "everyday.health-settings.v1",
            "jatayu.health-settings.v1",
        );
        check(
            "screen_settings",
            "data",
            &r,
            "everyday.screen-settings.v1",
            "jatayu.screen-settings.v1",
        );
        let r = row(&[("id", text(ID))]);
        check(
            "health_labs",
            "data",
            &r,
            &format!("everyday.lab_result.v1:{ID}"),
            &format!("jatayu.lab_result.v1:{ID}"),
        );
        check(
            "money_links",
            "data",
            &r,
            &format!("everyday.bank_link.v1:{ID}"),
            &format!("jatayu.bank_link.v1:{ID}"),
        );
        check(
            "screen_spans",
            "data",
            &r,
            &format!("everyday.screen_span.v1:{ID}"),
            &format!("jatayu.screen_span.v1:{ID}"),
        );
    }
}
