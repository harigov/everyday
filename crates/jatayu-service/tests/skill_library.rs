//! The ready-made skills, end to end, through [`Service::call`]: listed with
//! whether the person has each one, added as an ordinary skill, and put back
//! to the shipped text without losing the person's id or switch.

use jatayu_core::Skill;
use jatayu_service::{Ctx, Service};
use serde_json::{Value, json};
use std::sync::Arc;

#[allow(dead_code)]
mod support;

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

async fn library(svc: &Arc<Service>) -> Vec<Value> {
    serde_json::from_value(call(svc, "skill_library", json!({})).await).unwrap()
}

#[tokio::test]
async fn a_ready_made_skill_is_added_once_and_put_back_when_changed() {
    let (svc, _dir) = support::vault::service(None);

    let entries = library(&svc).await;
    assert!(!entries.is_empty());
    let first = &entries[0];
    assert_eq!(first["added"], Value::Null);
    assert_eq!(first["unchanged"], false);
    let slug = first["slug"].as_str().unwrap().to_string();

    let added: Skill =
        serde_json::from_value(call(&svc, "add_library_skill", json!({ "slug": slug })).await)
            .unwrap();
    assert!(added.enabled);
    assert_eq!(added.name, first["name"].as_str().unwrap());

    let entry = library(&svc).await.into_iter().find(|e| e["slug"] == slug.as_str()).unwrap();
    assert_eq!(entry["added"], json!(added.id));
    assert_eq!(entry["unchanged"], true);

    // The person edits it and switches it off.
    let vault = svc.get().unwrap();
    let mut mine = added.clone();
    mine.instructions.push_str("\n\nAlways start with a joke.");
    mine.enabled = false;
    vault.save_skill(&mine).unwrap();
    let entry = library(&svc).await.into_iter().find(|e| e["slug"] == slug.as_str()).unwrap();
    assert_eq!(entry["unchanged"], false, "an edit is noticed");

    // Adding it again puts the shipped text back, on the same record,
    // without switching it back on -- and makes no second copy.
    let again: Skill =
        serde_json::from_value(call(&svc, "add_library_skill", json!({ "slug": slug })).await)
            .unwrap();
    assert_eq!(again.id, added.id);
    assert!(!again.enabled);
    assert_eq!(again.instructions, added.instructions);
    let same_name = vault.skills().unwrap().into_iter().filter(|s| s.name == added.name).count();
    assert_eq!(same_name, 1);
    assert_eq!(again.from_library.as_deref(), Some(slug.as_str()));
}

#[tokio::test]
async fn a_hand_written_skill_of_the_same_name_is_never_written_over() {
    let (svc, _dir) = support::vault::service(None);
    let first = library(&svc).await.remove(0);
    let slug = first["slug"].as_str().unwrap().to_string();

    let vault = svc.get().unwrap();
    let mine = Skill {
        description: "My own description.".into(),
        instructions: "My own process.".into(),
        ..Skill::new(first["name"].as_str().unwrap().to_lowercase())
    };
    vault.save_skill(&mine).unwrap();

    let entry = library(&svc).await.remove(0);
    assert_eq!(entry["added"], Value::Null, "theirs is not taken for the shipped one");
    assert_eq!(entry["nameTaken"], true);

    let err =
        svc.call(Ctx::local(), "add_library_skill", json!({ "slug": slug })).await.unwrap_err();
    assert_eq!(err.code, "conflict");
    let kept = vault.skills().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].instructions, "My own process.");
}

#[tokio::test]
async fn a_renamed_copy_is_still_found_and_put_back() {
    let (svc, _dir) = support::vault::service(None);
    let slug = library(&svc).await.remove(0)["slug"].as_str().unwrap().to_string();
    let added: Skill =
        serde_json::from_value(call(&svc, "add_library_skill", json!({ "slug": slug })).await)
            .unwrap();
    let vault = svc.get().unwrap();
    vault.save_skill(&Skill { name: "Something else".into(), ..added.clone() }).unwrap();

    let entry = library(&svc).await.remove(0);
    assert_eq!(entry["added"], json!(added.id));
    assert_eq!(entry["nameTaken"], false);
    let back: Skill =
        serde_json::from_value(call(&svc, "add_library_skill", json!({ "slug": slug })).await)
            .unwrap();
    assert_eq!((back.id, back.name), (added.id, added.name));
}

#[tokio::test]
async fn an_unknown_slug_is_not_found() {
    let (svc, _dir) = support::vault::service(None);
    let err = svc
        .call(Ctx::local(), "add_library_skill", json!({ "slug": "no-such-skill" }))
        .await
        .unwrap_err();
    assert_eq!(err.code, "not_found");
}
