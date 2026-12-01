//! Asking a decision model a question.
//!
//! A decision model -- Jev, from TypeSafe, directly or through OpenRouter;
//! OpenAI's Decisions API; one of the d3 models on this computer -- does not
//! write. It is handed some content and a question with a fixed set of
//! answers, and answers with one of them and how sure it is. See
//! [`jatayu_core::llm::DecisionApi`] for the two request shapes and where
//! each is served. A model on this computer is not sent a request at all:
//! [`choose`] hands it to [`crate::local::decide`].
//!
//! One question per request, of one kind -- a choice -- because that is the
//! one thing this application asks one: which of somebody's categories a
//! message belongs in. Both APIs take several questions about one piece of
//! content per request; neither takes several pieces of content, so sorting
//! twenty messages is twenty requests, which is what they are priced and
//! timed for (tenths of a second, a few hundred tokens each, output free).
//!
//! Over [`crate::http::client`], not `rig`: there is no chat, no stream and
//! no tool call here, just a JSON body posted to an address the person
//! chose, which is what that client is for.

use jatayu_core::llm::{DecisionAccess, DecisionApi};
use jatayu_core::usage::Counts;
use serde_json::{Map, Value, json};

use crate::error::{CommandError, CommandResult, codes};

/// How long one answer may take. They are meant to take well under a
/// second; this is for a server that has stopped answering, not a slow one.
const DECISION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// The most of a response read. An answer is a few hundred bytes.
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
/// The name the one question is asked under. Neither model sees it.
const QUESTION: &str = "category";

/// One of the answers a choice question offers.
#[derive(Debug, Clone)]
pub struct ChoiceOption {
    /// What it is called -- the answer the model gives back.
    pub name: String,
    /// When it applies, in the asker's words. Empty is fine: the model then
    /// goes by the name alone.
    pub description: String,
}

/// The model's answer: one of the options' names, and how sure it was if
/// it said.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub name: String,
    /// The model's own measure of how sure it is. Not one scale: a provider's
    /// reads like a probability, a model on this computer's is one minus the
    /// answers' normalised entropy, which is far stricter.
    pub confidence: Option<f64>,
    /// The probability it gave the answer it chose, which is one scale
    /// everywhere -- what a threshold is held against. A provider that gives
    /// no probabilities leaves its confidence here.
    pub probability: Option<f64>,
}

/// What the content is, twice: as fields, for TypeSafe's `state` (which takes
/// an object and is documented to do better with one), and as text, for
/// OpenAI's `input`.
pub struct Content {
    pub fields: Map<String, Value>,
    pub text: String,
}

/// Ask `access`'s model which of `options` fits `content`.
pub async fn choose(
    access: &DecisionAccess,
    content: &Content,
    instructions: &str,
    options: &[ChoiceOption],
) -> CommandResult<Choice> {
    if access.config.is_local() {
        let model = access.config.local_model().ok_or_else(|| {
            CommandError::new(codes::INVALID, "that is not a model this build can run")
        })?;
        return crate::local::decide::choose(model, content, instructions, options).await;
    }
    if access.config.api == DecisionApi::Llm {
        return choose_with_language_model(access, content, instructions, options).await;
    }
    let Some(endpoint) = access.config.request_url() else {
        return Err(CommandError::new(codes::INVALID, "the decision model has no address"));
    };
    // A request to the server's shared model counts against the person it is
    // for, and is refused before anything is sent once their month's share
    // is used up. No meter -- a personal install, a model of the person's
    // own, one on this machine -- and none of this happens.
    if let Some(meter) = &access.meter {
        meter.admit(false).map_err(crate::error::quota_reached)?;
    }
    let body = request_body(access, content, instructions, options);
    let mut request =
        crate::http::model_client(&endpoint)?.post(endpoint).timeout(DECISION_TIMEOUT).json(&body);
    if let Some(key) = &access.key {
        // Gemini's API takes its key in a header of its own, not as a bearer.
        request = if access.config.api == DecisionApi::Google {
            request.header("x-goog-api-key", key)
        } else {
            request.bearer_auth(key)
        };
    }
    let response = request.send().await.map_err(|e| {
        if let Some(meter) = &access.meter {
            meter.record(&Counts { requests: 1, ..Counts::default() });
        }
        crate::http::transport(&e)
    })?;
    let status = response.status();
    // Counted once it has answered, an error answer too: the provider took
    // the request either way.
    if let Some(meter) = &access.meter {
        meter.record(&Counts { requests: 1, ..Counts::default() });
    }
    let bytes = crate::http::read_capped(response, MAX_RESPONSE_BYTES, || {
        "the decision model's answer was too large to read".into()
    })
    .await?;
    if !status.is_success() {
        return Err(refused(status.as_u16(), &bytes));
    }
    let answer: Value = serde_json::from_slice(&bytes).map_err(|e| {
        CommandError::new(codes::PROVIDER, format!("the decision model's answer was not JSON: {e}"))
    })?;
    parse_answer(access.config.api, &answer)
}

/// The request, in whichever shape the configured API takes.
pub fn request_body(
    access: &DecisionAccess,
    content: &Content,
    instructions: &str,
    options: &[ChoiceOption],
) -> Value {
    let model = access.config.model.trim();
    match access.config.api {
        // A model on this computer is never posted to -- see `choose` -- but
        // TypeSafe's is the shape llama.cpp's own server takes for one.
        DecisionApi::TypeSafe | DecisionApi::Local => {
            // A choice without a description "is interpreted by its name
            // alone" -- sent as null rather than an empty string, which
            // would read as a description saying nothing.
            let criteria: Map<String, Value> = options
                .iter()
                .map(|o| {
                    let d = o.description.trim();
                    (o.name.trim().to_string(), if d.is_empty() { Value::Null } else { d.into() })
                })
                .collect();
            json!({
                "model": model,
                "state": Value::Object(content.fields.clone()),
                "questions": {
                    QUESTION: {
                        "type": "choice",
                        "instructions": instructions,
                        "criteria": criteria,
                    }
                },
            })
        }
        DecisionApi::OpenAi => {
            let choices: Vec<Value> = options
                .iter()
                .map(|o| {
                    let d = o.description.trim();
                    let mut c = json!({ "value": o.name.trim() });
                    if !d.is_empty() {
                        c["description"] = d.into();
                    }
                    c
                })
                .collect();
            json!({
                "model": model,
                "input": content.text,
                "questions": [{
                    "type": "choice",
                    "name": QUESTION,
                    "instructions": instructions,
                    "choices": choices,
                }],
            })
        }
        // Gemini's Decisions API is TypeSafe's shape with an `input` (text)
        // where TypeSafe has a `state`, and a description that is an empty
        // string rather than null.
        DecisionApi::Google => {
            let criteria: Map<String, Value> = options
                .iter()
                .map(|o| (o.name.trim().to_string(), o.description.trim().into()))
                .collect();
            json!({
                "model": model,
                "input": content.text,
                "questions": {
                    QUESTION: {
                        "type": "choice",
                        "instructions": instructions,
                        "criteria": criteria,
                    }
                },
            })
        }
        // A language model is asked through the chat client, never posted a
        // body of this kind -- see `choose_with_language_model`.
        DecisionApi::Llm => Value::Null,
    }
}

/// The most a language model's one-word answer may cost: the Small tier's own
/// cap, so a model that reasons before it answers still reaches `submit`.
const LLM_MAX_TOKENS: u32 = jatayu_core::llm::QUICK_MAX_TOKENS;

/// The JSON schema a language model answers a choice under: one property,
/// `choice`, which can only be the name of an option.
pub fn llm_schema(options: &[ChoiceOption]) -> Value {
    let names: Vec<&str> = options.iter().map(|o| o.name.trim()).collect();
    json!({
        "type": "object",
        "properties": { "choice": { "type": "string", "enum": names } },
        "required": ["choice"],
    })
}

/// The system prompt and the message a language model is asked a choice
/// with: the instructions, each option and when it applies, and the content.
pub fn llm_prompts(
    content: &Content,
    instructions: &str,
    options: &[ChoiceOption],
) -> (String, String) {
    let system = "You sort content into exactly one of a fixed set of options. Follow the \
        instructions, use each option's description to decide when it applies, and answer \
        with the name of the single best option."
        .to_string();
    let mut user = format!("Instructions:\n{}\n\nOptions:\n", instructions.trim());
    for o in options {
        let d = o.description.trim();
        if d.is_empty() {
            user.push_str(&format!("- {}\n", o.name.trim()));
        } else {
            user.push_str(&format!("- {}: {d}\n", o.name.trim()));
        }
    }
    user.push_str(&format!("\nContent:\n{}", content.text));
    (system, user)
}

/// The option a language model's answer names. One that names none is about
/// this message -- asking again would get the same -- so it is
/// [`codes::INVALID`]. No probability: mail sorting believes an answer that
/// carries none.
pub fn llm_choice(answer: &Value, options: &[ChoiceOption]) -> CommandResult<Choice> {
    let named = answer.get("choice").and_then(Value::as_str).map(str::trim);
    match named.and_then(|n| options.iter().find(|o| o.name.trim() == n)) {
        Some(o) => {
            Ok(Choice { name: o.name.trim().to_string(), confidence: None, probability: None })
        }
        None => Err(CommandError::new(
            codes::INVALID,
            "the language model's answer named none of the options",
        )),
    }
}

/// Ask a language model over the chat API, at the address the decision card
/// holds, with the key it holds.
async fn choose_with_language_model(
    access: &DecisionAccess,
    content: &Content,
    instructions: &str,
    options: &[ChoiceOption],
) -> CommandResult<Choice> {
    use jatayu_core::llm::{
        LLMConfig, LLMModelConfig, LLMProviderConfig, ModelAccess, ModelTier, Provider,
    };
    let Some(endpoint) = access.config.endpoint() else {
        return Err(CommandError::new(codes::INVALID, "the decision model has no address"));
    };
    let model = LLMModelConfig {
        model: access.config.model.trim().to_string(),
        temperature: Some(0.0),
        max_tokens: Some(LLM_MAX_TOKENS),
        reasoning_effort: None,
    };
    let config = LLMConfig {
        connection: LLMProviderConfig {
            provider: Provider::OpenAi,
            base_url: Some(endpoint.to_string()),
        },
        model: model.clone(),
    };
    let model_access = ModelAccess {
        tier: ModelTier::Small,
        config,
        key: access.key.clone(),
        acknowledgement: access.acknowledgement.clone(),
        meter: access.meter.clone(),
    };
    let client =
        crate::llm::client_for(&model_access).map_err(|e| CommandError::new(codes::PROVIDER, e))?;
    let (system, user) = llm_prompts(content, instructions, options);
    let answer = crate::quick::run_prompt(client, &model, &system, &user, llm_schema(options))
        .await
        .map_err(|e| {
            // "Did not answer" is about this message -- asking again would get
            // the same -- where a failed request is about the model: the first
            // is passed over like a refusal, the second waited out. Without
            // this, one message a model will not classify stopped sorting.
            if e.code == codes::QUICK && e.message == crate::quick::NO_ANSWER {
                CommandError::new(codes::INVALID, "the language model replied without answering")
            } else {
                e
            }
        })?;
    llm_choice(&answer, options)
}

/// The one answer, out of either API's response.
///
/// TypeSafe keys answers by question name; OpenAI lists them, each naming
/// its question, and may answer one with a refusal instead.
pub fn parse_answer(api: DecisionApi, response: &Value) -> CommandResult<Choice> {
    let answer = match api {
        DecisionApi::TypeSafe | DecisionApi::Local => {
            response.get("answers").and_then(|a| a.get(QUESTION))
        }
        DecisionApi::OpenAi => response.get("answers").and_then(Value::as_array).and_then(|a| {
            a.iter().find(|x| x.get("name").and_then(Value::as_str) == Some(QUESTION))
        }),
        // Gemini keys answers by question name, as TypeSafe does.
        DecisionApi::Google => response.get("answers").and_then(|a| a.get(QUESTION)),
        // A language model's answer is read by `llm_choice`, not here.
        DecisionApi::Llm => None,
    };
    let Some(answer) = answer else {
        return Err(CommandError::new(codes::PROVIDER, "the decision model did not answer"));
    };
    if answer.get("type").and_then(Value::as_str) == Some("refusal") {
        return Err(CommandError::new(codes::INVALID, "the decision model declined to answer"));
    }
    let Some(name) = answer.get("choice").and_then(Value::as_str) else {
        return Err(CommandError::new(
            codes::PROVIDER,
            "the decision model's answer named no choice",
        ));
    };
    let confidence = answer.get("confidence").and_then(Value::as_f64);
    // TypeSafe maps each answer to its probability; OpenAI lists them.
    let probability = match answer.get("probabilities") {
        Some(Value::Object(by_name)) => by_name.get(name).and_then(Value::as_f64),
        Some(Value::Array(listed)) => listed
            .iter()
            .find(|p| p.get("value").and_then(Value::as_str) == Some(name))
            .and_then(|p| p.get("probability"))
            .and_then(Value::as_f64),
        _ => None,
    }
    .or(confidence);
    Ok(Choice { name: name.to_string(), confidence, probability })
}

/// Whether `e` is about the one request it answered -- the model declined
/// it, or found something in that message's content it would not take --
/// rather than about the model: a refused key, a server down or busy. Asking
/// again about the same message would get the same answer, so a caller
/// moves past it; a failure of the model is worth waiting out instead.
pub fn about_this_request(e: &CommandError) -> bool {
    e.code == codes::INVALID
}

/// A refusal from the server, as a sentence. The error body's own message
/// is passed on, shortened and with any address taken out, because "422"
/// alone says nothing about which field was wrong.
fn refused(status: u16, body: &[u8]) -> CommandError {
    let detail = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("detail"))
                .map(|d| match d {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
        })
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let detail: String = crate::http::strip_url(detail.trim()).chars().take(300).collect();
    // Gemini answers a bad key as a 400, the same status it uses for content
    // it will not take. Only the first is about the model rather than this
    // message, and mistaking it for the second would skip every message
    // instead of waiting out a bad key.
    let key_trouble = matches!(status, 400 | 403)
        && (body_has(body, "API_KEY_INVALID") || body_has(body, "PERMISSION_DENIED"));
    let (code, what) = match status {
        _ if key_trouble => (codes::PROVIDER, "the decision model's key was refused".to_string()),
        401 | 403 => (codes::PROVIDER, "the decision model's key was refused".to_string()),
        404 => (codes::PROVIDER, "nothing answers at the decision model's address".to_string()),
        429 | 529 => (codes::RATE_LIMITED, "the decision model is busy".to_string()),
        // The request itself -- something about this one message's content
        // -- rather than the model: see `about_this_request`.
        400 | 413 | 422 => {
            (codes::INVALID, format!("the decision model refused the request ({status})"))
        }
        _ => (codes::PROVIDER, format!("the decision model refused the request ({status})")),
    };
    let message = if detail.is_empty() { what } else { format!("{what}: {detail}") };
    CommandError::new(code, message)
}

fn body_has(body: &[u8], needle: &str) -> bool {
    String::from_utf8_lossy(body).contains(needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::llm::DecisionConfig;

    fn access(api: DecisionApi) -> DecisionAccess {
        DecisionAccess {
            config: DecisionConfig { api, url: None, model: api.default_model().into() },
            key: Some("k".into()),
            acknowledgement: String::new(),
            meter: None,
        }
    }

    fn content() -> Content {
        let mut fields = Map::new();
        fields.insert("subject".into(), "Your order has shipped".into());
        Content { fields, text: "subject: Your order has shipped".into() }
    }

    fn options() -> Vec<ChoiceOption> {
        vec![
            ChoiceOption { name: "Receipts".into(), description: "Orders and shipping.".into() },
            ChoiceOption { name: "Other".into(), description: " ".into() },
        ]
    }

    /// The shape TypeSafe's reference gives for `POST /v1/systemone`, which
    /// OpenRouter's `/api/alpha/decisions` takes as it is.
    #[test]
    fn typesafe_is_asked_with_a_state_and_named_questions() {
        let body = request_body(&access(DecisionApi::TypeSafe), &content(), "Which?", &options());
        assert_eq!(
            body,
            json!({
                "model": "jev-latest",
                "state": { "subject": "Your order has shipped" },
                "questions": {
                    "category": {
                        "type": "choice",
                        "instructions": "Which?",
                        "criteria": { "Receipts": "Orders and shipping.", "Other": null },
                    }
                }
            })
        );
    }

    /// The shape OpenAI's Decisions guide gives for a choice question.
    #[test]
    fn openai_is_asked_with_an_input_and_a_list_of_questions() {
        let body = request_body(&access(DecisionApi::OpenAi), &content(), "Which?", &options());
        assert_eq!(
            body,
            json!({
                "model": "gpt-6-luna",
                "input": "subject: Your order has shipped",
                "questions": [{
                    "type": "choice",
                    "name": "category",
                    "instructions": "Which?",
                    "choices": [
                        { "value": "Receipts", "description": "Orders and shipping." },
                        { "value": "Other" },
                    ],
                }]
            })
        );
    }

    #[test]
    fn google_is_asked_with_an_input_and_named_questions() {
        let a = access(DecisionApi::Google);
        let body = request_body(&a, &content(), "Which?", &options());
        assert_eq!(body["input"], "subject: Your order has shipped");
        assert_eq!(body["questions"]["category"]["criteria"]["Other"], "");
        assert_eq!(body["questions"]["category"]["criteria"]["Receipts"], "Orders and shipping.");
        assert!(a.config.request_url().unwrap().ends_with("/decisions"));
        let answer = json!({ "answers": { "category": {
            "type": "choice", "choice": "Other", "confidence": 0.9,
            "probabilities": { "Receipts": 0.1, "Other": 0.9 }
        }}});
        assert_eq!(
            parse_answer(DecisionApi::Google, &answer).unwrap(),
            Choice { name: "Other".into(), confidence: Some(0.9), probability: Some(0.9) }
        );
    }

    #[test]
    fn a_google_bad_key_is_not_a_bad_message() {
        let key = refused(400, br#"{"error":{"code":400,"message":"API key not valid","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#);
        assert_eq!(key.code, codes::PROVIDER);
        assert!(!about_this_request(&key));
        assert_eq!(
            refused(403, br#"{"error":{"status":"PERMISSION_DENIED"}}"#).code,
            codes::PROVIDER
        );
        let safety = refused(400, br#"{"error":{"code":"safety","message":"blocked"}}"#);
        assert!(about_this_request(&safety), "a content refusal is about the message");
    }

    #[test]
    fn a_language_model_chooses_among_the_names() {
        let schema = llm_schema(&options());
        assert_eq!(schema["properties"]["choice"]["enum"], json!(["Receipts", "Other"]));
        let (_, user) = llm_prompts(&content(), "Which?", &options());
        assert!(user.contains("- Receipts: Orders and shipping."), "{user}");
        assert!(user.contains("- Other\n"), "{user}");
        let ok = llm_choice(&json!({ "choice": " Other " }), &options()).unwrap();
        assert_eq!(ok, Choice { name: "Other".into(), confidence: None, probability: None });
        let e = llm_choice(&json!({ "choice": "Nope" }), &options()).unwrap_err();
        assert!(about_this_request(&e));
    }

    #[test]
    fn each_api_answers_in_its_own_shape() {
        let typesafe = json!({
            "model": "jev-latest",
            "answers": { "category": {
                "type": "choice", "choice": "Receipts", "confidence": 0.7,
                "probabilities": { "Receipts": 0.8, "Other": 0.2 }
            }},
            "usage": { "input_tokens": 120, "output_tokens": 12 }
        });
        assert_eq!(
            parse_answer(DecisionApi::TypeSafe, &typesafe).unwrap(),
            Choice { name: "Receipts".into(), confidence: Some(0.7), probability: Some(0.8) }
        );

        let openai = json!({ "answers": [{
            "type": "choice", "name": "category", "choice": "Other",
            "probabilities": [{ "value": "Other", "probability": 0.9 }], "confidence": 0.93
        }]});
        assert_eq!(
            parse_answer(DecisionApi::OpenAi, &openai).unwrap(),
            Choice { name: "Other".into(), confidence: Some(0.93), probability: Some(0.9) }
        );

        let bare = json!({ "answers": { "category": { "choice": "Other", "confidence": 0.6 } } });
        assert_eq!(
            parse_answer(DecisionApi::TypeSafe, &bare).unwrap().probability,
            Some(0.6),
            "no probabilities: the confidence stands in"
        );

        let refusal = json!({ "answers": [{ "type": "refusal", "name": "category" }] });
        let e = parse_answer(DecisionApi::OpenAi, &refusal).unwrap_err();
        assert!(about_this_request(&e), "a refusal is about this message, not the model");
        assert!(parse_answer(DecisionApi::TypeSafe, &json!({ "answers": {} })).is_err());
    }

    #[test]
    fn a_refusal_says_why_without_an_address() {
        let e = refused(422, br#"{"detail":[{"msg":"Field required","loc":["body","state"]}]}"#);
        assert!(e.message.contains("refused the request (422)"), "{}", e.message);
        assert!(e.message.contains("Field required"), "{}", e.message);
        let e = refused(401, br#"{"error":{"message":"bad key at https://api.example.com/x"}}"#);
        assert!(e.message.contains("key was refused"), "{}", e.message);
        assert!(!e.message.contains("https://"), "{}", e.message);
        assert_eq!(refused(429, b"").code, codes::RATE_LIMITED);
        assert!(about_this_request(&refused(422, b"")));
        assert!(!about_this_request(&refused(401, b"")), "a refused key is the model's");
        assert!(!about_this_request(&refused(500, b"")));
    }
}
