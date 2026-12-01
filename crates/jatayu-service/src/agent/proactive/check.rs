//! The quick look: on a small model, whether this moment calls for
//! anything -- nothing, a contact written here, or a daytime run of the
//! nightly dream to think it through.

use std::sync::Arc;
use std::time::Duration;

use jatayu_core::agent::proactive::prompts::CHECK_SYSTEM;
use jatayu_core::agent::proactive::{
    Act, CheckVerdict, Contact, ContactRequest, CurrentPriorities, Floor, Situation, Woke,
    check_schema,
};
use jatayu_core::llm::{ModelAccess, ModelTier};
use jatayu_core::{MessageRole, Vault};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::service::{Service, blocking};

/// What a look may take, as a watch's judge: it runs beside the tick with
/// nobody waiting.
const CHECK_TIMEOUT: Duration = Duration::from_secs(90);
/// The most of the picture a look reads.
const PICTURE_CHARS: usize = 3_000;
/// The last this many messages of today's thread.
const THREAD_MESSAGES: usize = 12;
/// One message of the thread, cut to this many characters.
const MESSAGE_CHARS: usize = 400;
/// How much of their soul -- how they want the assistant to be -- a look reads.
const SOUL_CHARS: usize = 2_000;
/// The window of the closing conversation is "closing" from this long before
/// the owner's usual last sign of the day.
const CLOSING_MINUTES: i64 = 20;

/// Ask the small model (the medium one when there is none) about this
/// moment, with [`jatayu_core::agent::proactive::prompts::CHECK_SYSTEM`], the picture's
/// plan for today, the situation, today's contacts and the thread so far,
/// and what woke the assistant. `Err` when no model answered.
pub async fn check(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    woke: &Woke,
    situation: &Situation,
) -> Result<CheckVerdict, String> {
    let now = situation.at.unwrap_or_else(|| service.now());
    let (user, models) = {
        let vault = vault.clone();
        let woke = woke.clone();
        let situation = situation.clone();
        blocking(move || Ok((gather(&vault, &woke, &situation, now), models_of(&vault))))
            .await
            .map_err(|e| e.message)?
    };
    if models.is_empty() {
        return Err("no model to look with: set up the Small or Medium model".into());
    }
    let mut last = String::new();
    for access in models {
        let client = match crate::llm::client_for(&access) {
            Ok(client) => client,
            Err(e) => {
                last = format!("could not reach the model: {e}");
                continue;
            }
        };
        match crate::quick::run_prompt_within(
            client,
            &access.config.model,
            CHECK_SYSTEM,
            &user,
            check_schema(),
            CHECK_TIMEOUT,
        )
        .await
        {
            Ok(answer) => return Ok(parse_verdict(&answer)),
            Err(e) => {
                tracing::debug!(why = %e.message, "a model could not take the assistant's quick look");
                last = e.message;
            }
        }
    }
    Err(last)
}

/// Small first, then Medium: the models a look may use, as set up.
fn models_of(vault: &Vault) -> Vec<ModelAccess> {
    [ModelTier::Small, ModelTier::Medium]
        .into_iter()
        .filter_map(|tier| vault.model_access(tier).ok())
        .collect()
}

/// Read what the look is told, from the vault as it is now.
fn gather(vault: &Vault, woke: &Woke, situation: &Situation, now: Timestamp) -> String {
    let settings = vault.agent_settings().unwrap_or_default();
    let tz = settings.zone();
    let today = jatayu_core::agent::proactive::owner_day(now, &tz);
    let book = vault.assistant_book().unwrap_or_default();
    let priorities = book.priorities.current(today, jiff::civil::Weekday::Monday);
    let picture = vault
        .picture_note()
        .ok()
        .flatten()
        .map(|note| picture_excerpt(&note.body.to_markdown(), PICTURE_CHARS));
    let contacts: Vec<Contact> = book.contacts_on(today, &tz).into_iter().cloned().collect();
    let thread = book
        .thread
        .as_ref()
        .filter(|t| t.date == today)
        .and_then(|t| vault.messages(t.conversation).ok())
        .map(|messages| {
            let lines: Vec<(bool, String)> = messages
                .iter()
                .filter(|m| matches!(m.role, MessageRole::User | MessageRole::Assistant))
                .filter(|m| !m.content.trim().is_empty())
                .map(|m| (m.role == MessageRole::User, m.content.clone()))
                .collect();
            let from = lines.len().saturating_sub(THREAD_MESSAGES);
            lines[from..].to_vec()
        })
        .unwrap_or_default();
    let owed = owed_note(woke, situation, now, &tz);
    let feedback = feedback_note(vault, today);
    prompt(&Brief {
        feedback: feedback.as_deref(),
        settings: &settings,
        priorities: &priorities,
        picture: picture.as_deref(),
        situation,
        contacts: &contacts,
        thread: &thread,
        woke,
        owed: owed.as_deref(),
        tz: &tz,
    })
}

/// Everything the look reads, gathered.
struct Brief<'a> {
    /// Today's waiting feedback, when feedback is on and there is one.
    feedback: Option<&'a str>,
    settings: &'a jatayu_core::AgentSettings,
    priorities: &'a CurrentPriorities,
    picture: Option<&'a str>,
    situation: &'a Situation,
    contacts: &'a [Contact],
    /// `(said by the owner, text)`, oldest first.
    thread: &'a [(bool, String)],
    woke: &'a Woke,
    owed: Option<&'a str>,
    tz: &'a TimeZone,
}

/// The look's user message: the owner's settings and words, the picture, the
/// situation, what came of today's contacts, the thread, and what woke it.
fn prompt(b: &Brief<'_>) -> String {
    let mut out = String::new();
    let s = b.settings;
    out.push_str("## Settings\n");
    out.push_str(&format!(
        "- Push: {:?}\n- Reaching out: {}\n- Calls allowed now: {}\n",
        s.push,
        if s.reach_out { "on" } else { "off (what you write is kept, not sent)" },
        if b.situation.calls_allowed_now { "yes" } else { "no" },
    ));
    // Their soul: how they want the assistant to be, in their words.
    let soul = s.instructions.trim();
    if !soul.is_empty() {
        out.push_str(&format!(
            "\n## How they want you to be (their words)\n{}\n",
            cut(soul, SOUL_CHARS)
        ));
    }
    out.push_str("\n## Priorities\n");
    let mut any = false;
    for (label, p) in
        [("Month", &b.priorities.month), ("Week", &b.priorities.week), ("Day", &b.priorities.day)]
    {
        if let Some(p) = p {
            any = true;
            let left_over = if p.fresh { "" } else { " (left over; worth asking about again)" };
            out.push_str(&format!("- {label}: {}{left_over}\n", p.text));
        }
    }
    if !any {
        out.push_str("- none said yet\n");
    }
    if let Some(picture) = b.picture {
        out.push_str(&format!("\n## The picture\n{picture}\n"));
    }
    out.push_str(&format!("\n## Situation\n{}\n", b.situation.to_markdown(b.tz).trim_end()));
    out.push_str("\n## Today's contacts\n");
    if b.contacts.is_empty() {
        out.push_str("- none yet\n");
    }
    for c in b.contacts {
        let at = c.at.to_zoned(b.tz.clone()).strftime("%H:%M").to_string();
        out.push_str(&format!("- {at} {:?} ({:?}): {}", c.channel, c.outcome, c.text.trim()));
        if let Some(answer) = &c.answer {
            out.push_str(&format!(" -- they said: {}", cut(answer, MESSAGE_CHARS)));
        }
        out.push('\n');
    }
    out.push_str("\n## Today's thread, latest messages\n");
    if b.thread.is_empty() {
        out.push_str("- nothing yet\n");
    }
    for (owner, text) in b.thread {
        let who = if *owner { "They" } else { "You" };
        out.push_str(&format!("- {who}: {}\n", cut(text.trim(), MESSAGE_CHARS)));
    }
    out.push_str(&format!("\n## What woke you\n{}\n", b.woke.describe()));
    if let Some(feedback) = b.feedback {
        out.push_str(&format!("\n## Feedback waiting\n{feedback}\n"));
    }
    if let Some(owed) = b.owed {
        out.push_str(&format!("\n## Owed\n{owed}\n"));
    }
    out
}

/// The feedback waiting to be seen today, as a few lines the look can time a
/// contact about when the plan says so: its theme, the thing to try and what
/// it is about. `None` when feedback is off or nothing waits.
fn feedback_note(vault: &Vault, today: jiff::civil::Date) -> Option<String> {
    use jatayu_core::agent::growth::GrowthAbout;
    let view = vault.growth_view(today).ok().filter(|v| v.on)?;
    let note = view.current?;
    let mut out = format!(
        "- Theme: {}\n- To try: {}",
        note.theme,
        cut(note.suggestion.trim(), MESSAGE_CHARS)
    );
    match &note.about {
        Some(GrowthAbout::Person { email, name }) => {
            out.push_str(&format!("\n- About: {}", name.as_deref().unwrap_or(email)));
        }
        Some(GrowthAbout::Meeting { title, .. }) | Some(GrowthAbout::Story { title, .. }) => {
            out.push_str(&format!("\n- About: {title}"));
        }
        None => {}
    }
    Some(out)
}

/// Cut `text` to at most `max` characters, with an ellipsis when it was cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max).collect();
    s.push('\u{2026}');
    s
}

/// The part of the picture a look reads: the section about today when a
/// heading names it, else the start; at most `cap` characters either way.
pub(crate) fn picture_excerpt(markdown: &str, cap: usize) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let level = |line: &str| line.trim_start().chars().take_while(|c| *c == '#').count();
    let heading = lines.iter().position(|l| level(l) > 0 && l.to_lowercase().contains("today"));
    let text = match heading {
        Some(start) => {
            let depth = level(lines[start]);
            let end = lines[start + 1..]
                .iter()
                .position(|l| level(l) > 0 && level(l) <= depth)
                .map_or(lines.len(), |i| start + 1 + i);
            lines[start..end].join("\n")
        }
        None => markdown.to_string(),
    };
    cut(text.trim(), cap)
}

/// What to tell the look about a conversation still owed, when what woke it
/// is one: that it is owed, and, once the owner's day is nearly over, that it
/// must be written now.
pub(crate) fn owed_note(
    woke: &Woke,
    situation: &Situation,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<String> {
    let Woke::FloorDue { floor } = woke else { return None };
    let name = match floor {
        Floor::Start => "first",
        Floor::End => "closing",
    };
    let closing = *floor == Floor::End
        && situation.usual.is_some_and(|usual| {
            // On the owner's day: a usual last sign of 00:20 is tonight's.
            let date = jatayu_core::agent::proactive::owner_day(now, tz);
            jatayu_core::agent::proactive::on_owner_day(date, usual.last, tz)
                .is_some_and(|last| now.as_second() >= last.as_second() - CLOSING_MINUTES * 60)
        });
    let which = match floor {
        Floor::Start => "start",
        Floor::End => "end",
    };
    Some(if closing {
        format!(
            "Today's {name} conversation is owed now and its window is closing: write it \
             (contact with floor \"{which}\")."
        )
    } else {
        format!(
            "Today's {name} conversation has not happened. If this is a good moment, write it \
             (contact with floor \"{which}\"); if not, say when to look again."
        )
    })
}

/// Take a look's answer apart. Tolerant: optional fields may be missing or
/// empty, an unknown channel is left to the situation, and a contact that is
/// missing, empty or invalid becomes "nothing" with the reason kept.
pub(crate) fn parse_verdict(answer: &Value) -> CheckVerdict {
    let text_of = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    let reason = text_of(answer, "reason").unwrap_or_default();
    let next_wake_minutes =
        answer.get("nextWakeMinutes").and_then(Value::as_u64).map(|m| m.clamp(5, 1440) as u32);
    let nothing = |reason: String| CheckVerdict {
        act: Act::Nothing,
        contact: None,
        next_wake_minutes,
        reason,
    };
    match answer.get("act").and_then(Value::as_str).map(str::trim) {
        Some("think") => CheckVerdict { act: Act::Think, contact: None, next_wake_minutes, reason },
        Some("contact") => {
            let Some(c) = answer.get("contact").filter(|c| c.is_object()) else {
                return nothing(format!("it chose to make contact but wrote none. {reason}"));
            };
            let channel = c.get("channel").and_then(|v| serde_json::from_value(v.clone()).ok());
            let floor = c.get("floor").and_then(|v| serde_json::from_value(v.clone()).ok());
            let choices: Vec<String> = c
                .get("choices")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let request = ContactRequest {
                channel,
                text: text_of(c, "text").unwrap_or_default(),
                spoken: text_of(c, "spoken"),
                choices,
                why_now: text_of(c, "whyNow").unwrap_or_default(),
                expects_reply: c.get("expectsReply").and_then(Value::as_bool).unwrap_or(false),
                about: text_of(c, "about"),
                floor,
            };
            match request.validate() {
                Ok(()) if !request.text.is_empty() && !request.why_now.is_empty() => CheckVerdict {
                    act: Act::Contact,
                    contact: Some(request),
                    next_wake_minutes,
                    reason,
                },
                Ok(()) => nothing(format!("its contact had no words or no reason. {reason}")),
                Err(e) => nothing(format!("its contact was not valid ({e}). {reason}")),
            }
        }
        _ => nothing(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::proactive::{Channel, Usual};
    use serde_json::json;

    #[test]
    fn a_contact_is_taken_apart_with_what_it_gave() {
        let v = parse_verdict(&json!({
            "act": "contact",
            "contact": {
                "channel": "desktop", "text": "How did the interview go?",
                "choices": ["Well", " ", "Badly"], "whyNow": "It ended five minutes ago",
                "expectsReply": true, "floor": "start", "spoken": ""
            },
            "nextWakeMinutes": 2,
            "reason": "meeting ended"
        }));
        assert_eq!(v.act, Act::Contact);
        let c = v.contact.unwrap();
        assert_eq!(c.channel, Some(Channel::Desktop));
        assert_eq!(c.choices, vec!["Well", "Badly"]);
        assert_eq!(c.floor, Some(Floor::Start));
        assert_eq!(c.spoken, None);
        assert!(c.expects_reply);
        assert_eq!(v.next_wake_minutes, Some(5), "clamped to the schema's floor");
    }

    #[test]
    fn missing_and_unknown_things_are_tolerated() {
        let v = parse_verdict(&json!({
            "act": "contact",
            "contact": { "channel": "carrier pigeon", "text": "Hi", "whyNow": "Because" },
            "reason": "x"
        }));
        assert_eq!(v.act, Act::Contact);
        assert_eq!(v.contact.unwrap().channel, None);
        assert_eq!(v.next_wake_minutes, None);
    }

    #[test]
    fn an_empty_or_missing_contact_is_nothing_with_the_reason() {
        let none = parse_verdict(&json!({ "act": "contact", "reason": "r" }));
        assert_eq!(none.act, Act::Nothing);
        assert!(none.reason.contains("wrote none") && none.contact.is_none());
        let empty = parse_verdict(&json!({
            "act": "contact", "contact": { "text": "  ", "whyNow": "w" }, "reason": "r"
        }));
        assert_eq!(empty.act, Act::Nothing);
        let no_why = parse_verdict(&json!({
            "act": "contact", "contact": { "text": "hello" }, "reason": "r"
        }));
        assert_eq!(no_why.act, Act::Nothing);
    }

    #[test]
    fn think_nothing_and_nonsense() {
        assert_eq!(parse_verdict(&json!({ "act": "think", "reason": "r" })).act, Act::Think);
        assert_eq!(parse_verdict(&json!({ "act": "nothing", "reason": "r" })).act, Act::Nothing);
        assert_eq!(parse_verdict(&json!({ "act": "dance" })).act, Act::Nothing);
        assert_eq!(parse_verdict(&json!("what")).act, Act::Nothing);
    }

    #[test]
    fn the_picture_is_read_from_its_plan_for_today() {
        let md = "# The picture\nMonth: ship\n\n## Plan for today\n- call Sam\n- write\n\n## Tomorrow\n- rest\n";
        let got = picture_excerpt(md, 3000);
        assert!(got.contains("call Sam") && got.contains("Plan for today"));
        assert!(!got.contains("rest") && !got.contains("Month"));
        // No such heading: the start, cut.
        let got = picture_excerpt("abcdefghij", 4);
        assert_eq!(got, "abcd\u{2026}");
    }

    #[test]
    fn the_closing_window_is_called_out() {
        let tz = TimeZone::UTC;
        let usual = Usual {
            first: jiff::civil::time(8, 0, 0, 0),
            last: jiff::civil::time(22, 0, 0, 0),
            days: 5,
        };
        let s = Situation { usual: Some(usual), ..Situation::default() };
        let at =
            |h: i8, m: i8| tz.to_timestamp(jiff::civil::date(2026, 11, 28).at(h, m, 0, 0)).unwrap();
        let early = owed_note(&Woke::FloorDue { floor: Floor::End }, &s, at(20, 50), &tz).unwrap();
        assert!(!early.contains("closing:"), "{early}");
        let late = owed_note(&Woke::FloorDue { floor: Floor::End }, &s, at(21, 45), &tz).unwrap();
        assert!(late.contains("owed now"), "{late}");
        assert!(owed_note(&Woke::FirstActivity, &s, at(9, 0), &tz).is_none());
    }
}
