//! The assistant's tools that need the service: what it senses right now
//! (`read_situation`), and reaching the owner where it chooses
//! (`reach_owner`). Offered only to a daytime run of the nightly dream (`Drafting::pass`). See
//! `crate::agent::proactive` and `docs/plans/behaviour-change.md`.

use super::*;

/// The tool name the assistant reads the situation by.
pub(in crate::agent) const READ_SITUATION: &str = "read_situation";
/// The tool name the assistant reaches the owner by.
pub(in crate::agent) const REACH_OWNER: &str = "reach_owner";

/// The assistant's own tools for one pass: [`READ_SITUATION`] and
/// [`REACH_OWNER`].
///
/// Neither is in the core's catalogue, which has no service to sense with or
/// channel to send through. They are not gated either: the gate asks about
/// what a tool *is* in the catalogue, and a name it does not know runs. The
/// limits on reaching out are `crate::agent::proactive::contact::reach`'s, which is the
/// one place they are kept -- here every refusal comes back as a result the
/// model reads, never as an error that would stop the pass.
pub(in crate::agent) fn proactive_tools(service: Arc<Service>) -> Vec<PortableDynamicTool> {
    vec![read_situation_tool(service.clone()), reach_owner_tool(service)]
}

fn read_situation_tool(service: Arc<Service>) -> PortableDynamicTool {
    PortableDynamicTool::new(
        READ_SITUATION,
        "Read their situation as it is this minute: which devices they were last active on and \
         how long ago, whether they are in a meeting or on a call, what is next on the \
         calendar and the free stretches left today, when their day started and their usual \
         range, how quickly they have answered you on each channel lately, what is left of \
         today's limits on contacts, and whether you are paused. Read it again before you \
         reach out: it changes while you think.",
        serde_json::json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false,
        }),
        move |_arguments: serde_json::Value| {
            let service = service.clone();
            Box::pin(async move {
                let Some(vault) = service.get() else {
                    return Ok(ToolOutput::json(serde_json::json!({
                        "error": "no vault is open",
                    })));
                };
                let read = {
                    let service = service.clone();
                    crate::service::blocking(move || {
                        let book = vault.assistant_book().unwrap_or_default();
                        let situation =
                            crate::agent::proactive::situation::situation(&service, &vault, &book);
                        let tz = vault.agent_settings().unwrap_or_default().zone();
                        Ok((situation.to_markdown(&tz), situation))
                    })
                    .await
                };
                Ok(ToolOutput::json(match read {
                    Ok((markdown, situation)) => serde_json::json!({
                        "summary": markdown,
                        "situation": situation,
                    }),
                    Err(e) => serde_json::json!({ "error": e.message }),
                }))
            })
        },
    )
}

fn reach_owner_tool(service: Arc<Service>) -> PortableDynamicTool {
    PortableDynamicTool::new(
        REACH_OWNER,
        "Talk to them unprompted -- the only way you do. Your playbook says when; this is how. \
         Every contact has to clear the bar: something they would want to know now, said in \
         the fewest words, in your own voice, that they could act on, and not a nudge you sent \
         about the same thing lately. The `why_now` is kept with it -- say what is true about \
         this moment that makes it the moment. Leave `channel` out and the situation picks \
         (the panel when they are at the desk, their phone when they are not); name one only \
         when you have a reason. A call is for what cannot wait, and may be turned into a \
         message. If you decide to say nothing, use channel `silent` with the reason so the \
         decision is kept. You may be refused -- over today's limit, or not allowed to reach \
         out yet: the answer says so, and then you carry on without it.",
        serde_json::json!({
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "What you say, as you would say it to them. Short.",
                },
                "why_now": {
                    "type": "string",
                    "description": "One sentence: why this moment.",
                },
                "channel": {
                    "type": "string",
                    "enum": ["desktop", "phone", "voice", "call", "silent"],
                    "description": "Where. Omit to let the situation decide.",
                },
                "spoken": {
                    "type": "string",
                    "description": "What to say aloud when it is spoken or called, if it should \
                                    differ from the text.",
                },
                "choices": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Up to four short answers they can tap.",
                },
                "expects_reply": {
                    "type": "boolean",
                    "description": "Whether you are waiting on an answer.",
                },
                "about": {
                    "type": "string",
                    "description": "What this is about -- a goal, a task, a habit -- by name.",
                },
                "floor": {
                    "type": "string",
                    "enum": ["start", "end"],
                    "description": "Set when this is the day's first or closing conversation.",
                },
            },
            "required": ["text", "why_now"],
            "additionalProperties": false,
        }),
        move |arguments: serde_json::Value| {
            let service = service.clone();
            Box::pin(async move {
                let request = contact_request(&arguments)
                    .map_err(|e| ToolExecutionError::invalid_args(format!("reach_owner: {e}")))?;
                let Some(vault) = service.get() else {
                    return Ok(ToolOutput::json(refused("no vault is open")));
                };
                Ok(ToolOutput::json(
                    match crate::agent::proactive::contact::reach(&service, &vault, request).await {
                        Ok(contact) => serde_json::json!({
                            "id": contact.id,
                            "channel": contact.channel,
                            "outcome": contact.outcome,
                        }),
                        Err(why) => refused(&why),
                    },
                ))
            })
        },
    )
}

fn refused(why: &str) -> serde_json::Value {
    serde_json::json!({
        "sent": false,
        "refused": why,
        "note": "Nothing was sent. Carry on without it, and say in your account of this pass \
                 what you wanted to say and why it did not go.",
    })
}

/// A [`jatayu_core::agent::proactive::ContactRequest`] from a call's arguments, which
/// the model writes in snake_case (`whyNow` is accepted too).
fn contact_request(
    arguments: &Value,
) -> Result<jatayu_core::agent::proactive::ContactRequest, String> {
    let Some(object) = arguments.as_object() else {
        return Err("the arguments must be an object".into());
    };
    let mut camel = serde_json::Map::new();
    for (key, value) in object {
        let key = match key.as_str() {
            "why_now" => "whyNow",
            "expects_reply" => "expectsReply",
            other => other,
        };
        // A model that writes `null` for an optional means "not set".
        if !value.is_null() {
            camel.insert(key.to_string(), value.clone());
        }
    }
    let request: jatayu_core::agent::proactive::ContactRequest =
        serde_json::from_value(Value::Object(camel)).map_err(|e| e.to_string())?;
    request.validate().map_err(|e| e.to_string())?;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_is_read_from_snake_case() {
        let request = contact_request(&serde_json::json!({
            "text": "Your 2pm just ended.",
            "why_now": "Meeting over, first gap of the day",
            "channel": "desktop",
            "choices": ["Now", "Later"],
            "expects_reply": true,
            "spoken": null,
        }))
        .unwrap();
        assert_eq!(request.channel, Some(jatayu_core::agent::proactive::Channel::Desktop));
        assert_eq!(request.why_now, "Meeting over, first gap of the day");
        assert!(request.expects_reply);
        assert_eq!(request.choices, ["Now", "Later"]);
        assert!(request.spoken.is_none());
    }

    #[test]
    fn a_contact_without_a_why_is_refused() {
        assert!(contact_request(&serde_json::json!({ "text": "Hi" })).is_err());
        assert!(contact_request(&serde_json::json!("Hi")).is_err());
    }

    #[test]
    fn a_refusal_is_a_result_not_an_error() {
        let out = refused("over today's limit");
        assert_eq!(out["sent"], false);
        assert_eq!(out["refused"], "over today's limit");
    }
}
