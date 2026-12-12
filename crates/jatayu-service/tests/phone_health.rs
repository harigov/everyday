//! The phone app's own health commands, end to end against a real vault:
//! `connect_phone_health`, by which a phone binds a source to itself, and
//! `record_phone_health`, by which it sends what HealthKit or Health
//! Connect gathered.
//!
//! What is here is what only the command layer decides: that only a paired
//! phone -- not a window, not the socket, not a paired desktop, not an MCP
//! client -- may bind, and only itself; that connecting twice finds what the
//! first made; that a phone's readings go only into its own source, and
//! only into a phone's own kind of source; that a locked vault says
//! `locked`; what the edge refuses; and which changes the writes announce.
//! How a phone's batch is read is the core's (`connect::phone`), and how a
//! source is found or made is the vault's, and both are tested there.

use jatayu_core::agent::tools::MCP_DEVICE_ID_PREFIX;
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::events::{Change, EventSink, Kind, Op};
use jatayu_service::{Service, error::CommandError};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[allow(dead_code)]
mod support;

#[derive(Default)]
struct Collector {
    changes: Mutex<Vec<Change>>,
}

impl EventSink for Collector {
    fn changed(&self, change: Change) {
        self.changes.lock().unwrap().push(change);
    }
}

impl Collector {
    fn take(&self) -> Vec<Change> {
        std::mem::take(&mut *self.changes.lock().unwrap())
    }
}

/// A caller of `caller`, holding `scopes`.
fn as_caller(caller: Caller, scopes: Vec<Scope>) -> Ctx {
    Ctx { caller, scopes, proved_at: None, request_id: None, window: None, user: None }
}

/// A paired phone, as pairing makes one: its own device id and every scope
/// a paired device is given.
fn phone(id: &str) -> Ctx {
    as_caller(Caller::Device(id.into()), vec![Scope::All])
}

async fn call(svc: &Arc<Service>, ctx: Ctx, name: &str, args: Value) -> Value {
    svc.call(ctx, name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

async fn fails(svc: &Arc<Service>, ctx: Ctx, name: &str, args: Value) -> CommandError {
    svc.call(ctx, name, args).await.expect_err("expected a refusal")
}

/// `ctx` connects `connector`, named "iPhone", and is answered the source.
async fn connect(svc: &Arc<Service>, ctx: Ctx, connector: &str) -> Value {
    call(svc, ctx, "connect_phone_health", json!({ "connector": connector, "name": "iPhone" }))
        .await
}

/// One step count from two hours ago, as an iPhone reads it from HealthKit.
fn steps_batch() -> Value {
    let start = Timestamp::now() - SignedDuration::from_hours(2);
    let end = start + SignedDuration::from_mins(5);
    json!({
        "platform": "ios",
        "records": [{
            "kind": "HKQuantityTypeIdentifierStepCount",
            "start": start,
            "end": end,
            "value": 412,
            "unit": "count",
            "source": "iPhone",
        }],
    })
}

fn push(source: &Value, batch: Value) -> Value {
    json!({ "sourceId": source["id"], "batch": batch })
}

#[tokio::test]
async fn a_phone_connects_and_what_it_sends_lands_and_is_announced() {
    let (svc, _dir) = support::vault::service(None);
    let events = Arc::new(Collector::default());
    svc.set_events(events.clone());

    let source = connect(&svc, phone("a-phone"), "appleHealth").await;
    assert_eq!(source["connector"], "appleHealth", "{source}");
    assert_eq!(source["name"], "iPhone");
    assert_eq!(source["tokenId"], "a-phone", "bound to the phone that asked, and no other");
    let changes = events.take();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!((changes[0].kind, changes[0].op), (Kind::HealthSource, Op::Updated));

    let sent = push(&source, steps_batch());
    let report = call(&svc, phone("a-phone"), "record_phone_health", sent.clone()).await;
    assert_eq!(report["samplesAdded"], json!(1), "{report}");
    let changes = events.take();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!((changes[0].kind, changes[0].op), (Kind::HealthSample, Op::Updated));
    assert_eq!(changes[0].id, None, "samples are never announced one by one");
    assert!(changes[0].ids.is_empty());

    let now = Timestamp::now();
    let points = call(
        &svc,
        Ctx::local(),
        "health_samples",
        json!({
            "metric": "steps",
            "from": now - SignedDuration::from_hours(24),
            "to": now + SignedDuration::from_hours(1),
        }),
    )
    .await;
    let points = points.as_array().unwrap();
    assert_eq!(points.len(), 1, "{points:?}");
    assert_eq!(points[0]["value"].as_f64(), Some(412.0));

    let sources = call(&svc, Ctx::local(), "list_health_sources", json!({})).await;
    let heard = sources.as_array().unwrap().iter().find(|s| s["id"] == source["id"]).unwrap();
    assert!(heard["status"]["lastReceivedAt"].is_string(), "the source never heard: {heard}");

    // Sent again -- a read the phone could not commit -- it is the same
    // reading, and nothing is added.
    let again = call(&svc, phone("a-phone"), "record_phone_health", sent).await;
    assert_eq!(again["samplesAdded"], json!(0), "{again}");
    assert_eq!(again["samplesDuplicate"], json!(1), "{again}");
}

#[tokio::test]
async fn connecting_twice_answers_the_same_source() {
    let (svc, _dir) = support::vault::service(None);
    let first = connect(&svc, phone("a-phone"), "healthConnect").await;
    let again = connect(&svc, phone("a-phone"), "healthConnect").await;
    assert_eq!(first["id"], again["id"], "{first} / {again}");
    let sources = call(&svc, Ctx::local(), "list_health_sources", json!({})).await;
    assert_eq!(sources.as_array().unwrap().len(), 1, "{sources}");

    // Another phone gets its own.
    let other = connect(&svc, phone("b-phone"), "healthConnect").await;
    assert_ne!(other["id"], first["id"]);
    assert_eq!(other["tokenId"], "b-phone");
}

/// Paused on the computer -- by the person, or by the phone itself when
/// Health was turned off there -- a phone's source refuses what the phone
/// sends, in a sentence the phone can show, and is resumed when Health is
/// turned on again on the phone, which connects.
#[tokio::test]
async fn a_paused_source_tells_the_phone_so_and_connecting_again_resumes_it() {
    let (svc, _dir) = support::vault::service(None);
    let source = connect(&svc, phone("a-phone"), "healthConnect").await;
    let mut paused = source.clone();
    paused["paused"] = json!(true);
    // As the phone pauses it when Health is turned off there: it holds the
    // Health scope, and sends the source back as it read it.
    let held =
        call(&svc, phone("a-phone"), "save_health_source", json!({ "source": paused })).await;
    assert_eq!(held["paused"], json!(true), "{held}");

    let sent = push(&source, android_steps_batch(three_hours_ago()));
    let e = fails(&svc, phone("a-phone"), "record_phone_health", sent.clone()).await;
    assert_eq!(e.code, "invalid", "{e:?}");
    assert_eq!(e.message, "This phone's Health source is paused on the computer");
    assert_eq!(e.message, jatayu_service::domains::health::PAUSED_PHONE_SOURCE);

    let events = Arc::new(Collector::default());
    svc.set_events(events.clone());
    let resumed = connect(&svc, phone("a-phone"), "healthConnect").await;
    assert_eq!(resumed["id"], source["id"], "the same source, not a new one");
    assert_eq!(resumed["paused"], json!(false), "{resumed}");
    assert_eq!(resumed["tokenId"], "a-phone");
    let changes = events.take();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!((changes[0].kind, changes[0].op), (Kind::HealthSource, Op::Updated));
    let sources = call(&svc, Ctx::local(), "list_health_sources", json!({})).await;
    assert_eq!(sources[0]["paused"], json!(false), "resumed where it is kept: {sources}");
    let report = call(&svc, phone("a-phone"), "record_phone_health", sent).await;
    assert_eq!(report["samplesAdded"], json!(1), "{report}");
}

/// An hour of steps from `start`, as an Android phone reads it from Health
/// Connect.
fn android_steps(start: Timestamp, value: f64) -> Value {
    json!({
        "kind": "Steps",
        "start": start,
        "end": start + SignedDuration::from_hours(1),
        "value": value,
        "unit": "count",
        "source": "com.google.android.apps.fitness",
        "offsetMin": 60,
    })
}

fn android_steps_batch(start: Timestamp) -> Value {
    json!({ "platform": "android", "records": [android_steps(start, 800.0)] })
}

/// When the steps in these tests start: once per test, so every record of
/// one test is of the same hour.
fn three_hours_ago() -> Timestamp {
    Timestamp::now() - SignedDuration::from_hours(3)
}

/// A record changed on the phone comes with the readings it replaces under
/// `retract`: those go, and the hour holds the new count alone. Sent again
/// later -- the record changed back -- the old count is taken as new.
#[tokio::test]
async fn readings_taken_back_by_the_phone_leave_only_the_new_ones() {
    let (svc, _dir) = support::vault::service(None);
    let source = connect(&svc, phone("a-phone"), "healthConnect").await;
    let steps = |svc: Arc<Service>| async move {
        let now = Timestamp::now();
        let points = call(
            &svc,
            Ctx::local(),
            "health_samples",
            json!({
                "metric": "steps",
                "from": now - SignedDuration::from_hours(24),
                "to": now + SignedDuration::from_hours(1),
            }),
        )
        .await;
        let values = points.as_array().unwrap().iter().map(|p| p["value"].as_f64().unwrap());
        values.collect::<Vec<f64>>()
    };
    let hour = three_hours_ago();
    let first = push(&source, android_steps_batch(hour));
    call(&svc, phone("a-phone"), "record_phone_health", first).await;
    let changed = json!({
        "platform": "android",
        "records": [android_steps(hour, 1500.0)],
        "retract": [android_steps(hour, 800.0)],
    });
    let report = call(&svc, phone("a-phone"), "record_phone_health", push(&source, changed)).await;
    assert_eq!(report["samplesAdded"], json!(1), "{report}");
    assert_eq!(steps(svc.clone()).await, [1500.0], "the hour once, not 2,300");

    let back = json!({
        "platform": "android",
        "records": [android_steps(hour, 800.0)],
        "retract": [android_steps(hour, 1500.0)],
    });
    let report = call(&svc, phone("a-phone"), "record_phone_health", push(&source, back)).await;
    assert_eq!(report["samplesAdded"], json!(1), "taken back is not deleted: {report}");
    assert_eq!(steps(svc.clone()).await, [800.0]);
}

#[tokio::test]
async fn another_devices_token_cannot_send_into_a_phones_source() {
    let (svc, _dir) = support::vault::service(None);
    let source = connect(&svc, phone("a-phone"), "appleHealth").await;
    let sent = push(&source, steps_batch());
    for stranger in
        [phone("b-phone"), as_caller(Caller::Device("b-phone".into()), vec![Scope::HealthIngest])]
    {
        let e = fails(&svc, stranger, "record_phone_health", sent.clone()).await;
        assert_eq!(e.code, "forbidden", "{e:?}");
    }
    // ...and a client allowed only to read health is not a phone at all.
    let reader = as_caller(Caller::Device("a-phone".into()), vec![Scope::Health]);
    let e = fails(&svc, reader, "record_phone_health", sent).await;
    assert_eq!(e.code, "forbidden", "{e:?}");
}

#[tokio::test]
async fn an_mcp_client_cannot_connect_a_phone() {
    let (svc, _dir) = support::vault::service(None);
    let mcp = phone(&format!("{MCP_DEVICE_ID_PREFIX}a-client"));
    let args = json!({ "connector": "appleHealth", "name": "iPhone" });
    let e = fails(&svc, mcp, "connect_phone_health", args).await;
    assert_eq!(e.code, "forbidden", "{e:?}");
    let sources = call(&svc, Ctx::local(), "list_health_sources", json!({})).await;
    assert_eq!(sources, json!([]), "nothing made");
}

#[tokio::test]
async fn a_window_or_the_socket_has_no_phone_to_connect() {
    let (svc, _dir) = support::vault::service(None);
    let args = json!({ "connector": "healthConnect", "name": "Pixel" });
    for ctx in [
        Ctx::local(),
        as_caller(Caller::Window("window:app-health".into()), vec![Scope::All]),
        as_caller(Caller::Socket, vec![Scope::All]),
    ] {
        let who = format!("{:?}", ctx.caller);
        let e = fails(&svc, ctx, "connect_phone_health", args.clone()).await;
        assert_eq!(e.code, "forbidden", "{who}: {e:?}");
    }
    // A token that may only push may not connect either: connecting is the
    // phone's own app, holding Health.
    let pusher = as_caller(Caller::Device("a-phone".into()), vec![Scope::HealthIngest]);
    let e = fails(&svc, pusher, "connect_phone_health", args).await;
    assert_eq!(e.code, "forbidden", "{e:?}");
}

#[tokio::test]
async fn a_locked_vault_tells_the_phone_it_is_locked() {
    let (svc, _dir) = support::vault::service(Some("correct horse"));
    let source = connect(&svc, phone("a-phone"), "appleHealth").await;
    svc.get().unwrap().lock();
    let args = json!({ "connector": "appleHealth", "name": "iPhone" });
    let e = fails(&svc, phone("a-phone"), "connect_phone_health", args).await;
    assert_eq!(e.code, "locked", "{e:?}");
    let sent = push(&source, steps_batch());
    let e = fails(&svc, phone("a-phone"), "record_phone_health", sent).await;
    assert_eq!(e.code, "locked", "{e:?}");
}

/// Health from a watch arrives overnight, through a phone left with the app
/// running: that is not somebody at the vault, and must not keep its key in
/// memory. Connecting is somebody at the phone, and does count.
#[tokio::test]
async fn health_from_the_phone_does_not_defer_the_key_timeout() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let source = connect(&svc, phone("a-phone"), "appleHealth").await;
    call(&svc, Ctx::local(), "set_forget_key", json!({ "seconds": 1 })).await;
    vault.touch();
    let sent = push(&source, steps_batch());
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(600));
        call(&svc, phone("a-phone"), "record_phone_health", sent.clone()).await;
    }
    assert!(vault.forget_key_if_idle(), "the phone's health is not a person");
}

/// A phone's app usage arrives from its sync, about use of the phone -- not
/// somebody at the vault, any more than its health is. This computer's own
/// collector, sending while somebody uses it, still is.
#[tokio::test]
async fn usage_from_the_phone_does_not_defer_the_key_timeout() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    call(&svc, Ctx::local(), "set_forget_key", json!({ "seconds": 1 })).await;
    let beat = |at: Timestamp| {
        json!({
            "device": "Pixel 8",
            "collector": "android",
            "beats": [{ "kind": "app", "app": "com.whatsapp", "name": "WhatsApp",
                        "start": at.to_string(), "end": at.to_string() }],
        })
    };
    vault.touch();
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(600));
        call(&svc, phone("a-phone"), "record_screen_time", beat(Timestamp::now())).await;
    }
    assert!(vault.forget_key_if_idle(), "the phone's app usage is not a person");

    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    call(&svc, Ctx::local(), "set_forget_key", json!({ "seconds": 1 })).await;
    vault.touch();
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(600));
        call(&svc, Ctx::local(), "record_screen_time", beat(Timestamp::now())).await;
    }
    assert!(!vault.forget_key_if_idle(), "this computer's collector is somebody here");
}

#[tokio::test]
async fn a_source_of_another_connector_takes_nothing_from_a_phone() {
    let (svc, _dir) = support::vault::service(None);
    let now = Timestamp::now();
    for connector in ["healthAutoExport", "appleExport"] {
        let id = jatayu_core::id::HealthSourceId::new();
        let record = json!({
            "id": id, "connector": connector, "name": "Somewhere else",
            "createdAt": now, "updatedAt": now,
        });
        let saved = json!({ "source": record });
        let held = call(&svc, Ctx::local(), "save_health_source", saved).await;
        // Bound to the phone, so it is the connector that refuses, not the
        // binding.
        let bind = json!({ "sourceId": id, "tokenId": "a-phone" });
        call(&svc, Ctx::local(), "set_health_source_token", bind).await;
        let sent = push(&held, steps_batch());
        let e = fails(&svc, phone("a-phone"), "record_phone_health", sent.clone()).await;
        assert_eq!(e.code, "invalid", "{connector}: {e:?}");
        // Nor from this computer's own window, which `bound` lets through.
        let e = fails(&svc, Ctx::local(), "record_phone_health", sent).await;
        assert_eq!(e.code, "invalid", "{connector}: {e:?}");
    }
}

#[tokio::test]
async fn what_no_phone_sends_is_refused_before_the_vault_reads_it() {
    let (svc, _dir) = support::vault::service(None);
    for (args, why) in [
        (json!({ "connector": "healthAutoExport", "name": "iPhone" }), "not a phone's connector"),
        (json!({ "connector": "appleExport", "name": "iPhone" }), "not a phone's connector"),
        (json!({ "connector": "nonsense", "name": "iPhone" }), "no such connector"),
        (json!({ "connector": "appleHealth", "name": "   " }), "a blank name"),
        (json!({ "connector": "appleHealth", "name": "n".repeat(101) }), "a name too long"),
    ] {
        let e = fails(&svc, phone("a-phone"), "connect_phone_health", args).await;
        assert_eq!(e.code, "invalid", "{why}: {e:?}");
    }
    let longest = json!({ "connector": "appleHealth", "name": format!("  {}  ", "n".repeat(100)) });
    let named = call(&svc, phone("a-phone"), "connect_phone_health", longest).await;
    assert_eq!(named["name"].as_str().map(str::len), Some(100), "trimmed, then long enough");

    let start = Timestamp::now() - SignedDuration::from_hours(1);
    let one = json!({
        "kind": "HKQuantityTypeIdentifierStepCount", "start": start, "end": start, "value": 1,
    });
    let too_many = json!({ "platform": "ios", "records": vec![one; 50_001] });
    let e = fails(&svc, phone("a-phone"), "record_phone_health", push(&named, too_many)).await;
    assert_eq!(e.code, "too_large", "{e:?}");
}

/// A phone paired with a desk's code -- the pairing screen does not ask what
/// is being paired -- is still the phone app, holding Health: it connects,
/// bound to its own id like any phone.
#[tokio::test]
async fn a_phone_paired_as_a_desk_connects_too() {
    let (svc, _dir) = support::vault::service(None);
    let desk = as_caller(Caller::Desktop("an-iphone".into()), vec![Scope::All]);
    let args = json!({ "connector": "appleHealth", "name": "iPhone" });
    let source = call(&svc, desk, "connect_phone_health", args).await;
    assert_eq!(source["connector"], "appleHealth", "{source}");
    assert!(source["id"].as_str().is_some_and(|id| !id.is_empty()), "{source}");
}

/// A device paired as a desk sends only to the source bound to it, as a
/// phone does: connecting its own does not open another phone's.
#[tokio::test]
async fn a_desk_sends_only_to_its_own_source() {
    let (svc, _dir) = support::vault::service(None);
    let other = connect(&svc, phone("a-phone"), "appleHealth").await;
    let desk = as_caller(Caller::Desktop("an-iphone".into()), vec![Scope::All]);
    let own = connect(&svc, desk.clone(), "appleHealth").await;
    assert_ne!(own["id"], other["id"], "a source of its own");
    assert_eq!(own["tokenId"], "an-iphone", "bound to the desk that asked");
    let e = fails(&svc, desk.clone(), "record_phone_health", push(&other, steps_batch())).await;
    assert_eq!(e.code, "forbidden", "{e:?}");
    let report = call(&svc, desk, "record_phone_health", push(&own, steps_batch())).await;
    assert_eq!(report["samplesAdded"], json!(1), "{report}");
}
