//! What the census searches opened plaintext for.
//!
//! Two kinds of needle, both plain substrings of the JSON or text a record
//! was sealed as (serde_json writes compact JSON, so a key is `"key":`):
//!
//! * data still spelled in an earlier name (`everyday://` in a note body, a
//!   screen-time app id of the old binary): the upgrade rewrites these;
//! * the exact key or value a data-shape compatibility reader in the shipped
//!   code detects. A reader whose needle never hits in the owner's vault can
//!   be deleted from the 1.0 code; one that hits needs a transform in the
//!   tool, or its reader stays. `why` names the reader (`file:fn`) so that
//!   decision can be made from the census alone.
//!
//! A needle that can also occur in unrelated data (a plain English word) is
//! restricted to the tables where the shape lives, and says so in `why`.

/// One thing to look for.
#[derive(Debug, Clone, Copy)]
pub struct Marker {
    pub name: &'static str,
    pub needle: &'static str,
    /// Tables whose plaintext is searched; empty means every table (and the
    /// file stores).
    pub tables: &'static [&'static str],
    pub why: &'static str,
}

impl Marker {
    pub fn applies_to(&self, table: &str) -> bool {
        self.tables.is_empty() || self.tables.contains(&table)
    }
}

/// Every marker that applies to `table` and whose needle occurs in `plain`.
/// Bytes that are not UTF-8 are searched lossily: a needle is ASCII or valid
/// UTF-8 text, so replacement characters cannot create or hide a hit.
pub fn matching(table: &str, plain: &[u8]) -> Vec<&'static Marker> {
    let text = String::from_utf8_lossy(plain);
    MARKERS.iter().filter(|m| m.applies_to(table) && text.contains(m.needle)).collect()
}

const fn marker(
    name: &'static str,
    needle: &'static str,
    tables: &'static [&'static str],
    why: &'static str,
) -> Marker {
    Marker { name, needle, tables, why }
}

const ROLE_TABLES: &[&str] = &["calendars", "goals", "routines", "meeting_settings"];

pub const MARKERS: &[Marker] = &[
    // ---- (a) data still spelled in an earlier name ------------------------
    marker(
        "name: everyday://",
        "everyday://",
        &[],
        "media address in a stored body, legacy.rs scheme (Every Day)",
    ),
    marker(
        "name: karmayoga://",
        "karmayoga://",
        &[],
        "media address in a stored body, legacy.rs scheme (Karma Yoga)",
    ),
    marker(
        "name: everyday.localhost",
        "everyday.localhost",
        &[],
        "Windows/Android spelling of the media origin (legacy.rs scheme_origin)",
    ),
    marker(
        "name: karmayoga.localhost",
        "karmayoga.localhost",
        &[],
        "Windows/Android spelling of the media origin (legacy.rs scheme_origin)",
    ),
    marker(
        "name: .karmayoga/",
        ".karmayoga/",
        &[],
        "Karma Yoga files-folder internal dir (trash paths, doc sidecars): legacy.rs files_internal_dir/export_doc_sidecar",
    ),
    marker(
        "name: .everyday/",
        ".everyday/",
        &[],
        "Every Day export doc sidecar / home fallback: legacy.rs export_doc_sidecar",
    ),
    marker(
        "name: Karma Yoga",
        "Karma Yoga",
        &[],
        "product name in data: health manual source, default files folder, Matrix device name (legacy.rs manual_health_source/default_files_folder)",
    ),
    marker(
        "name: Every Day",
        "Every Day",
        &[],
        "product name in data: Matrix device name \"Every Day assistant\" (legacy.rs matrix_device_name)",
    ),
    marker(
        "name: karmayoga",
        "karmayoga",
        &[],
        "any other spelling of the Karma Yoga id: screen-time app ids, hosts, headers, scratch prefixes (legacy.rs, screentime/defaults.rs app_ids)",
    ),
    marker(
        "name: karmayogi",
        "karmayogi",
        &[],
        "Karma Yoga bundle id / GNOME extension uuid (app.karmayogi.KarmaYoga, screentime@karmayogi.app)",
    ),
    marker(
        "name: app.karmayogi",
        "app.karmayogi",
        &[],
        "Karma Yoga bundle id as a screen-time app id (legacy.rs screen_app_ids)",
    ),
    marker(
        "name: karmayoga-app",
        "karmayoga-app",
        &[],
        "Karma Yoga binary as a screen-time app id (legacy.rs screen_app_ids)",
    ),
    marker(
        "name: everyday-app",
        "everyday-app",
        &[],
        "Every Day binary as a screen-time app id (legacy.rs screen_app_ids)",
    ),
    marker(
        "name: org.everyday.app",
        "org.everyday.app",
        &[],
        "Every Day X11 class as a screen-time app id (legacy.rs screen_app_ids)",
    ),
    marker(
        "name: app.everyday.journal",
        "app.everyday.journal",
        &[],
        "Every Day bundle id as a screen-time app id (legacy.rs screen_app_ids)",
    ),
    marker(
        "name: everyday.journal",
        "everyday.journal",
        &[],
        "Every Day GNOME extension uuid screentime@everyday.journal (legacy.rs gnome_extension_uuid)",
    ),
    marker(
        "name: karmayoga.local",
        "karmayoga.local",
        &[],
        "certificate / pairing host name (legacy.rs local_host_name)",
    ),
    marker(
        "name: everyday.local",
        "everyday.local",
        &[],
        "certificate / pairing host name (legacy.rs local_host_name)",
    ),
    marker(
        "name: x-karmayoga-",
        "x-karmayoga-",
        &[],
        "old protocol/request/client header names (legacy.rs *_header)",
    ),
    marker(
        "name: x-everyday-",
        "x-everyday-",
        &[],
        "old protocol/request/client header names (legacy.rs *_header)",
    ),
    // ---- (b) data-shape compatibility readers -----------------------------
    marker(
        "agent_settings: providerConfig",
        "\"providerConfig\":",
        &["agent_settings"],
        "agent/records.rs AgentSettings.legacy_provider + legacy_models() -> vault/llm.rs model fold: models stored in the assistant settings",
    ),
    marker(
        "agent_settings: assistantModel",
        "\"assistantModel\":",
        &["agent_settings"],
        "agent/records.rs AgentSettings.legacy_assistant_model + legacy_models()",
    ),
    marker(
        "agent_settings: quickModel",
        "\"quickModel\":",
        &["agent_settings"],
        "agent/records.rs AgentSettings.legacy_quick_model + legacy_models()",
    ),
    marker(
        "agent_settings: model",
        "\"model\":",
        &["agent_settings"],
        "agent/records.rs AgentSettings.legacy_model (LegacyModelConfig, the oldest single-model shape); a hit may also be an unrelated nested key, so check the sample",
    ),
    marker(
        "agent_settings: quickJobs",
        "\"quickJobs\":",
        &["agent_settings"],
        "agent/records.rs AgentSettings.quick_asks #[serde(alias = \"quickJobs\")]",
    ),
    marker(
        "meeting_settings: transcriber",
        "\"transcriber\":",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.legacy_transcriber, vault/llm.rs carry_over_speech",
    ),
    marker(
        "meeting_settings: useAssistantKey",
        "\"useAssistantKey\":",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.legacy_use_assistant_key",
    ),
    marker(
        "meeting_settings: language",
        "\"language\":",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.legacy_language (recogniser language before the speech model)",
    ),
    marker(
        "meeting_settings: speechMoved=false",
        "\"speechMoved\":false",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.speech_moved: the speech carry-over has not run on this vault",
    ),
    marker(
        "meeting_settings: templatesMoved=false",
        "\"templatesMoved\":false",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.templates_moved / vault/templates.rs migrate_meeting_templates: the template move has not run",
    ),
    marker(
        "meeting_settings: templates not empty",
        "\"templates\":[{",
        &["meeting_settings"],
        "meeting/mod.rs MeetingSettings.legacy_templates still holds templates (migrate_meeting_templates)",
    ),
    marker(
        "journals: embedded trackers",
        "\"trackers\":[{",
        &["journals"],
        "vault/trackers.rs migrate_journal_trackers / model.rs Journal.trackers: tracker definitions still inside a journal",
    ),
    marker(
        "trackers: cadence",
        "\"cadence\":{",
        &["trackers"],
        "tracker.rs TrackerRecord.cadence / LegacyCadence {times, per} folded into targets",
    ),
    marker(
        "trackers: target",
        "\"target\":",
        &["trackers"],
        "tracker.rs TrackerRecord.target (daily amount before targets) folded into targets",
    ),
    marker(
        "roleId",
        "\"roleId\":",
        ROLE_TABLES,
        "calendar.rs Calendar.area_id, purpose.rs Goal.area_id, routine.rs Trigger::BeforeEvent.area_id: #[serde(alias = \"roleId\")]",
    ),
    marker(
        "roleIds",
        "\"roleIds\":",
        ROLE_TABLES,
        "meeting/mod.rs CalendarFilter.area_ids #[serde(alias = \"roleIds\")]; store/purpose.rs GoalQuery (never stored)",
    ),
    marker(
        "purpose tagged role",
        "\"type\":\"role\"",
        &[],
        "purpose.rs Purpose::Area #[serde(alias = \"role\")]: a purpose tagged before roles became areas (any record carrying a purpose); also matches unrelated {\"type\":\"role\"} text",
    ),
    marker(
        "supertonic3",
        "supertonic3",
        &[],
        "speech.rs LocalVoice::Phonon #[serde(alias = \"supertonic3\")], service local/files.rs RETIRED/forget_retired",
    ),
    marker(
        "accounts: client_id",
        "\"client_id\":",
        &["accounts"],
        "account.rs AuthMethod::OAuth #[serde(alias = \"client_id\")] (snake_case Custom OAuth record)",
    ),
    marker(
        "accounts: auth_url",
        "\"auth_url\":",
        &["accounts"],
        "account.rs AuthMethod::OAuth #[serde(alias = \"auth_url\")]",
    ),
    marker(
        "accounts: token_url",
        "\"token_url\":",
        &["accounts"],
        "account.rs AuthMethod::OAuth #[serde(alias = \"token_url\")]",
    ),
    marker(
        "attachments: kept as blobs",
        "\"attachments\":[{",
        &["entries", "notes", "messages"],
        "vault/files/legacy.rs legacy_attachments/bring_in_attachments: pictures kept as blobs in entries, notes and assistant messages",
    ),
    marker(
        "media node naming a blob",
        "\"blob\":\"",
        &["entries", "notes", "messages"],
        "vault/files/legacy.rs held_in/visit_media: a media node with attrs.blob rather than attrs.file",
    ),
    marker(
        "templates: first starter",
        "Three sentences: what the call was for and where it landed.",
        &["templates"],
        "meeting/template.rs OLD_STARTER_BODIES[0] / upgrade_starter",
    ),
    marker(
        "templates: bucket starter",
        "Two to four sentences: what this meeting was for",
        &["templates"],
        "meeting/template.rs OLD_STARTER_BODIES[1] / upgrade_starter",
    ),
    marker(
        "templates: topic starter v1",
        "and decisions and open questions said plainly in the topic they",
        &["templates"],
        "meeting/template.rs OLD_STARTER_BODIES[2] / upgrade_starter",
    ),
    marker(
        "mail_sorting: earlier starting list",
        "newsletters, digests, blog posts, announcements, marketing and promotions",
        &["mail_sorting"],
        "mail/sorting.rs first/second_starting_categories + upgrade_untouched_defaults: the list from before Promotions (Newsletters still taking marketing)",
    ),
    marker(
        "model_settings: plain http endpoint",
        "\"baseUrl\":\"http://",
        &["model_settings"],
        "llm.rs validate_changed_from (\"carried over from an older build\"): plain-http endpoints; many are legitimate loopback ones, check the sample",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn names(table: &str, plain: &str) -> Vec<&'static str> {
        matching(table, plain.as_bytes()).iter().map(|m| m.name).collect()
    }

    #[test]
    fn a_marker_applies_only_to_its_tables() {
        let json = r#"{"quickJobs":{}}"#;
        assert_eq!(names("agent_settings", json), vec!["agent_settings: quickJobs"]);
        assert!(names("meeting_settings", json).is_empty());
    }

    #[test]
    fn an_empty_table_list_means_every_table() {
        for t in ["notes", "screen_apps", "extracts"] {
            assert_eq!(names(t, "see everyday://media/1"), vec!["name: everyday://"]);
        }
    }

    #[test]
    fn json_keys_are_matched_with_their_colon() {
        // "templates" as a key of something else, and an emptied list, are not hits.
        assert!(names("meeting_settings", r#"{"templates":[],"templatesMoved":true}"#).is_empty());
        assert_eq!(
            names("meeting_settings", r#"{"templates":[{"id":"x"}],"templatesMoved":false}"#),
            vec!["meeting_settings: templatesMoved=false", "meeting_settings: templates not empty"]
        );
    }

    #[test]
    fn non_utf8_bytes_do_not_hide_a_hit() {
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend_from_slice(b"karmayoga://x");
        let hits: Vec<_> = matching("notes", &bytes).iter().map(|m| m.name).collect();
        assert!(hits.contains(&"name: karmayoga://"));
    }

    #[test]
    fn every_marker_is_well_formed() {
        let mut seen = std::collections::BTreeSet::new();
        for m in MARKERS {
            assert!(!m.needle.is_empty() && !m.why.is_empty(), "{}", m.name);
            assert!(seen.insert(m.name), "duplicate marker name {}", m.name);
        }
    }
}
