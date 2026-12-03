//! A health read, as the computer takes it.
//!
//! The native side reads a batch at a time, and the shell passes it on as
//! JSON it does not otherwise look into (`PhoneHealthBatch`, see
//! `jatayu_core::health::connect::phone`). Two things are decided here,
//! where a desktop's tests reach them: how one read is cut into calls the
//! computer will take, and when a phone that has nothing new tells the
//! computer it is still there anyway.

use jiff::Timestamp;
use serde_json::{Map, Value, json};

/// Entries -- readings taken back, records and workouts, together -- in one
/// `record_phone_health` call.
///
/// A read stops at about 5,000 records, but Health Connect's records come a
/// page at a time and a page is never cut, and one heart-rate record is a
/// series that can hold thousands of samples, each an entry of its own here.
/// So a single read can be more than the computer takes in a call
/// ([`MAX_PHONE_BATCH`](jatayu_service::domains::health::MAX_PHONE_BATCH),
/// 50,000), and one that was refused for its size would be read and refused
/// again on every sync after. Under half of that keeps a call's body a few
/// megabytes, inside the connection's timeout on a slow network.
pub(crate) const CHUNK: usize = 20_000;

// A chunk the computer refuses for its size would wedge the sync for good.
const _: () = assert!(CHUNK <= jatayu_service::domains::health::MAX_PHONE_BATCH);

/// A batch's lists of entries, in the order they are sent.
const LISTS: [&str; 3] = ["retract", "records", "workouts"];

/// How long a phone that has nothing new lets go by before it sends an
/// empty batch anyway. Every call the computer takes tells it the phone is
/// still sending, and without one for a day it says "No health data from
/// your phone" -- wrong for a phone whose wearer simply recorded nothing
/// new. Hours rather than every sync, because every call that is taken
/// makes Health on the computer reload what it shows.
pub(crate) const HEARD_EVERY_MS: i64 = 6 * 3_600_000;

/// `batch` cut into the calls that send it, in order: none when it holds
/// nothing, otherwise as few as hold at most `most` entries each.
///
/// Each call is the batch with only some of its entries: its platform, and
/// whatever else it says beside its lists, are in every one. Readings taken
/// back go first, before any record. A record changed on the phone is taken
/// back whole and sent again, so a reading the change left as it was is in
/// both lists; the computer takes a call's retractions before its records,
/// and a retraction in a later call than the reading sent again would take
/// away the reading just filed.
///
/// A sync that fails after some calls were taken sends them all again next
/// time, which costs nothing: the vault keeps one of each reading, and a
/// reading already taken back is not there to take back again.
pub(crate) fn chunks(batch: Value, most: usize) -> Vec<Value> {
    let Value::Object(mut rest) = batch else { return Vec::new() };
    let mut entries = Vec::new();
    for key in LISTS {
        if let Some(Value::Array(items)) = rest.remove(key) {
            entries.extend(items.into_iter().map(|item| (key, item)));
        }
    }
    let mut calls = Vec::new();
    let mut entries = entries.into_iter().peekable();
    while entries.peek().is_some() {
        let mut call: Map<String, Value> = rest.clone();
        for (key, item) in entries.by_ref().take(most.max(1)) {
            let list = call.entry(key).or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(list) = list {
                list.push(item);
            }
        }
        calls.push(Value::Object(call));
    }
    calls
}

/// The batch that says only "still here": nothing in it, from `platform`.
pub(crate) fn empty(platform: &str) -> Value {
    json!({ "platform": platform, "records": [], "workouts": [] })
}

/// Whether a sync that found nothing new should send [`empty`] anyway: the
/// computer last took something from this phone at `heard_at`, and that was
/// [`HEARD_EVERY_MS`] or more before `now` -- or never, or after `now`, a
/// clock put back, which would otherwise keep the phone quiet until it
/// caught up.
pub(crate) fn heartbeat_due(heard_at: Option<Timestamp>, now: Timestamp) -> bool {
    let Some(heard_at) = heard_at else { return true };
    let since = now.as_millisecond() - heard_at.as_millisecond();
    !(0..HEARD_EVERY_MS).contains(&since)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(from: usize, count: usize) -> Vec<Value> {
        (from..from + count).map(|i| json!({ "kind": "HeartRate", "value": i })).collect()
    }

    fn list(call: &Value, key: &str) -> Vec<Value> {
        call.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
    }

    #[test]
    fn nothing_read_is_no_call() {
        assert!(chunks(json!({ "platform": "android" }), CHUNK).is_empty());
        assert!(chunks(empty("ios"), CHUNK).is_empty());
        assert!(chunks(json!({ "platform": "android", "records": null }), CHUNK).is_empty());
        assert!(chunks(Value::Null, CHUNK).is_empty());
    }

    #[test]
    fn a_batch_that_fits_goes_as_it_is() {
        let batch = json!({
            "platform": "android",
            "records": records(0, 3),
            "workouts": [{ "activity": "running" }],
        });
        assert_eq!(chunks(batch.clone(), CHUNK), [batch]);
    }

    #[test]
    fn a_large_read_goes_in_calls_of_at_most_the_chunk_each_with_the_platform() {
        let batch = json!({
            "platform": "android",
            "retract": records(0, 2),
            "records": records(2, 2 * CHUNK + 5),
            "workouts": [{ "activity": "running" }],
        });
        let calls = chunks(batch, CHUNK);
        let sizes: Vec<usize> = calls
            .iter()
            .map(|call| LISTS.iter().map(|key| list(call, key).len()).sum::<usize>())
            .collect();
        assert_eq!(sizes, [CHUNK, CHUNK, 8]);
        assert!(calls.iter().all(|call| call["platform"] == "android"));

        // Laid end to end, the calls are the batch, in its order.
        let sent: Vec<Value> = calls.iter().flat_map(|call| list(call, "records")).collect();
        assert_eq!(sent, records(2, 2 * CHUNK + 5));
        assert_eq!(list(&calls[2], "workouts"), [json!({ "activity": "running" })]);
        assert!(list(&calls[0], "workouts").is_empty() && list(&calls[1], "workouts").is_empty());
    }

    #[test]
    fn readings_taken_back_go_before_any_record() {
        let batch = json!({
            "platform": "android",
            "records": records(0, 3),
            "retract": records(100, 4),
        });
        let calls = chunks(batch, 3);
        assert_eq!(calls.len(), 3);
        assert_eq!(list(&calls[0], "retract"), records(100, 3));
        assert!(calls[0].get("records").is_none(), "nothing filed before every retraction");
        assert_eq!(list(&calls[1], "retract"), records(103, 1));
        assert_eq!(list(&calls[1], "records"), records(0, 2));
        assert_eq!(list(&calls[2], "records"), records(2, 1));
    }

    #[test]
    fn what_else_a_batch_says_goes_with_every_call() {
        let batch = json!({ "platform": "ios", "later": 7, "records": records(0, 3) });
        for call in chunks(batch, 2) {
            assert_eq!((&call["platform"], &call["later"]), (&json!("ios"), &json!(7)));
        }
    }

    #[test]
    fn an_empty_batch_is_sent_every_six_hours_and_no_more_often() {
        let at = |text: &str| text.parse::<Timestamp>().unwrap();
        let heard = at("2026-12-02T06:00:00Z");
        assert!(heartbeat_due(None, heard), "never heard from: due");
        assert!(!heartbeat_due(Some(heard), at("2026-12-02T06:10:00Z")));
        assert!(!heartbeat_due(Some(heard), at("2026-12-02T11:59:59Z")));
        assert!(heartbeat_due(Some(heard), at("2026-12-02T12:00:00Z")));
        assert!(heartbeat_due(Some(heard), at("2026-12-02T05:00:00Z")), "a clock put back");
        assert_eq!(
            empty("android"),
            json!({ "platform": "android", "records": [], "workouts": [] })
        );
    }
}
