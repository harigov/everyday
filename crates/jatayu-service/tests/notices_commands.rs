//! Notices' commands, end to end against a real vault.
//!
//! What is here is what only the command layer decides: what a standing
//! request, the person's choices and being away must be before they are
//! kept; when a request "until the end of your day" ends; which notices a
//! reader with narrower scopes is shown, may answer or may mark; and what
//! following a connection that runs no helpers says. How the router routes
//! a notice, and what answering one sets off, are `tests/notices.rs`'s and
//! the router's own.
//!
//! Notices are put in the router's log the way today's paths put them there,
//! through `Service::notice_delivered`; nothing here routes or delivers
//! anything, and nothing leaves the machine.

use std::sync::Arc;

use jatayu_core::NoticeId;
use jatayu_core::notice::{Channel, MAX_STANDING, Notice, NoticeAnswer, NoticeState, Urgency};
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::{Service, error::CommandError};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

#[allow(dead_code)]
mod support;

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

async fn call_as(svc: &Arc<Service>, ctx: Ctx, name: &str, args: Value) -> Value {
    svc.call(ctx, name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

async fn fails(svc: &Arc<Service>, name: &str, args: Value) -> CommandError {
    svc.call(Ctx::local(), name, args).await.expect_err("expected a failure")
}

async fn fails_as(svc: &Arc<Service>, ctx: Ctx, name: &str, args: Value) -> CommandError {
    svc.call(ctx, name, args).await.expect_err("expected a failure")
}

/// A paired phone holding only `scopes`: what a narrow token looks like to
/// the command layer.
fn reader(scopes: &[Scope]) -> Ctx {
    Ctx {
        caller: Caller::Device("phone".into()),
        scopes: scopes.to_vec(),
        proved_at: None,
        request_id: None,
        window: None,
        user: None,
    }
}

/// The service with its clock stopped at `at`, so "now" in a command is a
/// time the test knows.
fn at(at: Timestamp) -> (Arc<Service>, tempfile::TempDir, Arc<support::clock::FakeClock>) {
    let (svc, dir) = support::vault::service(None);
    let clock = Arc::new(support::clock::FakeClock::at(at));
    svc.set_clock(clock.clone());
    (svc, dir, clock)
}

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn stamp(v: &Value) -> Timestamp {
    v.as_str().unwrap_or_else(|| panic!("not a time: {v}")).parse().unwrap()
}

fn ids(list: &Value) -> Vec<Value> {
    list.as_array().unwrap().iter().map(|n| n["id"].clone()).collect()
}

fn id(n: NoticeId) -> Value {
    serde_json::to_value(n).unwrap()
}

/// A notice as one of today's paths records it: delivered already, to the
/// desktop, under `domain`.
fn record(
    svc: &Service,
    source: &str,
    text: &str,
    domain: Option<&str>,
    made: Timestamp,
) -> NoticeId {
    let notice = Notice::new(source, "Somebody", text, Urgency::Normal, made).with_domain(domain);
    svc.notice_delivered(notice, &[Channel::Desktop])
}

// ---- standing requests -----------------------------------------------------

#[tokio::test]
async fn a_standing_request_is_kept_listed_and_ended() {
    let (svc, _dir) = support::vault::service(None);
    let made = call(
        &svc,
        "add_standing_request",
        json!({
            "source": " helpers ",
            "about": "brave chipmunk",
            "channel": "voice",
            "urgency": "high",
            "until": { "type": "voiceEnds" },
            "said": "keep me posted on brave chipmunk by voice",
        }),
    )
    .await;
    assert_eq!(made["source"], "helpers", "the source is kept trimmed");
    assert_eq!(made["about"], "brave chipmunk");
    assert_eq!(made["channel"], "voice");
    assert_eq!(made["urgency"], "high");
    assert_eq!(made["until"], json!({ "type": "voiceEnds" }));
    assert!(made.get("endedAt").is_none());
    let request = made["id"].clone();

    let settings = call(&svc, "notice_settings", json!({})).await;
    let standing = settings["standing"].as_array().unwrap();
    assert_eq!(standing.len(), 1);
    assert_eq!(standing[0], made, "what was answered is what was kept");

    let ended = call(&svc, "end_standing_request", json!({ "id": request })).await;
    let kept = &ended["standing"][0];
    assert_eq!(kept["id"], request, "an ended request is kept, marked ended");
    assert!(kept["endedAt"].is_string());
    assert_eq!(kept["endedWhy"], "you asked me to stop");

    // Ending it twice, or one that never was, says so.
    let again = fails(&svc, "end_standing_request", json!({ "id": request })).await;
    assert_eq!(again.code, "not_found", "{again}");
    let never = fails(&svc, "end_standing_request", json!({ "id": "no-such-request" })).await;
    assert_eq!(never.code, "not_found", "{never}");

    // Every source at once is a source too.
    let everything =
        call(&svc, "add_standing_request", json!({ "source": "*", "until": { "type": "stop" } }))
            .await;
    assert_eq!(everything["source"], "*");
}

#[tokio::test]
async fn a_standing_request_is_checked_before_it_is_kept() {
    let now = ts("2026-12-03T10:00:00Z");
    let (svc, _dir, _clock) = at(now);
    let stop = json!({ "type": "stop" });

    let unknown =
        fails(&svc, "add_standing_request", json!({ "source": "paseo", "until": stop })).await;
    assert_eq!(unknown.code, "invalid");
    assert!(unknown.message.contains("paseo"), "{unknown}");

    let about = "a".repeat(201);
    let long_about = fails(
        &svc,
        "add_standing_request",
        json!({ "source": "helpers", "about": about, "until": stop }),
    )
    .await;
    assert_eq!(long_about.code, "invalid", "{long_about}");

    let said = "é".repeat(501);
    let long_said = fails(
        &svc,
        "add_standing_request",
        json!({ "source": "helpers", "said": said, "until": stop }),
    )
    .await;
    assert_eq!(long_said.code, "invalid", "{long_said}");

    for past in [now, now - SignedDuration::from_mins(1)] {
        let gone = fails(
            &svc,
            "add_standing_request",
            json!({ "source": "helpers", "until": { "type": "at", "at": past } }),
        )
        .await;
        assert_eq!(gone.code, "invalid", "{gone}");
        assert!(gone.message.contains("passed"), "{gone}");
    }

    let settings = call(&svc, "notice_settings", json!({})).await;
    assert_eq!(settings["standing"], json!([]), "nothing refused was kept");

    // At the limits, and a time still to come, are fine. Characters are
    // counted, not bytes.
    let ok = call(
        &svc,
        "add_standing_request",
        json!({
            "source": "helpers",
            "about": "a".repeat(200),
            "said": "é".repeat(500),
            "until": { "type": "at", "at": now + SignedDuration::from_mins(1) },
        }),
    )
    .await;
    assert_eq!(ok["about"].as_str().unwrap().chars().count(), 200);
    assert_eq!(ok["said"].as_str().unwrap().chars().count(), 500);
}

#[tokio::test]
async fn standing_requests_are_capped() {
    let (svc, _dir) = support::vault::service(None);
    for n in 0..MAX_STANDING + 5 {
        call(
            &svc,
            "add_standing_request",
            json!({ "source": "jobs", "until": { "type": "stop" }, "said": format!("request {n}") }),
        )
        .await;
    }
    let settings = call(&svc, "notice_settings", json!({})).await;
    let standing = settings["standing"].as_array().unwrap();
    assert_eq!(standing.len(), MAX_STANDING);
    assert_eq!(standing[0]["said"], "request 5", "the oldest went first");
    assert_eq!(standing[MAX_STANDING - 1]["said"], format!("request {}", MAX_STANDING + 4));
}

#[tokio::test]
async fn a_request_until_the_end_of_the_day_knows_when_that_is() {
    let now = ts("2026-12-03T10:00:00Z");
    let (svc, _dir, _clock) = at(now);
    let vault = svc.get().unwrap();
    vault
        .update_agent_settings(|s| {
            s.timezone = Some("UTC".into());
            Ok(())
        })
        .unwrap();

    // Quiet hours off: the night starts at 22:00.
    let made = call(
        &svc,
        "add_standing_request",
        json!({ "source": "helpers", "channel": "voice", "until": { "type": "endOfDay" } }),
    )
    .await;
    assert_eq!(stamp(&made["endsAt"]), ts("2026-12-03T22:00:00Z"));
    let kept = call(&svc, "notice_settings", json!({})).await;
    assert_eq!(kept["standing"][0]["endsAt"], made["endsAt"], "kept with it");

    // Quiet hours on: their start.
    vault
        .update_agent_settings(|s| {
            s.quiet_hours.enabled = true;
            s.quiet_hours.start = "21:30".into();
            s.quiet_hours.end = "06:30".into();
            Ok(())
        })
        .unwrap();
    let made = call(
        &svc,
        "add_standing_request",
        json!({ "source": "helpers", "until": { "type": "endOfDay" } }),
    )
    .await;
    assert_eq!(stamp(&made["endsAt"]), ts("2026-12-03T21:30:00Z"));

    // Only a request until the end of the day is given one.
    let other = call(
        &svc,
        "add_standing_request",
        json!({ "source": "helpers", "until": { "type": "stop" } }),
    )
    .await;
    assert!(other.get("endsAt").is_none_or(Value::is_null), "{other}");
}

// ---- the person's choices ----------------------------------------------------

#[tokio::test]
async fn choices_per_source_are_checked_before_they_are_saved() {
    let (svc, _dir) = support::vault::service(None);
    let before = call(&svc, "notice_settings", json!({})).await;
    assert_eq!(before["limitPerHour"], 8, "the default limit");

    let unknown = fails(
        &svc,
        "save_notice_prefs",
        json!({ "prefs": [{ "source": "slack", "muted": true }], "limitPerHour": 8 }),
    )
    .await;
    assert_eq!(unknown.code, "invalid");
    assert!(unknown.message.contains("slack"), "{unknown}");

    let too_many =
        fails(&svc, "save_notice_prefs", json!({ "prefs": [], "limitPerHour": 121 })).await;
    assert_eq!(too_many.code, "invalid", "{too_many}");

    let twice = fails(
        &svc,
        "save_notice_prefs",
        json!({
            "prefs": [{ "source": "feed", "muted": true }, { "source": "feed", "channel": "chat" }],
            "limitPerHour": 8,
        }),
    )
    .await;
    assert_eq!(twice.code, "invalid");
    assert!(twice.message.contains("feed"), "{twice}");

    assert_eq!(call(&svc, "notice_settings", json!({})).await, before, "nothing refused was kept");

    let saved = call(
        &svc,
        "save_notice_prefs",
        json!({
            "prefs": [
                { "source": "feed", "muted": true },
                { "source": "helpers", "urgency": "high", "channel": "voice" },
            ],
            "limitPerHour": 120,
        }),
    )
    .await;
    assert_eq!(saved["limitPerHour"], 120);
    assert_eq!(saved["prefs"][0], json!({ "source": "feed", "muted": true }));
    assert_eq!(
        saved["prefs"][1],
        json!({ "source": "helpers", "urgency": "high", "channel": "voice" })
    );
    assert_eq!(call(&svc, "notice_settings", json!({})).await, saved);

    // Zero is no limit at all, and allowed.
    let none = call(&svc, "save_notice_prefs", json!({ "prefs": [], "limitPerHour": 0 })).await;
    assert_eq!(none["limitPerHour"], 0);
    assert_eq!(none["prefs"], json!([]));
}

#[tokio::test]
async fn the_sources_are_listed_in_order() {
    let (svc, _dir) = support::vault::service(None);
    let sources = call(&svc, "notice_sources", json!({})).await;
    let keys: Vec<&str> =
        sources.as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    let expected: Vec<&str> = jatayu_core::notice::SOURCES.iter().map(|s| s.key).collect();
    assert_eq!(keys, expected);
    assert_eq!(sources[0]["name"], jatayu_core::notice::SOURCES[0].name);
}

// ---- being away ----------------------------------------------------------------

#[tokio::test]
async fn being_away_is_set_moved_and_ended() {
    let now = ts("2026-12-03T10:00:00Z");
    let (svc, _dir, clock) = at(now);
    let back = now + SignedDuration::from_hours(3);

    let away = call(&svc, "set_away", json!({ "said": "  out on a hike  ", "until": back })).await;
    assert_eq!(away["away"]["said"], "out on a hike");
    assert_eq!(stamp(&away["away"]["since"]), now);
    assert_eq!(stamp(&away["away"]["until"]), back);

    // Saying it again moves the return, not when they left.
    let later = now + SignedDuration::from_hours(1);
    clock.set(later);
    let moved = now + SignedDuration::from_hours(5);
    let away = call(&svc, "set_away", json!({ "until": moved })).await;
    assert_eq!(stamp(&away["away"]["since"]), now, "still away since they left");
    assert_eq!(stamp(&away["away"]["until"]), moved);

    // A return already gone, or too much said, is refused and changes
    // nothing.
    for past in [later, later - SignedDuration::from_mins(5)] {
        let gone = fails(&svc, "set_away", json!({ "until": past })).await;
        assert_eq!(gone.code, "invalid", "{gone}");
    }
    let long = fails(&svc, "set_away", json!({ "said": "x".repeat(501) })).await;
    assert_eq!(long.code, "invalid", "{long}");
    let kept = call(&svc, "notice_settings", json!({})).await;
    assert_eq!(stamp(&kept["away"]["until"]), moved);

    let back_now = call(&svc, "end_away", json!({})).await;
    assert!(back_now.get("away").is_none_or(Value::is_null), "{back_now}");

    // Away again, with no return said: since now, open-ended.
    let again = call(&svc, "set_away", json!({})).await;
    assert_eq!(stamp(&again["away"]["since"]), later);
    assert!(again["away"].get("until").is_none_or(Value::is_null), "{again}");

    // A return that has passed is not being away, so leaving again starts
    // a new absence.
    let soon = later + SignedDuration::from_mins(30);
    call(&svc, "set_away", json!({ "until": soon })).await;
    let after = soon + SignedDuration::from_mins(1);
    clock.set(after);
    let fresh = call(&svc, "set_away", json!({})).await;
    assert_eq!(stamp(&fresh["away"]["since"]), after);
}

// ---- what a reader is shown -----------------------------------------------------

#[tokio::test]
async fn a_reader_is_shown_only_the_notices_its_scopes_cover_newest_first() {
    let (svc, _dir) = support::vault::service(None);
    let t0 = Timestamp::now() - SignedDuration::from_mins(10);
    let mail = record(&svc, "mail", "Priya asked about the lease", Some("mail"), t0);
    let job = record(
        &svc,
        "jobs",
        "The heat pump research is done",
        Some("agent"),
        t0 + SignedDuration::from_secs(1),
    );
    let bare = record(
        &svc,
        "other",
        "Says nothing of its domain",
        None,
        t0 + SignedDuration::from_secs(2),
    );

    let agent = call_as(&svc, reader(&[Scope::Agent]), "list_notices", json!({})).await;
    assert_eq!(ids(&agent), vec![id(job)], "no mail without Mail, nothing domainless without All");

    let with_mail =
        call_as(&svc, reader(&[Scope::Agent, Scope::Mail]), "list_notices", json!({})).await;
    assert_eq!(ids(&with_mail), vec![id(job), id(mail)]);

    let all = call(&svc, "list_notices", json!({})).await;
    assert_eq!(ids(&all), vec![id(bare), id(job), id(mail)], "newest first");
    assert_eq!(all[2]["text"], "Priya asked about the lease");

    // Mail alone does not reach the notices at all: they are the assistant's.
    let mail_only = fails_as(&svc, reader(&[Scope::Mail]), "list_notices", json!({})).await;
    assert_eq!(mail_only.code, "forbidden", "{mail_only}");
}

#[tokio::test]
async fn newest_first_is_by_when_a_notice_was_made() {
    let (svc, _dir) = support::vault::service(None);
    let t0 = Timestamp::now() - SignedDuration::from_mins(10);
    // Recorded out of order: a path that hands over a notice made a moment
    // before one already recorded.
    let later = record(&svc, "jobs", "second", Some("agent"), t0 + SignedDuration::from_secs(5));
    let earlier = record(&svc, "jobs", "first", Some("agent"), t0);
    let all = call(&svc, "list_notices", json!({})).await;
    assert_eq!(ids(&all), vec![id(later), id(earlier)]);
}

#[tokio::test]
async fn only_open_notices_and_a_limit_can_be_asked_for() {
    let (svc, _dir) = support::vault::service(None);
    let t0 = Timestamp::now() - SignedDuration::from_mins(10);
    let settled = svc.notice_delivered(
        Notice::new("helpers", "Paseo", "brave chipmunk is asking", Urgency::High, t0)
            .with_domain(Some("agent"))
            .with_key("helpers:paseo:a1:r1"),
        &[Channel::Desktop],
    );
    let open = record(&svc, "jobs", "still open", Some("agent"), t0 + SignedDuration::from_secs(1));
    let newest = record(&svc, "jobs", "newest", Some("agent"), t0 + SignedDuration::from_secs(2));
    assert!(svc.settle_notice("helpers:paseo:a1:r1", NoticeState::Resolved, "answered in Paseo"));

    let open_only = call(&svc, "list_notices", json!({ "open": true })).await;
    assert_eq!(ids(&open_only), vec![id(newest), id(open)]);
    let every = call(&svc, "list_notices", json!({})).await;
    assert_eq!(ids(&every), vec![id(newest), id(open), id(settled)]);
    assert_eq!(every[2]["state"], "resolved");

    let one = call(&svc, "list_notices", json!({ "limit": 1 })).await;
    assert_eq!(ids(&one), vec![id(newest)]);
    let at_least_one = call(&svc, "list_notices", json!({ "limit": 0 })).await;
    assert_eq!(ids(&at_least_one), vec![id(newest)], "a limit of none still answers one");
}

// ---- answering and marking -------------------------------------------------------

#[tokio::test]
async fn answering_a_notice_that_is_not_there_says_so() {
    let (svc, _dir) = support::vault::service(None);
    let missing =
        fails(&svc, "answer_notice", json!({ "id": NoticeId::new(), "answer": "Allow" })).await;
    assert_eq!(missing.code, "not_found", "{missing}");
}

#[tokio::test]
async fn a_notice_outside_a_readers_scopes_cannot_be_answered_or_marked() {
    let (svc, _dir) = support::vault::service(None);
    let made = Timestamp::now() - SignedDuration::from_mins(1);
    let notice = Notice::new("mail", "Mail", "Priya asked about the lease", Urgency::High, made)
        .with_domain(Some("mail"))
        .with_answers(vec![NoticeAnswer::new("Draft a reply", "draft")], Some(0));
    let mail = svc.notice_delivered(notice, &[Channel::Desktop]);
    let job = record(&svc, "jobs", "The research is done", Some("agent"), made);

    // Answered as if it were not there: a narrow reader learns nothing of it.
    let narrow = reader(&[Scope::Agent]);
    let refused =
        fails_as(&svc, narrow.clone(), "answer_notice", json!({ "id": mail, "answer": "draft" }))
            .await;
    assert_eq!(refused.code, "not_found", "{refused}");

    call_as(&svc, narrow, "mark_notices_seen", json!({ "ids": [mail, job, NoticeId::new()] }))
        .await;
    let held = svc.notice_by_id(mail).unwrap();
    assert!(held.is_open(), "still open");
    assert!(held.answer.is_none(), "not answered");
    assert!(!held.seen, "a notice it may not see is not marked by it");
    assert!(svc.notice_by_id(job).unwrap().seen, "the one it may see is");

    // With the scope it is marked.
    call_as(
        &svc,
        reader(&[Scope::Agent, Scope::Mail]),
        "mark_notices_seen",
        json!({ "ids": [mail] }),
    )
    .await;
    assert!(svc.notice_by_id(mail).unwrap().seen);

    // An empty list marks nothing and is no error.
    call(&svc, "mark_notices_seen", json!({ "ids": [] })).await;
}

#[tokio::test]
async fn an_answer_must_be_given_and_be_the_persons() {
    let (svc, _dir) = support::vault::service(None);
    let made = Timestamp::now() - SignedDuration::from_mins(1);
    let notice = Notice::new(
        "helpers",
        "Paseo · brave chipmunk",
        "Wants to run the migration",
        Urgency::High,
        made,
    )
    .with_domain(Some("agent"))
    .with_answers(
        vec![NoticeAnswer::new("Allow", "allow"), NoticeAnswer::new("Deny", "deny")],
        Some(1),
    );
    let asking = svc.notice_delivered(notice, &[Channel::Desktop]);

    let empty = fails(&svc, "answer_notice", json!({ "id": asking, "answer": "   " })).await;
    assert_eq!(empty.code, "invalid", "{empty}");
    let long =
        fails(&svc, "answer_notice", json!({ "id": asking, "answer": "x".repeat(4_001) })).await;
    assert_eq!(long.code, "invalid", "{long}");

    // The assistant, running a routine by itself, never answers one here:
    // its own tool asks the person first.
    let assistant = Ctx { caller: Caller::Assistant("run-1".into()), ..Ctx::local() };
    let refused =
        fails_as(&svc, assistant, "answer_notice", json!({ "id": asking, "answer": "allow" }))
            .await;
    assert_eq!(refused.code, "forbidden", "{refused}");

    // What the router refuses comes back as the person's mistake, in its
    // words: this one has nowhere for an answer to go.
    let nowhere = fails(&svc, "answer_notice", json!({ "id": asking, "answer": "Allow" })).await;
    assert_eq!(nowhere.code, "invalid", "{nowhere}");
    assert!(!nowhere.message.is_empty());

    let held = svc.notice_by_id(asking).unwrap();
    assert!(held.is_open() && held.answer.is_none(), "nothing refused answered it");
}

// ---- following helpers ------------------------------------------------------------

#[tokio::test]
async fn following_a_connection_that_runs_no_helpers_says_so() {
    let (svc, _dir) = support::vault::service(None);
    let added = call(
        &svc,
        "add_connection",
        json!({
            "name": "Work GitHub",
            "transport": { "type": "http", "url": "http://127.0.0.1:1/mcp", "headers": [] },
            "auth": { "type": "bearer" },
        }),
    )
    .await;
    let connection = added["connection"]["id"].clone();

    let none = fails(&svc, "follow_helpers", json!({ "connection": connection })).await;
    assert_eq!(none.code, "invalid", "{none}");
    assert!(none.message.contains("Work GitHub"), "{none}");
    assert!(none.message.contains("no helpers"), "{none}");

    let missing =
        fails(&svc, "follow_helpers", json!({ "connection": jatayu_core::ConnectionId::new() }))
            .await;
    assert_eq!(missing.code, "not_found", "{missing}");
}
