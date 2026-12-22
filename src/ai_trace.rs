use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use laravel_http::context::Internals as _;
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::history::{AiKind, AiSpan, AiUsage};
use crate::recorder::{Recorder, current, milliseconds};

const UNFINISHED: &str = "The run did not finish";

#[derive(Default)]
struct Followed(Mutex<Option<Arc<Recorder>>>);

pub fn follow(recorder: &Arc<Recorder>) {
    if let Some(context) = laravel::context::Context::current() {
        *context
            .local::<Followed>()
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(recorder.clone());
    }
}

pub fn recorder() -> Option<Arc<Recorder>> {
    current().or_else(followed)
}

fn followed() -> Option<Arc<Recorder>> {
    laravel::context::Context::current()?
        .local::<Followed>()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

struct Mark {
    recorder: Arc<Recorder>,
    key: u64,
}

enum What {
    Prompt {
        agent: String,
        provider: String,
        model: String,
        tool: Option<u64>,
    },
    Step {
        number: u64,
        model: String,
        prompt: Option<u64>,
    },
    Tool {
        call_id: String,
        prompt: Option<u64>,
        error: Option<String>,
    },
}

struct Open {
    key: u64,
    started: Instant,
    exited: bool,
    entry: Option<usize>,
    what: What,
}

enum Parent {
    Entry(usize),
    Tool(u64),
}

struct Entry {
    span: AiSpan,
    parent: Option<Parent>,
}

struct Run {
    entry: usize,
    prompt: Option<u64>,
    answered: bool,
}

#[derive(Default)]
pub struct AiTrace {
    entries: Vec<Entry>,
    open: Vec<Open>,
    runs: HashMap<String, Run>,
    media: HashMap<String, Instant>,
}

pub struct Step {
    pub invocation_id: String,
    pub agent: String,
    pub number: u64,
    pub provider: String,
    pub model: String,
    pub usage: Option<AiUsage>,
    pub finish_reason: Option<String>,
    pub error: Option<String>,
}

pub struct Media {
    pub invocation_id: String,
    pub kind: AiKind,
    pub provider: String,
    pub model: String,
    pub usage: Option<AiUsage>,
    pub error: Option<String>,
}

fn span(kind: AiKind, name: String, provider: String, model: String, start_ms: f64) -> AiSpan {
    AiSpan {
        kind,
        name,
        provider,
        model,
        start_ms,
        duration_ms: None,
        parent: None,
        usage: None,
        finish_reason: None,
        error: None,
        failovers: Vec::new(),
        approvals: Vec::new(),
    }
}

fn short(agent: &str) -> String {
    agent.rsplit("::").next().unwrap_or(agent).to_owned()
}

fn since(started: Instant, now: Instant) -> f64 {
    milliseconds(now.saturating_duration_since(started))
}

impl AiTrace {
    fn push(&mut self, span: AiSpan, parent: Option<Parent>) -> usize {
        self.entries.push(Entry { span, parent });
        self.entries.len() - 1
    }

    fn unclaimed_prompt(&self, agent: &str) -> Option<usize> {
        self.open.iter().position(|open| {
            open.entry.is_none()
                && !open.exited
                && matches!(&open.what, What::Prompt { agent: name, .. } if name == agent)
        })
    }

    fn claim(&mut self, recorder: &Recorder, invocation_id: &str, agent: &str) -> usize {
        if let Some(run) = self.runs.get(invocation_id) {
            let (entry, prompt) = (run.entry, run.prompt);
            let running = self.open.iter().any(|open| Some(open.key) == prompt && !open.exited);
            if !running && let Some(position) = self.unclaimed_prompt(agent) {
                self.open[position].entry = Some(entry);
                let key = self.open[position].key;
                if let Some(run) = self.runs.get_mut(invocation_id) {
                    run.prompt = Some(key);
                }
                self.entries[entry].span.error = None;
            }
            return entry;
        }

        let position = self.unclaimed_prompt(agent);
        let (entry, prompt) = match position.map(|position| &self.open[position]) {
            Some(Open {
                key,
                started,
                what: What::Prompt {
                    provider, model, tool, ..
                },
                ..
            }) => {
                let (key, parent) = (*key, tool.map(Parent::Tool));
                let run = span(
                    AiKind::Agent,
                    short(agent),
                    provider.clone(),
                    model.clone(),
                    recorder.since_start(*started),
                );
                (self.push(run, parent), Some(key))
            }
            _ => {
                let run = span(
                    AiKind::Agent,
                    short(agent),
                    String::new(),
                    String::new(),
                    recorder.since_start(Instant::now()),
                );
                (self.push(run, None), None)
            }
        };
        if let Some(position) = position {
            self.open[position].entry = Some(entry);
        }
        self.runs.insert(
            invocation_id.to_owned(),
            Run {
                entry,
                prompt,
                answered: false,
            },
        );
        entry
    }

    pub fn step(&mut self, recorder: &Recorder, step: Step) {
        let now = Instant::now();
        let run = self.claim(recorder, &step.invocation_id, &step.agent);
        let prompt = self.runs.get(&step.invocation_id).and_then(|run| run.prompt);
        let position = self
            .open
            .iter()
            .enumerate()
            .filter_map(|(position, open)| match &open.what {
                What::Step {
                    number,
                    model,
                    prompt: parent,
                } if *number == step.number && open.entry.is_none() && !open.exited => {
                    Some((position, (*parent != prompt, *model != step.model)))
                }
                _ => None,
            })
            .min_by_key(|(_, rank)| *rank)
            .map(|(position, _)| position);
        let started = position.map(|position| self.open[position].started);

        let mut call = span(
            AiKind::Model,
            step.model.clone(),
            step.provider.clone(),
            step.model,
            recorder.since_start(started.unwrap_or(now)),
        );
        call.duration_ms = started.map(|started| since(started, now));
        call.usage = step.usage;
        call.finish_reason = step.finish_reason;
        call.error = step.error;
        let entry = self.push(call, Some(Parent::Entry(run)));
        if let Some(position) = position {
            self.open[position].entry = Some(entry);
        }
    }

    fn open_tool(&mut self, call_id: &str, prompt: Option<u64>) -> Option<usize> {
        self.open
            .iter()
            .enumerate()
            .filter_map(|(position, open)| match &open.what {
                What::Tool {
                    call_id: id,
                    prompt: parent,
                    ..
                } if id == call_id && open.entry.is_none() => Some((position, prompt.is_some() && *parent != prompt)),
                _ => None,
            })
            .min_by_key(|(_, rank)| *rank)
            .map(|(position, _)| position)
    }

    pub fn tool_failed(&mut self, invocation_id: &str, call_id: &str, message: String) {
        let prompt = self.runs.get(invocation_id).and_then(|run| run.prompt);
        if let Some(position) = self.open_tool(call_id, prompt)
            && let What::Tool { error, .. } = &mut self.open[position].what
        {
            *error = Some(message);
        }
    }

    pub fn tool_invoked(
        &mut self,
        recorder: &Recorder,
        invocation_id: &str,
        agent: &str,
        call_id: &str,
        name: String,
        successful: bool,
    ) {
        let now = Instant::now();
        let run = self.claim(recorder, invocation_id, agent);
        let prompt = self.runs.get(invocation_id).and_then(|run| run.prompt);
        let position = self.open_tool(call_id, prompt);
        let started = position.map(|position| self.open[position].started);

        let mut tool = span(
            AiKind::Tool,
            name,
            String::new(),
            String::new(),
            recorder.since_start(started.unwrap_or(now)),
        );
        tool.duration_ms = started.map(|started| since(started, now));
        if let Some(position) = position
            && let What::Tool { error, .. } = &mut self.open[position].what
        {
            tool.error = error.take();
        }
        if !successful && tool.error.is_none() {
            tool.error = Some("The tool failed".to_owned());
        }
        let entry = self.push(tool, Some(Parent::Entry(run)));
        if let Some(position) = position {
            self.open[position].entry = Some(entry);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the fields of one event")]
    pub fn prompted(
        &mut self,
        recorder: &Recorder,
        invocation_id: &str,
        agent: &str,
        provider: String,
        model: String,
        usage: Option<AiUsage>,
        stopped_by: String,
    ) {
        let now = Instant::now();
        let entry = self.claim(recorder, invocation_id, agent);
        if let Some(run) = self.runs.get_mut(invocation_id) {
            run.answered = true;
        }
        let ended = recorder.since_start(now);
        let run = &mut self.entries[entry].span;
        run.provider = provider;
        run.model = model;
        run.usage = usage;
        run.finish_reason = Some(stopped_by);
        run.error = None;
        run.duration_ms = Some((ended - run.start_ms).max(0.0));
    }

    pub fn failed_over(&mut self, recorder: &Recorder, invocation_id: &str, agent: &str, failover: String) {
        let entry = self.claim(recorder, invocation_id, agent);
        self.entries[entry].span.failovers.push(failover);
    }

    pub fn awaiting_approval(&mut self, recorder: &Recorder, invocation_id: &str, agent: &str, tools: Vec<String>) {
        let entry = self.claim(recorder, invocation_id, agent);
        self.entries[entry].span.approvals = tools;
    }

    pub fn media_started(&mut self, invocation_id: &str) {
        self.media.insert(invocation_id.to_owned(), Instant::now());
    }

    pub fn media_finished(&mut self, recorder: &Recorder, media: Media) {
        let now = Instant::now();
        let started = self.media.remove(&media.invocation_id);
        let name = match media.kind {
            AiKind::Embeddings => "Embeddings",
            AiKind::Classification => "Classification",
            AiKind::Image => "Image",
            AiKind::Audio => "Audio",
            AiKind::Transcription => "Transcription",
            AiKind::Agent | AiKind::Model | AiKind::Tool => return,
        };
        let mut entry = span(
            media.kind,
            name.to_owned(),
            media.provider,
            media.model,
            recorder.since_start(started.unwrap_or(now)),
        );
        entry.duration_ms = started.map(|started| since(started, now));
        entry.usage = media.usage;
        entry.error = media.error;
        self.push(entry, None);
    }

    fn opened(&mut self, key: u64, what: What) {
        self.open.push(Open {
            key,
            started: Instant::now(),
            exited: false,
            entry: None,
            what,
        });
    }

    fn running_tool(&self, key: u64) -> bool {
        self.open
            .iter()
            .any(|open| open.key == key && open.entry.is_none() && matches!(open.what, What::Tool { .. }))
    }

    fn exited(&mut self, recorder: &Recorder, key: u64) {
        let now = Instant::now();
        let Some(position) = self.open.iter().position(|open| open.key == key) else {
            return;
        };
        self.open[position].exited = true;
        let open = &self.open[position];
        let What::Prompt {
            agent,
            provider,
            model,
            tool,
        } = &open.what
        else {
            return;
        };

        let Some(entry) = open.entry else {
            let mut run = span(
                AiKind::Agent,
                short(agent),
                provider.clone(),
                model.clone(),
                recorder.since_start(open.started),
            );
            run.duration_ms = Some(since(open.started, now));
            run.error = Some(UNFINISHED.to_owned());
            let parent = tool.map(Parent::Tool);
            let entry = self.push(run, parent);
            self.open[position].entry = Some(entry);
            return;
        };

        let answered = self.runs.values().any(|run| run.entry == entry && run.answered);
        if answered {
            return;
        }
        let children = || {
            self.entries
                .iter()
                .filter(|child| matches!(child.parent, Some(Parent::Entry(parent)) if parent == entry))
        };
        let resumed_without_a_step =
            children().next().is_some() && children().all(|child| child.span.kind == AiKind::Tool);
        let cause = children().rev().find_map(|child| {
            (child.span.kind == AiKind::Model)
                .then(|| child.span.error.clone())
                .flatten()
        });
        let ended = recorder.since_start(now);
        let run = &mut self.entries[entry].span;
        run.duration_ms = Some((ended - run.start_ms).max(0.0));
        if !resumed_without_a_step {
            run.error = Some(cause.unwrap_or_else(|| UNFINISHED.to_owned()));
        }
    }

    pub fn finish(self) -> Vec<AiSpan> {
        let tools: HashMap<u64, usize> = self
            .open
            .iter()
            .filter_map(|open| Some((open.key, open.entry?)))
            .collect();

        self.entries
            .into_iter()
            .map(|Entry { mut span, parent }| {
                span.parent = match parent {
                    Some(Parent::Entry(index)) => Some(index),
                    Some(Parent::Tool(key)) => tools.get(&key).copied(),
                    None => None,
                };
                span
            })
            .collect()
    }
}

#[derive(Default)]
struct SpanFields(HashMap<&'static str, String>);

impl SpanFields {
    fn take(&mut self, name: &str) -> String {
        self.0.remove(name).unwrap_or_default()
    }
}

impl Visit for SpanFields {
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name(), value.to_string());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name(), format!("{value:?}"));
    }
}

pub fn span_opened<S: Subscriber + for<'lookup> LookupSpan<'lookup>>(
    attributes: &Attributes<'_>,
    id: &Id,
    context: &Context<'_, S>,
    scoped: Option<Arc<Recorder>>,
) {
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let name = attributes.metadata().name();
    if !matches!(name, "ai.prompt" | "ai.step" | "ai.tool") {
        return;
    }
    let Some(recorder) = crate::recorder::in_request().or(scoped).or_else(followed) else {
        return;
    };
    let Some(span) = context.span(id) else {
        return;
    };
    let ancestor = |wanted: &str| {
        span.scope()
            .skip(1)
            .filter(|ancestor| ancestor.name() == wanted)
            .find_map(|ancestor| ancestor.extensions().get::<Mark>().map(|mark| mark.key))
    };

    let mut fields = SpanFields::default();
    attributes.record(&mut fields);
    let what = match name {
        "ai.prompt" => What::Prompt {
            agent: fields.take("gen_ai.agent.name"),
            provider: fields.take("gen_ai.system"),
            model: fields.take("gen_ai.request.model"),
            tool: ancestor("ai.tool"),
        },
        "ai.step" => What::Step {
            number: fields.take("step").parse().unwrap_or_default(),
            model: fields.take("gen_ai.request.model"),
            prompt: ancestor("ai.prompt"),
        },
        _ => What::Tool {
            call_id: fields.take("gen_ai.tool.call.id"),
            prompt: ancestor("ai.prompt"),
            error: None,
        },
    };
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    recorder.trace_ai(|_, trace| {
        let mut what = what;
        if let What::Prompt { tool, .. } = &mut what {
            *tool = tool.filter(|key| trace.running_tool(*key));
        }
        trace.opened(key, what);
    });
    span.extensions_mut().insert(Mark { recorder, key });
}

pub fn span_exited<S: Subscriber + for<'lookup> LookupSpan<'lookup>>(id: &Id, context: &Context<'_, S>) {
    let Some(span) = context.span(id) else {
        return;
    };
    let mark = span
        .extensions()
        .get::<Mark>()
        .map(|mark| (mark.recorder.clone(), mark.key));
    if let Some((recorder, key)) = mark {
        recorder.trace_ai(|recorder, trace| trace.exited(recorder, key));
    }
}
