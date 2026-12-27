#[allow(dead_code)]
mod common;

use std::time::Duration;

use common::{Value, configure_with, record_of};
use futures_util::{StreamExt as _, stream};
use laravel::ai::events::{ClassificationFailed, Classifying, EmbeddingsGenerated, TranscriptionGenerated};
use laravel::ai::{
    self, Attachment, FinishReason, Message, Role, Schema, StepEvent, StepRequest, StepResponse, StepStream, Stop,
    TextProvider, ToolCall, Usage,
};
use laravel::config::ai::{Ai, ProviderConfig};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::{AiContent, History, MessagesLayer, RequestRecord};
use tracing::Instrument as _;
use tracing_subscriber::layer::SubscriberExt as _;

const PROMPT: &str = "PROMPT-SECRET";
const ARGUMENT: &str = "ARGUMENT-SECRET";
const RESULT: &str = "RESULT-SECRET";
const OUTPUT: &str = "OUTPUT-SECRET";
const REASONING: &str = "REASONING-SECRET";
const NESTED_TOKEN: &str = "NESTED-TOKEN-SECRET";
const API_KEY: &str = "configured-key-12345";
const QUESTION: &str = "QUESTION-SECRET";
const TRANSCRIPT: &str = "TRANSCRIPT-SECRET";
const IMAGE_FAILURE: &str = "the image service is down";

struct Scripted;

impl Scripted {
    fn reply(request: &StepRequest) -> laravel::Result<StepResponse> {
        let instructions = request.instructions.clone().unwrap_or_default();
        if instructions == "broken" {
            return Err(laravel::Error::msg(format!(
                "401 unauthorized, key {API_KEY} and sk-live-abcdefgh1234 rejected"
            )));
        }
        if instructions == "graded" {
            return Ok(Self::graded(request));
        }
        let tools: Vec<&str> = match instructions.as_str() {
            "concierge" => vec!["look_up", "forecast"],
            "clumsy" => vec!["explode"],
            "boss" => vec!["delegate"],
            "chief" => vec!["delegate_recorded"],
            "careful" => vec!["look_up"],
            "doomed" | "lingering" => vec!["linger"],
            "short-lived" => vec!["linger_briefly"],
            _ => Vec::new(),
        };
        let asked = request
            .messages
            .iter()
            .any(|message: &Message| message.role == Role::Tool);
        if asked && matches!(instructions.as_str(), "doomed" | "short-lived") {
            return Err(laravel::Error::msg("the provider went away"));
        }
        let calls: Vec<ToolCall> = tools
            .iter()
            .filter(|_| !asked)
            .map(|name| ToolCall {
                id: format!("call_{name}"),
                name: (*name).to_owned(),
                arguments: if instructions == "careful" {
                    json!({ "subject": ARGUMENT, "options": { "filters": [{ "token": NESTED_TOKEN }] } })
                } else {
                    json!({ "subject": ARGUMENT })
                },
                result_id: None,
            })
            .collect();

        Ok(StepResponse {
            text: if calls.is_empty() {
                OUTPUT.to_owned()
            } else {
                String::new()
            },
            finish_reason: if calls.is_empty() {
                FinishReason::Stop
            } else {
                FinishReason::ToolCalls
            },
            tool_calls: calls,
            reasoning: if instructions == "thoughtful" {
                REASONING.to_owned()
            } else {
                String::new()
            },
            usage: Usage {
                input_tokens: 100,
                output_tokens: 20,
                cache_read_input_tokens: Some(7),
                cache_write_input_tokens: Some(5),
                reasoning_tokens: Some(3),
            },
            provider: request.provider.clone(),
            model: request.model.clone(),
            ..StepResponse::default()
        })
    }
}

impl Scripted {
    fn graded(request: &StepRequest) -> StepResponse {
        let tool_ran = request.messages.iter().any(|message| message.role == Role::Tool);
        let corrected = request
            .messages
            .iter()
            .any(|message| format!("{message:?}").contains("did not match"));
        let (text, finish_reason, tool_calls) = match (tool_ran, corrected) {
            (false, false) => ("no grade yet", FinishReason::Stop, Vec::new()),
            (false, true) => (
                "",
                FinishReason::ToolCalls,
                vec![ToolCall {
                    id: "call_look_up".to_owned(),
                    name: "look_up".to_owned(),
                    arguments: json!({ "subject": ARGUMENT }),
                    result_id: None,
                }],
            ),
            (true, _) => (r#"{"score":7}"#, FinishReason::Stop, Vec::new()),
        };

        StepResponse {
            text: text.to_owned(),
            finish_reason,
            tool_calls,
            provider: request.provider.clone(),
            model: request.model.clone(),
            ..StepResponse::default()
        }
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Schema)]
struct Grade {
    score: u8,
}

impl TextProvider for Scripted {
    async fn stream_step(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        tokio::time::sleep(Duration::from_millis(15)).await;
        Ok(stream::iter([Ok(StepEvent::Finish(Self::reply(request)?))]).boxed())
    }
}

struct ScriptedAi;

impl ServiceProvider for ScriptedAi {
    fn register(&self, app: &mut Registrar) {
        app.ai().extend("scripted", |_, _| async { Ok(Scripted) });
    }
}

#[laravel::ai::tool]
/// Look something up in the database.
async fn look_up(subject: String) -> laravel::Result<String> {
    tokio::time::sleep(Duration::from_millis(10)).await;
    common::select_one().await?;
    Ok(format!("{RESULT} {subject}"))
}

#[laravel::ai::tool]
/// Tell the weather.
async fn forecast(subject: String) -> laravel::Result<String> {
    tokio::time::sleep(Duration::from_millis(30)).await;
    Ok(format!("{RESULT} {subject}"))
}

#[laravel::ai::tool]
/// Always fails.
async fn explode(subject: String) -> laravel::Result<String> {
    Err(laravel::Error::msg(format!(
        "the warehouse is closed ({})",
        subject.len()
    )))
}

#[laravel::ai::tool]
/// Ask a helper.
async fn delegate(subject: String) -> laravel::Result<String> {
    Ok(ai::agent("helper").prompt(subject).await?.output)
}

#[laravel::ai::tool]
/// Ask a helper that is recorded.
async fn delegate_recorded(subject: String) -> laravel::Result<String> {
    Ok(ai::agent("helper").middleware(AiContent).prompt(subject).await?.output)
}

#[laravel::ai::tool]
/// Leave a task running.
async fn linger(subject: String) -> laravel::Result<String> {
    laravel::task::spawn(tokio::time::sleep(Duration::from_secs(10)));
    Ok(format!("{RESULT} {subject}"))
}

#[laravel::ai::tool]
/// Leave a short task running.
async fn linger_briefly(subject: String) -> laravel::Result<String> {
    laravel::task::spawn(tokio::time::sleep(Duration::from_millis(250)));
    Ok(format!("{RESULT} {subject}"))
}

async fn doomed() -> &'static str {
    let run = ai::agent("doomed").tools(ai::tools![linger]).prompt(PROMPT).await;
    assert!(run.is_err());
    "ok"
}

async fn short_lived() -> &'static str {
    let run = ai::agent("short-lived")
        .tools(ai::tools![linger_briefly])
        .prompt(PROMPT)
        .await;
    assert!(run.is_err());
    tokio::time::sleep(Duration::from_millis(500)).await;
    "ok"
}

async fn lingering() -> laravel::Result<&'static str> {
    ai::agent("lingering").tools(ai::tools![linger]).prompt(PROMPT).await?;
    Ok("ok")
}

async fn abandoned_body() -> laravel::http::Response {
    let events = ai::agent("concierge")
        .tools(ai::tools![look_up, forecast])
        .prompt(PROMPT)
        .stream()
        .take(1);
    let chunks = events.map(|event| {
        event
            .map(|_| "tick;")
            .map_err(|error| std::io::Error::other(error.to_string()))
    });

    laravel::http::Response::from_http(axum::http::Response::new(axum::body::Body::from_stream(chunks)))
}

async fn recorded(instructions: &str, prompt: impl Into<String>) -> laravel::Result<&'static str> {
    ai::agent(instructions)
        .tools(ai::tools![look_up, forecast, explode, delegate_recorded])
        .middleware(AiContent)
        .prompt(prompt)
        .await?;
    Ok("ok")
}

async fn recorded_concierge() -> laravel::Result<&'static str> {
    recorded("concierge", PROMPT).await
}

async fn recorded_stopped() -> laravel::Result<&'static str> {
    ai::agent("concierge")
        .tools(ai::tools![look_up, forecast])
        .middleware(AiContent)
        .stop_when(Stop::after_steps(1))
        .prompt(PROMPT)
        .await?;
    Ok("ok")
}

async fn recorded_reasoning() -> laravel::Result<&'static str> {
    recorded("thoughtful", PROMPT).await
}

async fn recorded_clumsy() -> laravel::Result<&'static str> {
    recorded("clumsy", PROMPT).await
}

async fn recorded_chief() -> laravel::Result<&'static str> {
    recorded("chief", PROMPT).await
}

async fn recorded_careful() -> laravel::Result<&'static str> {
    recorded("careful", PROMPT).await
}

async fn recorded_key() -> laravel::Result<&'static str> {
    recorded("plain", format!("my key is {API_KEY} and sk-live-abcdefgh1234")).await
}

async fn recorded_written() -> laravel::Result<&'static str> {
    recorded("plain", r#"{"order":7,"token":"abc"}"#).await
}

async fn recorded_long() -> laravel::Result<&'static str> {
    recorded("plain", "é".repeat(10_001)).await
}

async fn recorded_attached() -> laravel::Result<&'static str> {
    ai::agent("plain")
        .middleware(AiContent)
        .attach(Attachment::from_bytes("IMAGE-BYTES", "image/png"))
        .prompt(PROMPT)
        .await?;
    Ok("ok")
}

async fn recorded_graded() -> laravel::Result<&'static str> {
    ai::agent("graded")
        .middleware(AiContent)
        .output::<Grade>()
        .tools(ai::tools![look_up])
        .prompt(PROMPT)
        .await?;
    Ok("ok")
}

async fn recorded_streamed() -> laravel::Result<&'static str> {
    let mut events = ai::agent("concierge")
        .tools(ai::tools![look_up, forecast])
        .middleware(AiContent)
        .prompt(PROMPT)
        .stream();
    while let Some(event) = events.next().await {
        event?;
    }
    Ok("ok")
}

async fn concierge() -> laravel::Result<&'static str> {
    ai::agent("concierge")
        .tools(ai::tools![look_up, forecast])
        .prompt(PROMPT)
        .await?;
    Ok("ok")
}

async fn two_runs() -> laravel::Result<&'static str> {
    let (first, second) = tokio::join!(
        ai::agent("concierge")
            .tools(ai::tools![look_up, forecast])
            .prompt(PROMPT),
        ai::agent("clumsy").tools(ai::tools![explode]).prompt(PROMPT),
    );
    first?;
    second?;
    Ok("ok")
}

async fn clumsy() -> laravel::Result<&'static str> {
    ai::agent("clumsy").tools(ai::tools![explode]).prompt(PROMPT).await?;
    Ok("ok")
}

async fn broken() -> &'static str {
    assert!(ai::agent("broken").prompt(PROMPT).await.is_err());
    "ok"
}

async fn boss() -> laravel::Result<&'static str> {
    ai::agent("boss").tools(ai::tools![delegate]).prompt(PROMPT).await?;
    Ok("ok")
}

async fn streamed() -> laravel::Result<&'static str> {
    let mut events = ai::agent("concierge")
        .tools(ai::tools![look_up, forecast])
        .prompt(PROMPT)
        .stream();
    while let Some(event) = events.next().await {
        event?;
    }
    Ok("ok")
}

async fn streamed_body() -> laravel::http::Response {
    let events = ai::agent("plain").prompt(PROMPT).stream();
    let chunks = events.map(|event| {
        event
            .map(|_| "tick;")
            .map_err(|error| std::io::Error::other(error.to_string()))
    });

    laravel::http::Response::from_http(axum::http::Response::new(axum::body::Body::from_stream(chunks)))
}

async fn embedded() -> laravel::Result<&'static str> {
    let _fake = ai::fake_embeddings();
    ai::embed(PROMPT).await?;
    Ok("ok")
}

async fn embedded_many() -> laravel::Result<&'static str> {
    let _fake = ai::fake_embeddings().reply([ai::fake_embedding(8), ai::fake_embedding(8)]);
    ai::embeddings([PROMPT, OUTPUT]).await?;
    Ok("ok")
}

async fn classified() -> laravel::Result<&'static str> {
    let _fake = ai::fake_classification().reply(true);
    ai::classify(PROMPT)
        .boolean("urgent", QUESTION)
        .boolean("angry", QUESTION)
        .await?;
    Ok("ok")
}

async fn classification_leaked() -> laravel::Result<&'static str> {
    laravel::event::dispatch(ClassificationFailed {
        invocation_id: "leaked".to_owned(),
        provider: "scripted".to_owned(),
        model: "scripted-1".to_owned(),
        question_count: 1,
        error: format!("401 unauthorized, key {API_KEY}"),
        usage: None,
    })
    .await?;
    Ok("ok")
}

async fn classification_unfinished() -> laravel::Result<&'static str> {
    laravel::event::dispatch(Classifying {
        invocation_id: "stuck".to_owned(),
        provider: "scripted".to_owned(),
        model: "scripted-1".to_owned(),
        question_count: 1,
    })
    .await?;
    Ok("ok")
}

async fn classification_failed() -> &'static str {
    let _fake = ai::fake_classification().prevent_stray_classifications();
    assert!(ai::classify(PROMPT).boolean("urgent", QUESTION).await.is_err());
    "ok"
}

async fn classifications_together() -> &'static str {
    let _fake = ai::fake_classification().reply(true).prevent_stray_classifications();
    let (first, second) = tokio::join!(
        ai::classify(PROMPT).boolean("urgent", QUESTION),
        ai::classify(PROMPT).boolean("urgent", QUESTION),
    );
    assert!(first.is_ok() != second.is_ok());
    "ok"
}

async fn run_then_failed_classification() -> laravel::Result<&'static str> {
    concierge().await?;
    classification_failed().await;
    Ok("ok")
}

async fn imaged() -> laravel::Result<&'static str> {
    let _fake = ai::fake_images().reply(b"IMAGE-BYTES".to_vec());
    ai::image(PROMPT).await?;
    Ok("ok")
}

async fn imaged_failed() -> &'static str {
    let _fake = ai::fake_images().reply_with(|_| Err(laravel::Error::msg(IMAGE_FAILURE)));
    assert!(ai::image(PROMPT).await.is_err());
    "ok"
}

async fn spoken() -> laravel::Result<&'static str> {
    let _fake = ai::fake_audio().reply_with_mime(b"AUDIO-BYTES".to_vec(), "audio/ogg");
    ai::audio(PROMPT).await?;
    Ok("ok")
}

async fn transcribed() -> laravel::Result<&'static str> {
    let _fake = ai::fake_transcriptions().reply(TRANSCRIPT);
    ai::transcribe(ai::Attachment::from_bytes(b"AUDIO-BYTES", "audio/mpeg")).await?;
    Ok("ok")
}

async fn embedded_from_cache() -> laravel::Result<&'static str> {
    laravel::event::dispatch(EmbeddingsGenerated {
        invocation_id: "cached".to_owned(),
        provider: "scripted".to_owned(),
        model: "scripted-1".to_owned(),
        input_count: 3,
        dimensions: None,
        usage: Usage::default(),
        cache_hits: 2,
        cache_misses: 1,
    })
    .await?;
    Ok("ok")
}

async fn transcribed_with_length() -> laravel::Result<&'static str> {
    laravel::event::dispatch(TranscriptionGenerated {
        invocation_id: "timed".to_owned(),
        provider: "scripted".to_owned(),
        model: "scripted-1".to_owned(),
        audio_seconds: Some(65.5),
        usage: Usage::default(),
    })
    .await?;
    Ok("ok")
}

fn app() -> Application {
    app_with([])
}

fn app_with<const N: usize>(envs: [(&str, &str); N]) -> Application {
    configure_with(envs)
        .with_providers(|providers| {
            providers.add(ScriptedAi);
        })
        .with_config(|config, _| {
            let ai = config.section_mut::<Ai>();
            ai.default = "scripted".to_owned();
            ai.add_provider(
                "scripted",
                ProviderConfig::from(ProviderConfig::custom("scripted").default_model("scripted-1")),
            );
            ai.add_provider("anthropic", laravel::config::ai::Anthropic::with_api_key(API_KEY));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/concierge", concierge);
                route.get("/recorded-concierge", recorded_concierge);
                route.get("/recorded-stopped", recorded_stopped);
                route.get("/recorded-reasoning", recorded_reasoning);
                route.get("/recorded-clumsy", recorded_clumsy);
                route.get("/recorded-chief", recorded_chief);
                route.get("/recorded-careful", recorded_careful);
                route.get("/recorded-key", recorded_key);
                route.get("/recorded-written", recorded_written);
                route.get("/recorded-long", recorded_long);
                route.get("/recorded-attached", recorded_attached);
                route.get("/recorded-streamed", recorded_streamed);
                route.get("/recorded-graded", recorded_graded);
                route.get("/two-runs", two_runs);
                route.get("/clumsy", clumsy);
                route.get("/broken", broken);
                route.get("/boss", boss);
                route.get("/streamed", streamed);
                route.get("/streamed-body", streamed_body);
                route.get("/embedded", embedded);
                route.get("/embedded-many", embedded_many);
                route.get("/classified", classified);
                route.get("/classification-failed", classification_failed);
                route.get("/classification-leaked", classification_leaked);
                route.get("/classification-unfinished", classification_unfinished);
                route.get("/doomed", doomed);
                route.get("/short-lived", short_lived);
                route.get("/lingering", lingering);
                route.get("/abandoned-body", abandoned_body);
                route.get("/classifications-together", classifications_together);
                route.get("/run-then-failed-classification", run_then_failed_classification);
                route.get("/imaged", imaged);
                route.get("/imaged-failed", imaged_failed);
                route.get("/spoken", spoken);
                route.get("/transcribed", transcribed);
                route.get("/embedded-from-cache", embedded_from_cache);
                route.get("/transcribed-with-length", transcribed_with_length);
            });
        })
        .create()
}

fn logging() -> tracing::subscriber::DefaultGuard {
    tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::default()))
}

fn spans(record: &Value) -> Vec<Value> {
    record["ai"].as_array().unwrap().clone()
}

fn of_kind<'a>(spans: &'a [Value], kind: &str) -> Vec<&'a Value> {
    spans.iter().filter(|span| span["kind"] == kind).collect()
}

fn run_of<'a>(spans: &'a [Value], span: &Value) -> &'a Value {
    &spans[span["parent"].as_u64().unwrap() as usize]
}

fn tool<'a>(spans: &'a [Value], name: &str) -> &'a Value {
    spans
        .iter()
        .find(|span| span["kind"] == "tool" && span["name"] == name)
        .unwrap()
}

#[laravel::test(app = app)]
async fn a_run_records_its_model_and_tool_calls_with_tokens_and_durations(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/concierge").await;
    let spans = spans(&record);

    let runs = of_kind(&spans, "agent");
    assert_eq!(runs.len(), 1, "{spans:#?}");
    assert_eq!(runs[0]["provider"], "scripted");
    assert_eq!(runs[0]["model"], "scripted-1");
    assert_eq!(runs[0]["finish_reason"], "model");
    assert_eq!(runs[0]["error"], Value::Null);
    let models = of_kind(&spans, "model");
    assert_eq!(models.len(), 2);
    assert_eq!(
        models[0]["usage"],
        json!({ "input_tokens": 100, "output_tokens": 20, "cached_tokens": 7, "cache_write_tokens": 5, "reasoning_tokens": 3 })
    );
    assert_eq!(runs[0]["usage"]["input_tokens"], 200);
    assert_eq!(runs[0]["usage"]["output_tokens"], 40);
    for span in &spans {
        assert!(
            span["duration_ms"].as_f64().is_some_and(|duration| duration >= 9.0),
            "{span}"
        );
    }
    for child in models.iter().chain(&of_kind(&spans, "tool")) {
        assert_eq!(run_of(&spans, child)["kind"], "agent");
    }
    assert_eq!(record["queries"].as_array().unwrap().len(), 1);

    let first_call = models[0]["start_ms"].as_f64().unwrap() + models[0]["duration_ms"].as_f64().unwrap();
    let look_up = tool(&spans, "look_up");
    assert!(first_call <= look_up["start_ms"].as_f64().unwrap() + 0.5, "{spans:#?}");
}

#[laravel::test(app = app)]
async fn parallel_runs_keep_their_own_tools_and_a_failed_tool_is_one_entry(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/two-runs").await;
    let spans = spans(&record);

    let runs = of_kind(&spans, "agent");
    assert_eq!(runs.len(), 2, "{spans:#?}");
    let tools = of_kind(&spans, "tool");
    assert_eq!(tools.len(), 3);
    let parent = |name: &str| tool(&spans, name)["parent"].clone();
    assert_eq!(parent("look_up"), parent("forecast"));
    assert_ne!(parent("look_up"), parent("explode"));
    let failed: Vec<_> = spans.iter().filter(|span| !span["error"].is_null()).collect();
    assert_eq!(failed.len(), 1, "{spans:#?}");
    assert_eq!(failed[0]["name"], "explode");
    assert!(failed[0]["error"].as_str().unwrap().contains("the warehouse is closed"));
}

#[laravel::test(app = app)]
async fn no_prompt_output_argument_or_result_reaches_the_record(app: Application) {
    let _logging = logging();

    for path in ["/concierge", "/clumsy", "/boss", "/streamed"] {
        let record = record_of(&app, path).await;
        assert!(!spans(&record).is_empty(), "{path}");
        let stored = record["ai"].to_string();
        for secret in [PROMPT, ARGUMENT, RESULT, OUTPUT] {
            assert!(!stored.contains(secret), "{path} stored {secret}: {stored}");
        }
    }
}

#[laravel::test(app = app)]
async fn a_failed_run_is_marked_with_the_provider_error_without_its_api_keys(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/broken").await;
    let spans = spans(&record);

    assert_eq!(spans.len(), 2, "{spans:#?}");
    for span in &spans {
        let error = span["error"].as_str().unwrap();
        assert!(error.contains("401 unauthorized"), "{error}");
        assert!(!error.contains(API_KEY) && !error.contains("sk-live"), "{error}");
        assert!(span["duration_ms"].is_f64());
    }
}

#[laravel::test(app = app)]
async fn a_sub_agent_run_nests_under_the_tool_call_that_started_it(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/boss").await;
    let spans = spans(&record);

    let runs = of_kind(&spans, "agent");
    assert_eq!(runs.len(), 2, "{spans:#?}");
    let helper = runs.iter().find(|run| !run["parent"].is_null()).unwrap();
    assert_eq!(run_of(&spans, helper)["name"], "delegate");
    assert_eq!(run_of(&spans, run_of(&spans, helper))["parent"], Value::Null);
}

#[laravel::test(app = app)]
async fn a_streamed_run_is_recorded_like_any_other(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/streamed").await);

    assert_eq!(of_kind(&spans, "agent").len(), 1, "{spans:#?}");
    assert_eq!(of_kind(&spans, "model").len(), 2);
    assert_eq!(of_kind(&spans, "tool").len(), 2);
    assert!(
        spans
            .iter()
            .all(|span| span["duration_ms"].is_f64() && span["error"].is_null())
    );
}

#[laravel::test(app = app)]
async fn a_run_that_streams_the_response_body_is_recorded_when_the_body_ends(app: Application) {
    let _logging = logging();

    let response = app.get("/streamed-body").await;
    let id = response.header("x-debugbar-id").unwrap().to_owned();
    response.assert_ok().assert_see("tick;");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let record: Value = app.get(format!("/_debugbar/requests/{id}")).await.json();
    let spans = spans(&record);

    assert_eq!(of_kind(&spans, "agent").len(), 1, "{record:#}");
    assert_eq!(of_kind(&spans, "model").len(), 1);
}

#[laravel::test(app = app)]
async fn embeddings_show_as_one_entry_with_their_provider_and_model(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/embedded").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "embeddings");
    assert_eq!(spans[0]["name"], "Embeddings");
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
    assert!(!spans[0]["model"].as_str().unwrap().is_empty());
    assert!(spans[0]["duration_ms"].is_f64());
}

#[laravel::test(app = app)]
async fn embeddings_record_their_input_count_and_dimensions(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/embedded-many").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["details"]["inputs"], 2);
    assert_eq!(spans[0]["details"]["dimensions"], 8);
}

#[laravel::test(app = app)]
async fn a_classification_is_one_entry_with_its_question_count(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classified").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "classification");
    assert_eq!(spans[0]["name"], "Classification");
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
    assert!(!spans[0]["model"].as_str().unwrap().is_empty());
    assert!(spans[0]["duration_ms"].is_f64());
    assert_eq!(spans[0]["error"], Value::Null);
    assert_eq!(spans[0]["details"], json!({ "questions": 2 }));
}

#[laravel::test(app = app)]
async fn a_failed_classification_is_one_entry_with_its_error_and_question_count(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classification-failed").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "classification");
    let error = spans[0]["error"].as_str().unwrap();
    assert!(
        !error.is_empty() && error != "The classification did not finish",
        "{error}"
    );
    assert_eq!(spans[0]["details"], json!({ "questions": 1 }));
    assert!(spans[0]["duration_ms"].is_f64());
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
}

#[laravel::test(app = app)]
async fn a_classification_error_is_stored_without_its_api_keys(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classification-leaked").await);

    let error = spans[0]["error"].as_str().unwrap();
    assert!(
        error.contains("401 unauthorized") && !error.contains(API_KEY),
        "{error}"
    );
}

#[laravel::test(app = app)]
async fn a_classification_that_never_finishes_is_one_failed_entry(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classification-unfinished").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["error"], "The classification did not finish");
    assert_eq!(spans[0]["details"], json!({ "questions": 1 }));
}

#[laravel::test(app = app)]
async fn a_failed_run_is_marked_when_a_task_keeps_its_span_open(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/doomed").await);

    let run = of_kind(&spans, "agent")[0];
    assert!(run["error"].as_str().unwrap().contains("went away"), "{spans:#?}");
    assert!(run["duration_ms"].is_f64(), "{spans:#?}");
}

#[laravel::test]
async fn a_failed_run_ends_before_the_task_that_outlives_it() {
    let _logging = logging();
    let app = app_with([("APP_DEBUG", "false")]);

    let spans = spans(&record_of(&app, "/short-lived").await);

    let ends = |span: &Value| span["start_ms"].as_f64().unwrap() + span["duration_ms"].as_f64().unwrap();
    let last_call = *of_kind(&spans, "model").last().unwrap();
    assert!(
        ends(of_kind(&spans, "agent")[0]) - ends(last_call) < 100.0,
        "{spans:#?}"
    );
}

#[laravel::test(app = app)]
async fn a_finished_run_has_no_error_when_a_task_keeps_its_span_open(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/lingering").await);

    let run = of_kind(&spans, "agent")[0];
    assert_eq!(run["error"], Value::Null, "{spans:#?}");
    assert!(run["duration_ms"].is_f64());
}

#[laravel::test(app = app)]
async fn a_run_left_behind_by_its_response_body_is_recorded_as_unfinished(app: Application) {
    let _logging = logging();

    let response = app.get("/abandoned-body").await;
    let id = response.header("x-debugbar-id").unwrap().to_owned();
    response.assert_ok().assert_see("tick;");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let record: Value = app.get(format!("/_debugbar/requests/{id}")).await.json();
    let spans = spans(&record);

    let runs = of_kind(&spans, "agent");
    assert_eq!(runs.len(), 1, "{record:#}");
    assert_eq!(runs[0]["error"], "The run did not finish");
    assert!(runs[0]["duration_ms"].is_f64());
}

#[laravel::test(app = app)]
async fn a_good_and_a_failed_classification_at_the_same_time_are_two_entries(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classifications-together").await);

    assert_eq!(spans.len(), 2, "{spans:#?}");
    assert_eq!(spans.iter().filter(|span| span["error"].is_null()).count(), 1);
    assert_eq!(spans.iter().filter(|span| !span["error"].is_null()).count(), 1);
}

#[laravel::test(app = app)]
async fn a_failed_classification_comes_last_and_the_run_keeps_its_children(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/run-then-failed-classification").await);

    let last = spans.last().unwrap();
    assert_eq!(last["kind"], "classification");
    assert_eq!(last["parent"], Value::Null);
    for child in of_kind(&spans, "model").iter().chain(&of_kind(&spans, "tool")) {
        assert_eq!(run_of(&spans, child)["kind"], "agent");
    }
}

#[laravel::test(app = app)]
async fn an_image_is_one_entry_with_its_image_count(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/imaged").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "image");
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
    assert!(!spans[0]["model"].as_str().unwrap().is_empty());
    assert!(spans[0]["duration_ms"].is_f64());
    assert_eq!(spans[0]["details"], json!({ "images": 1 }));
}

#[laravel::test(app = app)]
async fn a_failed_image_keeps_its_error(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/imaged-failed").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "image");
    assert!(spans[0]["error"].as_str().unwrap().contains(IMAGE_FAILURE));
    assert_eq!(spans[0]["details"], Value::Null);
}

#[laravel::test(app = app)]
async fn audio_is_one_entry_with_its_mime_type(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/spoken").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "audio");
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
    assert!(!spans[0]["model"].as_str().unwrap().is_empty());
    assert!(spans[0]["duration_ms"].is_f64());
    assert_eq!(spans[0]["details"], json!({ "mime_type": "audio/ogg" }));
}

#[laravel::test(app = app)]
async fn a_transcription_is_one_entry_with_its_provider_and_model(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/transcribed").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "transcription");
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
    assert!(!spans[0]["model"].as_str().unwrap().is_empty());
    assert!(spans[0]["duration_ms"].is_f64());
}

#[laravel::test(app = app)]
async fn embeddings_record_how_many_inputs_came_from_the_cache(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/embedded-from-cache").await);

    assert_eq!(
        spans[0]["details"],
        json!({ "inputs": 3, "cache_hits": 2, "cache_misses": 1 })
    );
}

#[laravel::test(app = app)]
async fn a_transcription_records_the_length_of_its_audio(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/transcribed-with-length").await);

    assert_eq!(spans[0]["details"], json!({ "audio_seconds": 65.5 }));
}

#[laravel::test(app = app)]
async fn no_input_question_image_audio_or_transcript_reaches_the_record(app: Application) {
    let _logging = logging();

    for path in [
        "/embedded-many",
        "/classified",
        "/classification-failed",
        "/imaged",
        "/spoken",
        "/transcribed",
    ] {
        let stored = record_of(&app, path).await["ai"].to_string();

        assert!(stored.len() > 2, "{path}");
        for secret in [PROMPT, OUTPUT, QUESTION, TRANSCRIPT, "IMAGE-BYTES", "AUDIO-BYTES"] {
            assert!(!stored.contains(secret), "{path} stored {secret}: {stored}");
        }
    }
}

#[test]
fn a_stored_entry_without_details_still_loads() {
    let stored = json!({
        "kind": "embeddings", "name": "Embeddings", "provider": "p", "model": "m",
        "start_ms": 0.0, "duration_ms": 1.0
    });

    let loaded: laravel_rust_debugbar::AiSpan = serde_json::from_value(stored).unwrap();

    assert!(loaded.details.is_none());
}

#[laravel::test(app = app)]
async fn a_run_inside_a_command_is_part_of_the_command_record(app: Application) {
    let history = std::sync::Arc::new(History::new(laravel_rust_debugbar::MemoryStorage::default(), 10, 100));
    let _logging =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::new(history.clone())));

    app.scope(async || {
        let span = tracing::info_span!(target: "laravel::console", "command", command = "orders:advise");
        async {
            concierge().await.unwrap();
            streamed().await.unwrap();
        }
        .instrument(span)
        .await;
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;

    let record = history.latest().await.unwrap().unwrap();
    assert_eq!(record.uri, "orders:advise");
    let runs = record.ai.iter().filter(|span| span.parent.is_none()).count();
    assert_eq!(runs, 2, "{:#?}", record.ai);
}

#[test]
fn a_record_stored_before_ai_activity_was_collected_still_loads() {
    let record = RequestRecord::new(1, laravel_rust_debugbar::RecordKind::Request, "GET", "/");
    let mut stored = serde_json::to_value(record).unwrap();
    stored.as_object_mut().unwrap().remove("ai");

    let loaded: RequestRecord = serde_json::from_value(stored).unwrap();

    assert!(loaded.ai.is_empty());
}

fn models(spans: &[Value]) -> Vec<&Value> {
    of_kind(spans, "model")
}

fn entry<'a>(side: &'a Value, label: &str) -> &'a Value {
    side.as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["label"] == label)
        .map(|entry| &entry["value"])
        .unwrap_or_else(|| panic!("no {label} in {side}"))
}

fn labels(side: &Value) -> Vec<&str> {
    side.as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["label"].as_str().unwrap())
        .collect()
}

#[laravel::test(app = app)]
async fn a_tool_records_its_arguments_as_input(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    let content = &tool(&spans, "look_up")["content"];
    assert_eq!(entry(&content["input"], "Arguments"), &json!({ "subject": ARGUMENT }));
}

#[laravel::test(app = app)]
async fn a_tool_records_its_result_as_output(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    let content = &tool(&spans, "look_up")["content"];
    assert_eq!(
        entry(&content["output"], "Result"),
        &json!(format!("{RESULT} {ARGUMENT}"))
    );
}

#[laravel::test(app = app)]
async fn the_first_model_call_records_the_instructions_and_the_prompt(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    let input = &models(&spans)[0]["content"]["input"];
    assert_eq!(
        input,
        &json!([
            { "label": "Instructions", "value": "concierge" },
            { "label": "User", "value": PROMPT },
        ])
    );
}

#[laravel::test(app = app)]
async fn the_first_model_call_has_no_earlier_messages(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    assert!(models(&spans)[0]["content"].get("earlier").is_none());
}

#[laravel::test(app = app)]
async fn the_second_model_call_records_only_the_new_messages_and_how_many_came_before(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    let content = &models(&spans)[1]["content"];
    assert_eq!(content["earlier"], 2);
    assert_eq!(
        labels(&content["input"]),
        ["Tool result: look_up", "Tool result: forecast"]
    );
}

#[laravel::test(app = app)]
async fn a_model_call_records_the_answer(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    assert_eq!(
        models(&spans)[1]["content"]["output"],
        json!([{ "label": "Answer", "value": OUTPUT }])
    );
}

#[laravel::test(app = app)]
async fn a_model_call_records_its_reasoning_before_the_answer(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-reasoning").await);

    assert_eq!(
        models(&spans)[0]["content"]["output"],
        json!([
            { "label": "Reasoning", "value": REASONING },
            { "label": "Answer", "value": OUTPUT },
        ])
    );
}

#[laravel::test(app = app)]
async fn a_model_call_records_each_tool_call_it_asks_for(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-concierge").await);

    let output = &models(&spans)[0]["content"]["output"];
    assert_eq!(labels(output), ["Tool call: look_up", "Tool call: forecast"]);
    assert_eq!(entry(output, "Tool call: look_up"), &json!({ "subject": ARGUMENT }));
}

#[laravel::test(app = app)]
async fn a_nested_agent_records_its_own_messages_and_not_those_of_its_caller(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-chief").await);

    let helper = models(&spans)
        .into_iter()
        .find(|model| model["content"]["input"][0]["value"] == "helper")
        .unwrap();
    assert_eq!(
        helper["content"]["input"],
        json!([
            { "label": "Instructions", "value": "helper" },
            { "label": "User", "value": ARGUMENT },
        ])
    );
}

#[laravel::test(app = app)]
async fn the_caller_of_a_nested_agent_records_what_the_agent_answered_as_the_tool_result(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-chief").await);

    let delegate = &tool(&spans, "delegate_recorded")["content"];
    assert_eq!(entry(&delegate["output"], "Result"), &json!(OUTPUT));
}

#[laravel::test(app = app)]
async fn a_failed_tool_records_its_arguments_and_no_result(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-clumsy").await);

    let content = &tool(&spans, "explode")["content"];
    assert_eq!(labels(&content["input"]), ["Arguments"]);
    assert_eq!(content["output"], json!([]));
}

#[laravel::test(app = app)]
async fn a_tool_whose_run_ends_before_another_model_call_has_no_result(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-stopped").await);

    let content = &tool(&spans, "look_up")["content"];
    assert_eq!(labels(&content["input"]), ["Arguments"]);
    assert_eq!(content["output"], json!([]));
}

#[laravel::test(app = app)]
async fn a_tool_called_while_correcting_the_output_records_its_result(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-graded").await);

    assert_eq!(
        entry(&tool(&spans, "look_up")["content"]["output"], "Result"),
        &json!(format!("{RESULT} {ARGUMENT}"))
    );
    assert_eq!(labels(&models(&spans)[2]["content"]["input"]), ["Tool result: look_up"]);
}

#[laravel::test(app = app)]
async fn a_streamed_run_records_the_answer_and_the_tool_result(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-streamed").await);

    assert_eq!(
        models(&spans)[1]["content"]["output"],
        json!([{ "label": "Answer", "value": OUTPUT }])
    );
    assert_eq!(
        entry(&tool(&spans, "forecast")["content"]["output"], "Result"),
        &json!(format!("{RESULT} {ARGUMENT}"))
    );
}

#[laravel::test]
async fn a_secret_name_is_masked_at_any_depth_of_the_tool_arguments_when_secrets_are_hidden() {
    let _logging = logging();
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let spans = spans(&record_of(&app, "/recorded-careful").await);

    let call = entry(&models(&spans)[0]["content"]["output"], "Tool call: look_up");
    assert_eq!(call["options"]["filters"][0]["token"], "••••••");
    assert_eq!(call["subject"], ARGUMENT);
}

#[laravel::test]
async fn a_hidden_secret_never_reaches_the_record_in_any_place() {
    let _logging = logging();
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let record = record_of(&app, "/recorded-careful").await;

    assert!(!record["ai"].to_string().contains(NESTED_TOKEN));
}

#[laravel::test(app = app)]
async fn an_api_key_in_the_prompt_is_masked(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-key").await);

    assert_eq!(
        entry(&models(&spans)[0]["content"]["input"], "User"),
        "my key is •••••• and ••••••"
    );
}

#[laravel::test]
async fn a_secret_name_in_a_text_that_is_json_is_masked_when_secrets_are_hidden() {
    let _logging = logging();
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let spans = spans(&record_of(&app, "/recorded-written").await);

    assert_eq!(
        entry(&models(&spans)[0]["content"]["input"], "User"),
        &json!({"order": 7, "token": "••••••"})
    );
}

#[laravel::test(app = app)]
async fn tool_arguments_and_messages_are_shown_in_full_by_default(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-careful").await);

    let call = entry(&models(&spans)[0]["content"]["output"], "Tool call: look_up");
    assert_eq!(call["options"]["filters"][0]["token"], NESTED_TOKEN);
}

#[laravel::test(app = app)]
async fn a_secret_name_in_a_text_that_is_json_is_shown_by_default(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-written").await);

    assert_eq!(
        entry(&models(&spans)[0]["content"]["input"], "User"),
        &json!({"order": 7, "token": "abc"})
    );
}

#[laravel::test]
async fn a_name_in_the_masked_setting_is_masked_in_the_tool_arguments_when_secrets_are_shown() {
    let _logging = logging();
    let app = app_with([("DEBUGBAR_MASKED", "subject")]);

    let spans = spans(&record_of(&app, "/recorded-careful").await);

    let call = entry(&models(&spans)[0]["content"]["output"], "Tool call: look_up");
    assert_eq!(call["subject"], "••••••");
    assert_eq!(call["options"]["filters"][0]["token"], NESTED_TOKEN);
}

#[laravel::test]
async fn an_api_key_in_the_prompt_is_masked_when_secrets_are_hidden_too() {
    let _logging = logging();
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let spans = spans(&record_of(&app, "/recorded-key").await);

    assert_eq!(
        entry(&models(&spans)[0]["content"]["input"], "User"),
        "my key is •••••• and ••••••"
    );
}

#[laravel::test(app = app)]
async fn a_value_over_ten_thousand_characters_is_cut_on_a_character(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/recorded-long").await);

    let expected = format!("{}…", "é".repeat(10_000));
    assert_eq!(entry(&models(&spans)[0]["content"]["input"], "User"), &json!(expected));
}

#[laravel::test(app = app)]
async fn an_attachment_records_its_type_and_nothing_else(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/recorded-attached").await;

    let spans = spans(&record);
    assert_eq!(entry(&models(&spans)[0]["content"]["input"], "Attachment"), "image/png");
    assert!(!record["ai"].to_string().contains("IMAGE-BYTES"));
}

#[laravel::test(app = app)]
async fn an_agent_without_the_middleware_has_no_content_key(app: Application) {
    let _logging = logging();

    let record = record_of(&app, "/concierge").await;

    assert!(
        spans(&record)
            .iter()
            .all(|span| span.as_object().unwrap().get("content").is_none())
    );
}

#[laravel::test(app = app)]
async fn the_middleware_outside_a_recorded_request_leaves_the_run_unchanged(app: Application) {
    let output = app
        .scope(async || {
            ai::agent("plain")
                .middleware(AiContent)
                .prompt(PROMPT)
                .await
                .unwrap()
                .output
        })
        .await;

    assert_eq!(output, OUTPUT);
}

#[laravel::test(app = app)]
async fn a_model_call_records_its_cache_write_tokens(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/concierge").await);

    assert_eq!(models(&spans)[0]["usage"]["cache_write_tokens"], 5);
}

#[test]
fn a_stored_entry_without_cache_write_tokens_or_content_still_loads() {
    let stored = json!({
        "kind": "model", "name": "m", "provider": "p", "model": "m",
        "start_ms": 0.0, "duration_ms": 1.0,
        "usage": { "input_tokens": 1, "output_tokens": 2, "cached_tokens": 3, "reasoning_tokens": 4 }
    });

    let loaded: laravel_rust_debugbar::AiSpan = serde_json::from_value(stored).unwrap();

    assert_eq!(loaded.usage.unwrap().cache_write_tokens, 0);
    assert!(loaded.content.is_none());
}
