use laravel::ai::Usage;
use laravel::ai::events::{
    AgentFailedOver, AgentPrompted, AudioFailed, AudioGenerated, ClassificationFailed, Classified, Classifying,
    EmbeddingsFailed, EmbeddingsGenerated, GeneratingAudio, GeneratingEmbeddings, GeneratingImage,
    GeneratingTranscription, ImageFailed, ImageGenerated, StepCompleted, StepFailed, ToolApprovalRequested, ToolFailed,
    ToolInvoked, TranscriptionFailed, TranscriptionGenerated,
};
use laravel::config::ai::{Ai, ProviderConfig};
use laravel::event::{Dispatcher, Event};

use crate::ai_trace::{AiTrace, Call, Media, Step, recorder};
use crate::history::{AiDetails, AiKind, AiUsage};
use crate::recorder::Recorder;

const MASK: &str = "••••••";
const LONGEST_ERROR: usize = 500;

fn trace(add: impl FnOnce(&Recorder, &mut AiTrace)) {
    if let Some(recorder) = recorder() {
        recorder.trace_ai(add);
    }
}

fn label(value: impl std::fmt::Debug) -> String {
    let name = format!("{value:?}");
    let mut label = String::new();
    for character in name.chars() {
        if character.is_uppercase() && !label.is_empty() {
            label.push(' ');
        }
        label.extend(character.to_lowercase());
    }
    label
}

fn usage(usage: &Usage) -> Option<AiUsage> {
    let usage = AiUsage {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        cached_tokens: usage.cache_read_input_tokens.unwrap_or_default(),
        cache_write_tokens: usage.cache_write_input_tokens.unwrap_or_default(),
        reasoning_tokens: usage.reasoning_tokens.unwrap_or_default(),
    };
    (usage != AiUsage::default()).then_some(usage)
}

fn count(number: usize) -> Option<u64> {
    (number > 0).then_some(number as u64)
}

fn embeddings_started(event: &GeneratingEmbeddings) -> Option<AiDetails> {
    AiDetails {
        inputs: count(event.input_count),
        dimensions: event.dimensions.and_then(|dimensions| count(dimensions as usize)),
        ..AiDetails::default()
    }
    .known()
}

fn embeddings_generated(event: &EmbeddingsGenerated) -> Option<AiDetails> {
    AiDetails {
        inputs: count(event.input_count),
        dimensions: event.dimensions.and_then(|dimensions| count(dimensions as usize)),
        cache_hits: count(event.cache_hits),
        cache_misses: count(event.cache_misses),
        ..AiDetails::default()
    }
    .known()
}

fn images_generated(event: &ImageGenerated) -> Option<AiDetails> {
    AiDetails {
        images: count(event.image_count),
        ..AiDetails::default()
    }
    .known()
}

fn audio_generated(event: &AudioGenerated) -> Option<AiDetails> {
    AiDetails {
        mime_type: Some(event.mime_type.clone()).filter(|mime_type| !mime_type.is_empty()),
        ..AiDetails::default()
    }
    .known()
}

fn transcription_generated(event: &TranscriptionGenerated) -> Option<AiDetails> {
    AiDetails {
        audio_seconds: event.audio_seconds.filter(|seconds| *seconds > 0.0),
        ..AiDetails::default()
    }
    .known()
}

fn questions(number: usize) -> Option<AiDetails> {
    AiDetails {
        questions: count(number),
        ..AiDetails::default()
    }
    .known()
}

fn nothing<T>(_: &T) -> Option<AiDetails> {
    None
}

pub(crate) fn configured_keys() -> Vec<String> {
    let config = laravel::config();
    config
        .section::<Ai>()
        .providers
        .values()
        .filter_map(|provider| match provider {
            ProviderConfig::Anthropic(provider) => provider.api_key.clone(),
            ProviderConfig::OpenAi(provider) => provider.api_key.clone(),
            ProviderConfig::Gemini(provider) => provider.api_key.clone(),
            ProviderConfig::LaravelCloud(provider) => provider.api_key.clone(),
            ProviderConfig::TypeSafe(provider) => provider.api_key.clone(),
            ProviderConfig::ElevenLabs(provider) => provider.api_key.clone(),
            ProviderConfig::Xai(provider) => provider.api_key.clone(),
            ProviderConfig::OpenAiCompatible(provider) => provider.api_key.clone(),
            _ => None,
        })
        .collect()
}

pub(crate) fn mask_secrets(text: &str, keys: &[String]) -> String {
    let mut clean = text.to_owned();
    for key in keys.iter().filter(|key| key.len() >= 4) {
        clean = clean.replace(key.as_str(), MASK);
    }

    let delimiter = |character: char| character.is_whitespace() || "\"'`,;&?(){}[]<>".contains(character);
    let mut masked = String::with_capacity(clean.len());
    let mut bearer = false;
    for piece in clean.split_inclusive(delimiter) {
        let word = piece.trim_end_matches(delimiter);
        let rest = &piece[word.len()..];
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (Some(name), value),
            None => (None, word),
        };
        let named = name.is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            ["key", "token", "secret", "password"]
                .iter()
                .any(|secret| name.ends_with(secret))
        });
        let shaped = ["sk-", "pk-", "rk-", "AIza", "xai-"]
            .iter()
            .any(|prefix| value.starts_with(prefix) && value.len() >= prefix.len() + 8);
        if !value.is_empty() && (bearer || named || shaped) {
            if let Some(name) = name {
                masked.push_str(name);
                masked.push('=');
            }
            masked.push_str(MASK);
        } else {
            masked.push_str(word);
        }
        masked.push_str(rest);
        if !word.is_empty() {
            bearer = word.eq_ignore_ascii_case("bearer");
        }
    }

    masked
}

pub(crate) fn cut(text: String, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn scrub(error: &str, keys: &[String]) -> String {
    cut(mask_secrets(error, keys), LONGEST_ERROR)
}

fn clean(error: &str) -> String {
    scrub(error, &configured_keys())
}

async fn step_completed(event: Event<StepCompleted>) {
    trace(|recorder, trace| {
        trace.step(
            recorder,
            Step {
                invocation_id: event.invocation_id.clone(),
                agent: event.agent.clone(),
                number: event.step_number as u64,
                provider: event.provider.clone(),
                model: event.model.clone(),
                usage: usage(&event.usage),
                finish_reason: Some(label(event.finish_reason)),
                error: None,
            },
        );
    });
}

async fn step_failed(event: Event<StepFailed>) {
    let error = clean(&event.error);
    trace(|recorder, trace| {
        trace.step(
            recorder,
            Step {
                invocation_id: event.invocation_id.clone(),
                agent: event.agent.clone(),
                number: event.step_number as u64,
                provider: event.provider.clone(),
                model: event.model.clone(),
                usage: event.usage.as_ref().and_then(usage),
                finish_reason: None,
                error: Some(error),
            },
        );
    });
}

async fn tool_failed(event: Event<ToolFailed>) {
    let error = clean(&event.error);
    trace(|_, trace| trace.tool_failed(&event.invocation_id, &event.tool_call_id, error));
}

async fn tool_invoked(event: Event<ToolInvoked>) {
    trace(|recorder, trace| {
        trace.tool_invoked(
            recorder,
            &event.invocation_id,
            &event.agent,
            &event.tool_call_id,
            event.tool.clone(),
            event.successful,
        );
    });
}

async fn agent_prompted(event: Event<AgentPrompted>) {
    trace(|recorder, trace| {
        trace.prompted(
            recorder,
            &event.invocation_id,
            &event.agent,
            event.provider.clone(),
            event.model.clone(),
            usage(&event.usage),
            label(event.stopped_by),
        );
    });
}

async fn agent_failed_over(event: Event<AgentFailedOver>) {
    let failover = format!(
        "{} → {}: {}",
        event.from_provider,
        event.to_provider,
        clean(&event.error)
    );
    trace(|recorder, trace| trace.failed_over(recorder, &event.invocation_id, &event.agent, failover));
}

async fn approval_requested(event: Event<ToolApprovalRequested>) {
    let tools = event
        .pending_approvals
        .iter()
        .map(|approval| approval.tool.clone())
        .collect();
    trace(|recorder, trace| trace.awaiting_approval(recorder, &event.invocation_id, &event.agent, tools));
}

macro_rules! media {
    ($events:ident, $kind:ident, $started:ty, $finished:ty, $failed:ty, $begun:expr, $ended:expr) => {
        $events.listen_at_dispatch(|event: Event<$started>| async move {
            trace(|recorder, trace| {
                trace.media_started(
                    recorder,
                    Call {
                        invocation_id: event.invocation_id.clone(),
                        kind: AiKind::$kind,
                        provider: event.provider.clone(),
                        model: event.model.clone(),
                        details: $begun(&*event),
                    },
                );
            });
        });
        $events.listen_at_dispatch(|event: Event<$finished>| async move {
            trace(|recorder, trace| {
                trace.media_finished(
                    recorder,
                    Media {
                        invocation_id: event.invocation_id.clone(),
                        kind: AiKind::$kind,
                        provider: event.provider.clone(),
                        model: event.model.clone(),
                        usage: usage(&event.usage),
                        error: None,
                        details: $ended(&*event),
                    },
                );
            });
        });
        $events.listen_at_dispatch(|event: Event<$failed>| async move {
            let error = clean(&event.error);
            trace(|recorder, trace| {
                trace.media_finished(
                    recorder,
                    Media {
                        invocation_id: event.invocation_id.clone(),
                        kind: AiKind::$kind,
                        provider: event.provider.clone(),
                        model: event.model.clone(),
                        usage: None,
                        error: Some(error),
                        details: None,
                    },
                );
            });
        });
    };
}

pub fn listen(events: &mut Dispatcher) {
    events
        .listen_at_dispatch(step_completed)
        .listen_at_dispatch(step_failed)
        .listen_at_dispatch(tool_failed)
        .listen_at_dispatch(tool_invoked)
        .listen_at_dispatch(agent_prompted)
        .listen_at_dispatch(agent_failed_over)
        .listen_at_dispatch(approval_requested);
    media!(
        events,
        Embeddings,
        GeneratingEmbeddings,
        EmbeddingsGenerated,
        EmbeddingsFailed,
        embeddings_started,
        embeddings_generated
    );
    media!(
        events,
        Image,
        GeneratingImage,
        ImageGenerated,
        ImageFailed,
        nothing,
        images_generated
    );
    media!(
        events,
        Audio,
        GeneratingAudio,
        AudioGenerated,
        AudioFailed,
        nothing,
        audio_generated
    );
    media!(
        events,
        Transcription,
        GeneratingTranscription,
        TranscriptionGenerated,
        TranscriptionFailed,
        nothing,
        transcription_generated
    );
    events.listen_at_dispatch(|event: Event<Classifying>| async move {
        trace(|recorder, trace| {
            trace.media_started(
                recorder,
                Call {
                    invocation_id: event.invocation_id.clone(),
                    kind: AiKind::Classification,
                    provider: event.provider.clone(),
                    model: event.model.clone(),
                    details: questions(event.question_count),
                },
            );
        });
    });
    events.listen_at_dispatch(|event: Event<Classified>| async move {
        trace(|recorder, trace| {
            trace.media_finished(
                recorder,
                Media {
                    invocation_id: event.invocation_id.clone(),
                    kind: AiKind::Classification,
                    provider: event.provider.clone(),
                    model: event.model.clone(),
                    usage: usage(&event.usage),
                    error: None,
                    details: questions(event.question_count),
                },
            );
        });
    });
    events.listen_at_dispatch(|event: Event<ClassificationFailed>| async move {
        let error = clean(&event.error);
        trace(|recorder, trace| {
            trace.media_finished(
                recorder,
                Media {
                    invocation_id: event.invocation_id.clone(),
                    kind: AiKind::Classification,
                    provider: event.provider.clone(),
                    model: event.model.clone(),
                    usage: event.usage.as_ref().and_then(usage),
                    error: Some(error),
                    details: questions(event.question_count),
                },
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::scrub;

    #[test]
    fn a_provider_error_keeps_its_words_and_loses_every_api_key() {
        let configured = vec!["configured-secret-value".to_owned()];
        let error = "401 for Bearer abc.def and https://x.test/v1?api_key=zzz123: bad key sk-ant-0123456789 or configured-secret-value";

        let clean = scrub(error, &configured);

        assert!(
            clean.starts_with("401 for Bearer •••••• and https://x.test/v1?api_key=••••••"),
            "{clean}"
        );
        for leaked in ["abc.def", "zzz123", "sk-ant", "configured-secret"] {
            assert!(!clean.contains(leaked), "{leaked} in {clean}");
        }
    }
}
