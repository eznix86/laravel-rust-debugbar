use laravel::ai::{ContentPart, Message, Middleware, Next, PendingStep, Role, StepResponse, StepResult, ToolOutput};
use serde_json::Value;

use crate::ai_listeners::{configured_keys, cut, mask_secrets};
use crate::ai_trace::{AiTrace, Shown, recorder};
use crate::config::DebugbarConfig;
use crate::history::AiEntry;
use crate::middleware::mask_keys;
use crate::recorder::Recorder;

const LONGEST_VALUE: usize = 10_000;

#[derive(Debug, Clone, Copy, Default)]
pub struct AiContent;

struct Cleaner {
    keys: Vec<String>,
    settings: DebugbarConfig,
}

impl Cleaner {
    fn new() -> Self {
        Self {
            keys: configured_keys(),
            settings: laravel::config().section::<DebugbarConfig>().clone(),
        }
    }

    fn text(&self, text: &str) -> Value {
        Value::String(cut(mask_secrets(text, &self.keys), LONGEST_VALUE))
    }

    fn written(&self, text: &str) -> Value {
        match serde_json::from_str(text) {
            Ok(value @ (Value::Object(_) | Value::Array(_))) => self.json(value),
            _ => self.text(text),
        }
    }

    fn json(&self, value: Value) -> Value {
        self.strings(mask_keys(value, &self.settings))
    }

    fn strings(&self, value: Value) -> Value {
        match value {
            Value::String(text) => self.text(&text),
            Value::Array(items) => Value::Array(items.into_iter().map(|item| self.strings(item)).collect()),
            Value::Object(map) => Value::Object(map.into_iter().map(|(key, item)| (key, self.strings(item))).collect()),
            value => value,
        }
    }

    fn output(&self, output: &ToolOutput) -> Value {
        match output {
            ToolOutput::Text(text) => self.written(text),
            ToolOutput::Json(Value::String(text)) => self.written(text),
            ToolOutput::Json(value) => self.json(value.clone()),
            ToolOutput::Content(_) => self.written(&output.as_text()),
        }
    }

    fn message(&self, message: &Message) -> Vec<AiEntry> {
        let text = message
            .content
            .iter()
            .filter_map(|part| match part {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let label = match message.role {
            Role::System => Some("System"),
            Role::User => Some("User"),
            Role::Assistant => Some("Assistant"),
            Role::Tool => None,
        };
        let mut entries = Vec::new();
        if let Some(label) = label
            && !text.is_empty()
        {
            entries.push(entry(label, self.written(&text)));
        }
        for part in &message.content {
            match part {
                ContentPart::Attachment(attachment) => {
                    entries.push(entry("Attachment", self.text(&attachment.media_type)));
                }
                ContentPart::ToolResult(result) => {
                    entries.push(entry(
                        &format!("Tool result: {}", result.name),
                        self.output(&result.output),
                    ));
                }
                _ => {}
            }
        }
        entries
    }

    fn answer(&self, response: &StepResponse) -> Vec<AiEntry> {
        let mut entries = Vec::new();
        if !response.reasoning.is_empty() {
            entries.push(entry("Reasoning", self.text(&response.reasoning)));
        }
        if !response.text.is_empty() {
            entries.push(entry("Answer", self.written(&response.text)));
        }
        for call in &response.tool_calls {
            entries.push(entry(
                &format!("Tool call: {}", call.name),
                self.json(call.arguments.clone()),
            ));
        }
        entries
    }
}

fn entry(label: &str, value: Value) -> AiEntry {
    AiEntry {
        label: label.to_owned(),
        value,
    }
}

fn first_unshown(messages: &[Message], shown: usize) -> usize {
    if shown <= messages.len() {
        return shown;
    }
    messages
        .iter()
        .rposition(|message| matches!(message.role, Role::Assistant))
        .map_or(0, |last_answer| last_answer + 1)
}

fn read_input(cleaner: &Cleaner, step: &PendingStep, shown: Shown, trace: &mut AiTrace) {
    let number = step.number as u64;
    let earlier = first_unshown(&step.messages, shown.messages);
    let mut input = Vec::new();
    if !shown.instructions
        && let Some(instructions) = step.instructions.as_deref().filter(|text| !text.is_empty())
    {
        input.push(entry("Instructions", cleaner.text(instructions)));
    }
    for message in &step.messages[earlier..] {
        input.extend(cleaner.message(message));
        for part in &message.content {
            if let ContentPart::ToolResult(result) = part
                && !result.failed
            {
                trace.tool_output(
                    &step.invocation_id,
                    &result.id,
                    entry("Result", cleaner.output(&result.output)),
                );
            }
        }
    }
    trace.model_input(&step.invocation_id, number, earlier, input);
}

fn read_output(
    recorder: &Recorder,
    cleaner: &Cleaner,
    (invocation_id, number): (&str, u64),
    shown: Shown,
    response: &StepResponse,
) {
    recorder.trace_ai(|_, trace| {
        for call in &response.tool_calls {
            trace.tool_input(
                invocation_id,
                &call.id,
                entry("Arguments", cleaner.json(call.arguments.clone())),
            );
        }
        trace.model_output(invocation_id, number, shown, cleaner.answer(response));
    });
}

impl Middleware for AiContent {
    async fn handle(&self, step: PendingStep, next: Next) -> laravel::Result<StepResult> {
        let Some(recorder) = recorder() else {
            return next.run(step).await;
        };
        let cleaner = Cleaner::new();
        let invocation_id = step.invocation_id.clone();
        let number = step.number as u64;
        let mut shown = Shown::default();
        recorder.trace_ai(|_, trace| {
            shown = trace.shown(&invocation_id);
            read_input(&cleaner, &step, shown, trace);
        });
        let shown = Shown {
            messages: step.messages.len() + 1,
            instructions: true,
        };

        let result = next.run(step).await?;

        Ok(result.on_complete(move |response| {
            read_output(&recorder, &cleaner, (&invocation_id, number), shown, response);
        }))
    }
}
