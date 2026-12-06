//! The usage ledger and the metered door, on real files and a clock the test
//! moves.

use jatayu_core::error::Error;
use jatayu_core::id::UserId;
use jatayu_core::llm::{
    DecisionAccess, LLMConfig, ModelAccess, ModelSettings, ModelTier, SharedModels,
};
use jatayu_core::speech::{SpeechAccess, VoiceAccess};
use jatayu_core::usage::{Caps, Counts, Kind, Metric, UsageSink};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::usage::{MeteredModels, UsageLedger};
use jiff::Timestamp;
use std::sync::{Arc, Mutex};

struct Fixture {
    tmp: tempfile::TempDir,
    now: Arc<Mutex<Timestamp>>,
}

impl Fixture {
    fn new(at: &str) -> Self {
        Self { tmp: tempfile::tempdir().unwrap(), now: Arc::new(Mutex::new(at.parse().unwrap())) }
    }

    fn set(&self, at: &str) {
        *self.now.lock().unwrap() = at.parse().unwrap();
    }

    fn open(&self) -> Arc<UsageLedger> {
        let now = self.now.clone();
        UsageLedger::open_with(
            self.tmp.path().join("usage"),
            self.tmp.path().join("limits.json"),
            Arc::new(move || *now.lock().unwrap()),
        )
        .unwrap()
    }
}

fn chat(input: u64, output: u64) -> Counts {
    Counts { requests: 1, input_tokens: input, output_tokens: output, ..Counts::default() }
}

fn large(units: u64) -> Caps {
    Caps { large_units: Some(units), ..Caps::default() }
}

#[test]
fn nothing_there_means_nothing_used_and_no_caps() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    let who = UserId::new();
    ledger.record(&who, Kind::Large, &chat(1_000_000, 1_000_000));
    assert!(ledger.admit(&who, Kind::Large, true).is_ok());
    assert_eq!(ledger.caps_for(&who), Caps::default());
}

#[test]
fn a_cap_refuses_once_it_is_reached_and_only_for_that_person_and_kind() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    ledger.set_default(large(100)).unwrap();
    let (alma, ben) = (UserId::new(), UserId::new());

    ledger.record(&alma, Kind::Large, &chat(60, 30));
    assert!(ledger.admit(&alma, Kind::Large, false).is_ok(), "90 of 100");
    ledger.record(&alma, Kind::Large, &chat(5, 5));
    let refused = ledger.admit(&alma, Kind::Large, false).unwrap_err();
    assert_eq!(refused.kind, Kind::Large);
    assert_eq!((refused.used, refused.cap), (100, 100));
    assert_eq!(refused.resets_at, "2026-12-01T00:00:00Z");

    assert!(ledger.admit(&alma, Kind::Medium, false).is_ok(), "no cap on medium");
    assert!(ledger.admit(&ben, Kind::Large, false).is_ok(), "ben has used nothing");
}

#[test]
fn a_persons_own_caps_replace_the_default_as_a_whole() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    ledger.set_default(large(10)).unwrap();
    let who = UserId::new();
    ledger.record(&who, Kind::Large, &chat(50, 0));
    assert!(ledger.admit(&who, Kind::Large, false).is_err());

    ledger.set_person(&who, Some(Caps { voice_chars: Some(5), ..Caps::default() })).unwrap();
    assert!(ledger.is_overridden(&who));
    assert!(ledger.admit(&who, Kind::Large, false).is_ok(), "the default no longer applies");
    ledger.record(&who, Kind::Voice, &Counts { chars: 9, ..Counts::default() });
    assert!(ledger.admit(&who, Kind::Voice, false).is_err());

    ledger.set_person(&who, None).unwrap();
    assert!(!ledger.is_overridden(&who));
    assert!(ledger.admit(&who, Kind::Large, false).is_err(), "the default again");
}

#[test]
fn heavy_reasoning_has_its_own_cap_over_every_chat_tier() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    ledger.set_default(Caps { heavy_units: Some(50), ..Caps::default() }).unwrap();
    let who = UserId::new();
    let mut dream = chat(40, 20);
    dream.heavy_units = 60;
    ledger.record(&who, Kind::Large, &dream);
    let refused = ledger.admit(&who, Kind::Medium, true).unwrap_err();
    assert_eq!(refused.metric, Metric::Heavy);
    assert!(ledger.admit(&who, Kind::Medium, false).is_ok(), "ordinary asks are not heavy");
    assert!(ledger.admit(&who, Kind::Voice, true).is_ok(), "only chat can be heavy");
}

#[test]
fn the_other_kinds_are_counted_in_their_own_units() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    ledger
        .set_default(Caps {
            decision_requests: Some(2),
            speech_seconds: Some(10),
            images: Some(1),
            ..Caps::default()
        })
        .unwrap();
    let who = UserId::new();
    ledger.record(&who, Kind::Decision, &Counts { requests: 2, ..Counts::default() });
    ledger.record(&who, Kind::Speech, &Counts { audio_ms: 9_999, ..Counts::default() });
    ledger.record(&who, Kind::Image, &Counts { images: 1, ..Counts::default() });
    assert!(ledger.admit(&who, Kind::Decision, false).is_err());
    assert!(ledger.admit(&who, Kind::Speech, false).is_ok(), "9 whole seconds of 10");
    assert!(ledger.admit(&who, Kind::Image, false).is_err());
    ledger.record(&who, Kind::Speech, &Counts { audio_ms: 1, ..Counts::default() });
    assert!(ledger.admit(&who, Kind::Speech, false).is_err());
}

#[test]
fn a_new_month_starts_from_nothing_and_keeps_the_old_file() {
    let fx = Fixture::new("2026-11-30T23:00:00Z");
    let ledger = fx.open();
    ledger.set_default(large(10)).unwrap();
    let who = UserId::new();
    ledger.record(&who, Kind::Large, &chat(20, 0));
    assert!(ledger.admit(&who, Kind::Large, false).is_err());

    fx.set("2026-12-01T00:00:01Z");
    assert!(ledger.admit(&who, Kind::Large, false).is_ok(), "the cap started again");
    assert_eq!(ledger.summary(&who).month, "2026-12");
    assert!(fx.tmp.path().join("usage/2026-11.json").exists(), "last month was written");

    // And it can still be looked at.
    let last = ledger.person(&who, Some("2026-11")).unwrap();
    assert_eq!(last.total.input_tokens, 20);
    assert_eq!(last.days.len(), 1);
    assert_eq!(last.days[0].day, "2026-11-30");
    assert_eq!(ledger.person(&who, None).unwrap().total, Counts::default());
}

#[test]
fn counts_and_caps_survive_a_restart() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let who = UserId::new();
    {
        let ledger = fx.open();
        ledger.set_default(large(100)).unwrap();
        ledger.set_person(&who, Some(large(7))).unwrap();
        ledger.record(&who, Kind::Large, &chat(5, 5));
        ledger.flush().unwrap();
    }
    let ledger = fx.open();
    assert_eq!(ledger.caps_for(&who), large(7));
    assert_eq!(ledger.limits().default, large(100));
    assert_eq!(ledger.person(&who, None).unwrap().total.input_tokens, 5);
    assert!(ledger.admit(&who, Kind::Large, false).is_err(), "10 of 7");
}

#[test]
fn counts_are_written_when_the_ledger_goes_away() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let who = UserId::new();
    fx.open().record(&who, Kind::Large, &chat(3, 4));
    assert_eq!(fx.open().person(&who, None).unwrap().total.output_tokens, 4);
}

#[test]
fn the_file_holds_counts_and_ids_and_nothing_else() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let who = UserId::new();
    let ledger = fx.open();
    ledger.record(&who, Kind::Large, &chat(3, 4));
    ledger.flush().unwrap();
    let text = std::fs::read_to_string(fx.tmp.path().join("usage/2026-11.json")).unwrap();
    assert!(text.contains(&who.to_string()));
    assert!(text.contains("2026-11-29"));
    assert!(text.contains("\"large\""));
    assert!(text.contains("inputTokens"));
}

#[test]
fn a_damaged_file_does_not_keep_the_server_from_starting() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    std::fs::create_dir_all(fx.tmp.path().join("usage")).unwrap();
    std::fs::write(fx.tmp.path().join("usage/2026-11.json"), b"{ not json").unwrap();
    let ledger = fx.open();
    let who = UserId::new();
    assert!(ledger.admit(&who, Kind::Large, false).is_ok());
    assert!(fx.tmp.path().join("usage/2026-11.json.bad").exists(), "kept for the administrator");
    // A damaged caps file, though, is a mistake to be told about.
    std::fs::write(fx.tmp.path().join("limits.json"), b"[").unwrap();
    let now = fx.now.clone();
    assert!(
        UsageLedger::open_with(
            fx.tmp.path().join("usage"),
            fx.tmp.path().join("limits.json"),
            Arc::new(move || *now.lock().unwrap())
        )
        .is_err()
    );
}

#[test]
fn files_older_than_thirteen_months_are_removed_at_open() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let dir = fx.tmp.path().join("usage");
    std::fs::create_dir_all(&dir).unwrap();
    for month in ["2025-09", "2025-10", "2025-11", "2026-10"] {
        std::fs::write(dir.join(format!("{month}.json")), br#"{"version":1,"people":{}}"#).unwrap();
    }
    let _ledger = fx.open();
    assert!(!dir.join("2025-09.json").exists());
    assert!(!dir.join("2025-10.json").exists());
    assert!(dir.join("2025-11.json").exists(), "twelve months back is kept");
    assert!(dir.join("2026-10.json").exists());
}

#[test]
fn many_threads_recording_lose_nothing() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    let who = UserId::new();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let ledger = ledger.clone();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    ledger.record(&who, Kind::Large, &chat(1, 1));
                    let _ = ledger.admit(&who, Kind::Large, true);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let total = ledger.person(&who, None).unwrap().total;
    assert_eq!((total.requests, total.input_tokens, total.output_tokens), (800, 800, 800));
}

#[test]
fn the_report_lists_people_with_use_or_their_own_caps_and_the_summary_shows_every_kind() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    let (user, capped, idle) = (UserId::new(), UserId::new(), UserId::new());
    ledger.record(&user, Kind::Large, &chat(1, 1));
    ledger.set_person(&capped, Some(large(5))).unwrap();
    let report = ledger.report(None).unwrap();
    let ids: Vec<_> = report.iter().map(|p| p.who).collect();
    assert!(ids.contains(&user) && ids.contains(&capped) && !ids.contains(&idle));
    assert!(report.iter().find(|p| p.who == capped).unwrap().overridden);
    assert!(report.iter().all(|p| p.days.is_empty()));

    let summary = ledger.summary(&user);
    assert!(summary.shared);
    assert_eq!(summary.month, "2026-11");
    assert_eq!(summary.resets_at, "2026-12-01T00:00:00Z");
    for kind in Kind::ALL {
        assert!(summary.kinds.iter().any(|k| k.kind == kind), "{kind:?}");
    }
    assert!(ledger.report(Some("nonsense")).is_err());
}

#[test]
fn forgetting_a_person_removes_their_use_in_every_month_and_their_caps() {
    let fx = Fixture::new("2026-10-15T10:00:00Z");
    let (gone, kept) = (UserId::new(), UserId::new());
    let ledger = fx.open();
    ledger.record(&gone, Kind::Large, &chat(1, 1));
    ledger.record(&kept, Kind::Large, &chat(2, 2));
    fx.set("2026-11-15T10:00:00Z");
    ledger.record(&gone, Kind::Large, &chat(1, 1));
    ledger.set_person(&gone, Some(large(1))).unwrap();

    ledger.forget(&gone).unwrap();
    assert!(!ledger.is_overridden(&gone));
    assert_eq!(ledger.person(&gone, None).unwrap().total, Counts::default());
    assert_eq!(ledger.person(&gone, Some("2026-10")).unwrap().total, Counts::default());
    assert_eq!(ledger.person(&kept, Some("2026-10")).unwrap().total.input_tokens, 2);
}

#[test]
fn the_layout_names_where_it_all_goes() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ServerLayout::new(tmp.path(), Some(tmp.path().join("run")));
    layout.ensure().unwrap();
    let ledger = UsageLedger::open(&layout).unwrap();
    ledger.set_default(large(1)).unwrap();
    assert!(layout.limits_file().exists());
    assert!(layout.usage_dir().is_dir());
}

// -- the door ----------------------------------------------------------------

/// A server vault that answers for a remote Medium or Large model and for
/// nothing else.
struct Server;

impl SharedModels for Server {
    fn model_access(&self, tier: ModelTier) -> jatayu_core::error::Result<ModelAccess> {
        Ok(ModelAccess {
            tier,
            config: LLMConfig::medium(),
            key: Some("k".into()),
            acknowledgement: "ack".into(),
            meter: None,
        })
    }
    fn decision_access(&self) -> jatayu_core::error::Result<DecisionAccess> {
        Err(Error::Invalid("none".into()))
    }
    fn speech_access(&self) -> jatayu_core::error::Result<SpeechAccess> {
        Err(Error::Invalid("none".into()))
    }
    fn voice_access(&self) -> jatayu_core::error::Result<VoiceAccess> {
        Err(Error::Invalid("none".into()))
    }
    fn image_access(&self) -> jatayu_core::error::Result<jatayu_core::imagegen::ImageAccess> {
        Err(Error::Invalid("none".into()))
    }
    fn model_settings(&self) -> jatayu_core::error::Result<ModelSettings> {
        Ok(ModelSettings::default())
    }
}

#[test]
fn the_door_meters_what_it_hands_out_and_refuses_when_the_cap_is_used_up() {
    let fx = Fixture::new("2026-11-29T10:00:00Z");
    let ledger = fx.open();
    ledger.set_default(large(10)).unwrap();
    let who = UserId::new();
    let door = MeteredModels::new(Arc::new(Server), ledger.clone(), who);

    let access = door.model_access(ModelTier::Large).unwrap();
    let meter = access.meter.as_ref().expect("a shared model is metered");
    assert_eq!(meter.kind, Kind::Large);
    assert_eq!(access.acknowledgement, "ack", "everything else is as the server gave it");
    assert!(door.model_access(ModelTier::Medium).unwrap().meter.is_some());

    meter.record(&chat(20, 0));
    match door.model_access(ModelTier::Large) {
        Err(Error::QuotaReached(text)) => assert!(text.contains("quota_reached")),
        other => panic!("expected the cap to refuse, got {:?}", other.map(|a| a.tier)),
    }
    assert!(door.model_access(ModelTier::Medium).is_ok(), "medium has no cap");

    let seen = door.usage().unwrap().expect("a metered door can say what was used");
    assert!(seen.shared);
    assert_eq!(door.model_settings().unwrap(), ModelSettings::default());
}
