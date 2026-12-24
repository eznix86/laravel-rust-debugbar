#[allow(dead_code)]
mod common;

use std::time::Duration;

use common::{Value, configure, record_of};
use futures_util::{StreamExt as _, stream};
use laravel::ai::events::{EmbeddingsGenerated, TranscriptionGenerated};
use laravel::ai::{
    self, FinishReason, Message, Role, StepEvent, StepRequest, StepResponse, StepStream, TextProvider, ToolCall, Usage,
};
use laravel::config::ai::{Ai, ProviderConfig};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::{History, MessagesLayer, RequestRecord};
use tracing::Instrument as _;
use tracing_subscriber::layer::SubscriberExt as _;

const PROMPT: &str = "PROMPT-SECRET";
const ARGUMENT: &str = "ARGUMENT-SECRET";
const RESULT: &str = "RESULT-SECRET";
const OUTPUT: &str = "OUTPUT-SECRET";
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
        let tools: Vec<&str> = match instructions.as_str() {
            "concierge" => vec!["look_up", "forecast"],
            "clumsy" => vec!["explode"],
            "boss" => vec!["delegate"],
            _ => Vec::new(),
        };
        let asked = request
            .messages
            .iter()
            .any(|message: &Message| message.role == Role::Tool);
        let calls: Vec<ToolCall> = tools
            .iter()
            .filter(|_| !asked)
            .map(|name| ToolCall {
                id: format!("call_{name}"),
                name: (*name).to_owned(),
                arguments: json!({ "subject": ARGUMENT }),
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
            usage: Usage {
                input_tokens: 100,
                output_tokens: 20,
                cache_read_input_tokens: Some(7),
                reasoning_tokens: Some(3),
                ..Usage::default()
            },
            provider: request.provider.clone(),
            model: request.model.clone(),
            ..StepResponse::default()
        })
    }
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
    configure()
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
        json!({ "input_tokens": 100, "output_tokens": 20, "cached_tokens": 7, "reasoning_tokens": 3 })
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
async fn a_classification_that_never_finishes_is_one_failed_entry_with_its_question_count(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classification-failed").await);

    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0]["kind"], "classification");
    assert_eq!(spans[0]["error"], "The classification did not finish");
    assert_eq!(spans[0]["details"], json!({ "questions": 1 }));
    assert!(spans[0]["duration_ms"].as_f64().is_some_and(|duration| duration > 0.0));
    assert!(!spans[0]["provider"].as_str().unwrap().is_empty());
}

#[laravel::test(app = app)]
async fn a_good_and_a_failed_classification_at_the_same_time_are_two_entries(app: Application) {
    let _logging = logging();

    let spans = spans(&record_of(&app, "/classifications-together").await);

    assert_eq!(spans.len(), 2, "{spans:#?}");
    assert_eq!(spans.iter().filter(|span| span["error"].is_null()).count(), 1);
    assert_eq!(
        spans
            .iter()
            .filter(|span| span["error"] == "The classification did not finish")
            .count(),
        1
    );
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
