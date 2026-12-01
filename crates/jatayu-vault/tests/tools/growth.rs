//! The assistant's feedback tools, through the tools a model actually has:
//! offering one note, reading the record back, looking back on it, what the
//! person is working on, the week's theme and the month's review.

use serde_json::json;

use super::support::{call, call_err, ctx, vault};
use jatayu_core::agent::tools;

fn offer(vault: &jatayu_core::Vault, theme: &str) -> serde_json::Value {
    call(
        vault,
        "offer_feedback",
        json!({
            "source": "mail",
            "theme": theme,
            "observation": "Your last five replies to Sam ran three times longer than his.",
            "suggestion": "Try three lines in your next reply.",
            "about_email": "Sam@Example.com",
            "about_name": "Sam",
            "check_days": 5,
        }),
    )
}

#[test]
fn a_note_is_offered_once_a_day_read_back_and_settled() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let first = offer(&vault, "concise replies");
    assert_eq!(first["action"], "offered");
    assert_eq!(first["note"]["status"], "offered");
    assert_eq!(first["note"]["about"]["email"], "sam@example.com");
    let id = first["note"]["id"].as_str().unwrap().to_string();

    let said = call_err(
        &vault,
        "offer_feedback",
        json!({ "source": "mail", "theme": "other", "observation": "x", "suggestion": "y" }),
    );
    assert!(said.contains("one"), "the cadence's own words: {said}");

    let record = call(&vault, "feedback_record", json!({}));
    assert_eq!(record["mayOfferToday"]["ok"], false);
    assert_eq!(record["recent"][0]["id"], id.as_str());
    assert_eq!(record["current"]["id"], id.as_str());
    assert!(record["sourcesAllowed"].as_array().unwrap().iter().any(|s| s == "mail"));
    assert!(record["sourcesNotAllowed"].as_array().unwrap().iter().any(|s| s == "journal"));

    // Only a note they said they would try is looked back on.
    let early = call_err(
        &vault,
        "settle_feedback",
        json!({ "id": id, "verdict": "helped", "outcome": "Too soon." }),
    );
    assert!(early.contains("trying"), "{early}");
    let today = jatayu_core::agent::proactive::owner_day(
        jiff::Timestamp::now(),
        &vault.agent_settings().unwrap().zone(),
    );
    vault
        .respond_growth(
            &id,
            jatayu_core::agent::growth::GrowthResponse::Try,
            today,
            jiff::Timestamp::now(),
        )
        .unwrap();

    let settled = call(
        &vault,
        "settle_feedback",
        json!({ "id": id, "verdict": "helped", "outcome": "Replies to Sam are down to four lines." }),
    );
    assert_eq!(settled["note"]["status"], "helped");
    assert_eq!(settled["note"]["outcome"], "Replies to Sam are down to four lines.");

    let missing = call_err(
        &vault,
        "settle_feedback",
        json!({ "id": "nope", "verdict": "helped", "outcome": "x" }),
    );
    assert!(missing.contains("not found") || missing.contains("feedback"), "{missing}");
}

#[test]
fn an_offer_names_at_most_one_thing_it_is_about_and_a_look_back_within_range() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let base = json!({ "source": "mail", "theme": "t", "observation": "o", "suggestion": "s" });

    let mut both = base.clone();
    both["about_email"] = json!("a@b.com");
    both["about_story_key"] = json!("story:1");
    assert!(call_err(&vault, "offer_feedback", both).contains("once"));

    let mut ghost = base.clone();
    ghost["about_meeting"] = json!(jatayu_core::NoteId::new().to_string());
    assert!(call_err(&vault, "offer_feedback", ghost).contains("exists"));

    let mut far = base.clone();
    far["check_days"] = json!(90);
    assert!(call_err(&vault, "offer_feedback", far).contains("check_days"));

    let mut word = base;
    word["source"] = json!("telepathy");
    assert!(call_err(&vault, "offer_feedback", word).contains("source"));
}

#[test]
fn what_they_are_working_on_is_theirs_to_say() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let added =
        call(&vault, "set_growth_focus", json!({ "action": "add", "text": "Shorter replies" }));
    let focus = added["focus"].as_array().unwrap();
    assert_eq!(focus.len(), 1);
    let id = focus[0]["id"].as_str().unwrap().to_string();

    let alone = ctx(&vault).with_unattended(true);
    let err = tools::dispatch(&alone, "set_growth_focus", &json!({ "action": "add", "text": "x" }))
        .unwrap_err()
        .to_string();
    assert!(err.contains("ask them"), "{err}");
    assert_eq!(vault.assistant_book().unwrap().growth.focus.len(), 1);

    let removed = call(&vault, "set_growth_focus", json!({ "action": "remove", "id": id }));
    assert!(removed["focus"].as_array().unwrap().is_empty());
    assert!(
        call_err(&vault, "set_growth_focus", json!({ "action": "remove", "id": id }))
            .contains("no such focus")
    );
}

#[test]
fn the_week_has_a_theme_and_the_month_a_review() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let theme = call(
        &vault,
        "set_week_theme",
        json!({ "text": "Listen first", "why": "Three meetings this week had you talking most." }),
    );
    assert_eq!(theme["theme"]["text"], "Listen first");
    let record = call(&vault, "feedback_record", json!({}));
    assert_eq!(record["weekTheme"]["text"], "Listen first");

    let review = call(
        &vault,
        "write_month_review",
        json!({ "markdown": "A good month.", "month": "2026-10" }),
    );
    assert_eq!(review["review"]["month"], "2026-10-01");
    let defaulted = call(&vault, "write_month_review", json!({ "markdown": "Again." }));
    assert!(defaulted["review"]["month"].as_str().unwrap().ends_with("-01"));
    assert!(
        call_err(&vault, "write_month_review", json!({ "markdown": "x", "month": "soon" }))
            .contains("YYYY-MM")
    );
    assert_eq!(vault.assistant_book().unwrap().growth.review.unwrap().markdown, "Again.");
}
