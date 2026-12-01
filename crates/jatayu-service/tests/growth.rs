//! Feedback through its commands against a real vault: the view on a fresh
//! vault (off), what they are working on and its limit, the person's answer
//! to a note the assistant offered, and a meeting note with no transcript.

#[allow(dead_code)]
mod support;

use std::sync::Arc;

use jatayu_core::AgentSettings;
use jatayu_core::agent::growth::{GrowthSource, NoteDraft};
use jatayu_service::{Ctx, Service};
use serde_json::{Value, json};

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Switch the assistant on and dreaming, which is what feedback needs.
fn on(svc: &Arc<Service>) {
    let vault = svc.get().unwrap();
    let settings = AgentSettings {
        enabled: true,
        dreaming: true,
        timezone: Some("UTC".into()),
        ..Default::default()
    };
    vault.save_agent_settings(&settings).unwrap();
}

/// Offer a note the way the nightly dream does, and answer its id.
fn offer(svc: &Arc<Service>) -> String {
    let vault = svc.get().unwrap();
    let settings = vault.agent_settings().unwrap();
    let today = jatayu_core::agent::proactive::owner_day(svc.now(), &settings.zone());
    let at = svc.now();
    let (_, note) = vault
        .update_assistant_book(|book| {
            book.growth.offer(
                NoteDraft {
                    source: GrowthSource::Life,
                    theme: "short replies".into(),
                    observation: "Your last five replies ran long.".into(),
                    suggestion: "Try three lines in the next one.".into(),
                    about: None,
                    focus: None,
                    check_days: None,
                    send_check: None,
                },
                &settings.growth,
                today,
                at,
            )
        })
        .unwrap();
    note.id
}

#[tokio::test]
async fn a_fresh_vault_has_feedback_off_and_nothing_to_show() {
    let (svc, _dir) = support::vault::service(None);
    let view = call(&svc, "growth", json!({})).await;
    assert_eq!(view["on"], json!(false), "{view}");
    assert!(view["current"].is_null(), "{view}");
    assert_eq!(view["focus"], json!([]));
}

#[tokio::test]
async fn what_they_are_working_on_round_trips_and_is_limited_to_five() {
    let (svc, _dir) = support::vault::service(None);
    on(&svc);
    let saved = call(
        &svc,
        "save_growth_focus",
        json!({ "focus": ["Shorter replies", "  ", "Listen more in meetings"] }),
    )
    .await;
    let texts: Vec<&str> =
        saved.as_array().unwrap().iter().map(|f| f["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Shorter replies", "Listen more in meetings"], "blank lines dropped");

    let view = call(&svc, "growth", json!({})).await;
    assert_eq!(view["on"], json!(true), "{view}");
    assert_eq!(view["focus"].as_array().unwrap().len(), 2);

    let err = svc
        .call(Ctx::local(), "save_growth_focus", json!({ "focus": ["a", "b", "c", "d", "e", "f"] }))
        .await
        .expect_err("six is over the limit");
    assert!(err.message.contains("at most 5"), "{err:?}");
    let still = call(&svc, "growth", json!({})).await;
    assert_eq!(still["focus"].as_array().unwrap().len(), 2, "a refusal changes nothing");
}

#[tokio::test]
async fn an_answer_to_an_offered_note_is_kept_and_sets_the_look_back() {
    let (svc, _dir) = support::vault::service(None);
    on(&svc);
    let id = offer(&svc);

    let view = call(&svc, "growth", json!({})).await;
    assert_eq!(view["current"]["id"], json!(id), "{view}");

    let view = call(&svc, "respond_growth_note", json!({ "id": id, "response": "try" })).await;
    assert!(view["current"].is_null(), "answered, so no longer waiting: {view}");
    let trying = view["trying"].as_array().unwrap();
    assert_eq!(trying.len(), 1, "{view}");
    assert_eq!(trying[0]["id"], json!(id));
    assert!(!trying[0]["checkOn"].is_null(), "a look back is set: {view}");
}

#[tokio::test]
async fn a_meeting_note_without_a_transcript_has_no_talk_stats() {
    let (svc, _dir) = support::vault::service(None);
    let note = call(&svc, "new_note", json!({})).await;
    let id = note["id"].clone();
    let stats = call(&svc, "talk_stats", json!({ "noteId": id })).await;
    assert!(stats.is_null(), "{stats}");
}

#[tokio::test]
async fn feedback_settings_have_a_save_of_their_own_that_a_whole_save_leaves_alone() {
    let (svc, _dir) = support::vault::service(None);
    on(&svc);
    let stored = call(
        &svc,
        "save_growth_settings",
        json!({ "settings": { "cadence": "off", "sources": { "journal": true } } }),
    )
    .await;
    assert_eq!(stored["growth"]["cadence"], "off");
    assert_eq!(stored["growth"]["sources"]["journal"], true);
    assert_eq!(stored["growth"]["sources"]["mail"], true, "an unnamed source keeps its default");

    // A pane opened before that change saves the rest whole, carrying its
    // older copy of feedback's settings: what was stored stands.
    let mut older = stored.clone();
    older["growth"] = json!({ "cadence": "daily" });
    older["instructions"] = json!("Be brief.");
    let saved = call(&svc, "save_agent_settings", json!({ "settings": older })).await;
    assert_eq!(saved["instructions"], "Be brief.");
    assert_eq!(saved["growth"]["cadence"], "off", "not put back by a whole save");
    assert_eq!(call(&svc, "growth", json!({})).await["on"], false);
}
