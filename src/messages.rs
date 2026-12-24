use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Span, Subscriber};
use tracing_subscriber::Registry;
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::{LookupSpan, SpanRef};

use crate::history::{Activity, ActivityKind, History, Message, RecordKind, RequestRecord};
use crate::recorder::{Recorder, in_request, milliseconds};
use crate::trace::Frame;

const TRANSPORT_TARGETS: [&str; 8] = ["sqlx", "hyper", "reqwest", "h2", "rustls", "tower", "mio", "tokio"];

#[derive(Default)]
pub struct MessagesLayer {
    history: Option<Arc<History>>,
    inactive: bool,
    view_exclude: Vec<String>,
}

impl MessagesLayer {
    pub fn new(history: Arc<History>) -> Self {
        Self {
            history: Some(history),
            inactive: false,
            view_exclude: Vec::new(),
        }
    }

    pub fn excluding_views(mut self, prefixes: &[String]) -> Self {
        self.view_exclude = prefixes
            .iter()
            .map(|prefix| prefix.trim().to_owned())
            .filter(|prefix| !prefix.is_empty())
            .collect();
        self
    }

    pub fn inactive_until_enabled(mut self) -> Self {
        self.inactive = true;
        self
    }

    fn open_recording<S: Subscriber + for<'lookup> LookupSpan<'lookup>>(
        &self,
        attributes: &Attributes<'_>,
        id: &Id,
        context: &Context<'_, S>,
    ) {
        let Some(history) = &self.history else {
            return;
        };
        let metadata = attributes.metadata();
        let kind = match (metadata.target(), metadata.name()) {
            ("laravel::console", "command") => RecordKind::Command,
            ("laravel::queue", "job") => RecordKind::Job,
            _ => return,
        };
        if in_request().is_some() {
            return;
        }

        let mut fields = Fields::default();
        attributes.record(&mut fields);
        let (method, name_field) = match kind {
            RecordKind::Command => ("CLI", "command"),
            _ => ("JOB", "job"),
        };
        let name = fields.take(name_field).unwrap_or_default();
        if name.starts_with("debugbar:") {
            return;
        }

        let mut record = RequestRecord::new(history.next_id(), kind, method, name);
        record.details = fields
            .rest
            .into_iter()
            .filter(|(field, _)| !field.contains('.'))
            .collect();

        if let Some(span) = context.span(id) {
            let recorder = Arc::new(Recorder::with_active(!self.inactive));
            #[cfg(feature = "ai")]
            crate::ai_trace::follow(&recorder);
            span.extensions_mut().insert(SpanRecording {
                app: laravel::context::Context::current(),
                recorder,
                record,
                failed: false,
            });
        }
    }
}

struct SendStarted(Instant);

struct SpanRecording {
    app: Option<laravel::context::Context>,
    recorder: Arc<Recorder>,
    record: RequestRecord,
    failed: bool,
}

impl<S: Subscriber + for<'lookup> LookupSpan<'lookup>> Layer<S> for MessagesLayer {
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let metadata = attributes.metadata();
        if matches!(
            (metadata.target(), metadata.name()),
            ("laravel::mail", "mail") | ("laravel::sms", "sms")
        ) {
            mark_send(attributes, id, &context);
            return;
        }
        #[cfg(feature = "ai")]
        if metadata.target().starts_with("laravel::ai") {
            crate::ai_trace::span_opened(attributes, id, &context, span_scope_recorder(id, &context));
            return;
        }

        self.open_recording(attributes, id, &context);
    }

    #[cfg(feature = "ai")]
    fn on_exit(&self, id: &Id, context: Context<'_, S>) {
        crate::ai_trace::span_exited(id, &context);
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        let Some(span) = context.span(id) else {
            return;
        };
        let mut extensions = span.extensions_mut();
        let Some(recording) = extensions.get_mut::<SpanRecording>() else {
            return;
        };

        let mut fields = Fields::default();
        values.record(&mut fields);
        if let Some(code) = fields.take("process.exit.code").and_then(|code| code.parse().ok()) {
            recording.record.status = code;
        }
        if fields
            .take("otel.status_code")
            .is_some_and(|status| status.eq_ignore_ascii_case("error"))
        {
            recording.failed = true;
        }
    }

    fn on_close(&self, id: Id, context: Context<'_, S>) {
        #[cfg(feature = "ai")]
        crate::ai_trace::span_closed(&id, &context);
        let (Some(history), Some(span)) = (&self.history, context.span(&id)) else {
            return;
        };
        let Some(SpanRecording {
            app,
            recorder,
            mut record,
            failed,
        }) = span.extensions_mut().remove::<SpanRecording>()
        else {
            return;
        };

        if !recorder.is_active() {
            return;
        }
        record.duration_ms = milliseconds(recorder.elapsed());
        if failed && record.status == 0 {
            record.status = 1;
        }
        record.ai = recorder.take_ai();
        crate::history::store_soon(app, history.clone(), record, recorder.take());
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        if is_noise(event) {
            return;
        }
        let trace = if event.metadata().target() == "laravel::errors" {
            crate::trace::take_reported()
        } else {
            Vec::new()
        };

        let Some(recorder) = in_request().or_else(|| context.event_scope(event).and_then(recorder_in)) else {
            return;
        };
        let at = Instant::now();
        let send_started = context.event_scope(event).and_then(|mut scope| {
            scope.find_map(|span| span.extensions().get::<SendStarted>().map(|started| started.0))
        });

        let mut fields = Fields::default();
        event.record(&mut fields);
        let target = event.metadata().target();
        if target == "laravel::view" {
            let view = fields.value("view").unwrap_or_default().to_owned();
            if self.view_exclude.iter().any(|prefix| view.starts_with(prefix.as_str())) {
                return;
            }
            if let Some(file) = view_file(&view) {
                fields.rest.push(("file".to_owned(), file));
            }
        }

        let sent = matches!(
            (target, fields.message.as_str()),
            ("laravel::mail", "Mail sent") | ("laravel::sms", "SMS sent")
        );

        recorder.collect(|recorder, collected| {
            let at_ms = recorder.since_start(at);
            let sending_ms = send_started
                .filter(|_| sent)
                .map(|started| milliseconds(at.saturating_duration_since(started)));

            match ActivityKind::of_line(target, &fields.message) {
                Some(kind) => collected
                    .activity
                    .push(fields.into_activity(kind, at_ms, sending_ms, trace)),
                None => collected.messages.push(fields.into_message(event.metadata(), at_ms)),
            }
        });
    }
}

fn mark_send<S: Subscriber + for<'lookup> LookupSpan<'lookup>>(
    attributes: &Attributes<'_>,
    id: &Id,
    context: &Context<'_, S>,
) {
    let mut fields = Fields::default();
    attributes.record(&mut fields);
    if matches!(fields.value("otel.name"), Some("mail.send" | "sms.send"))
        && let Some(span) = context.span(id)
    {
        span.extensions_mut().insert(SendStarted(Instant::now()));
    }
}

fn recorder_in<'a, S: LookupSpan<'a> + 'a>(scope: impl IntoIterator<Item = SpanRef<'a, S>>) -> Option<Arc<Recorder>> {
    scope.into_iter().find_map(|span| {
        span.extensions()
            .get::<SpanRecording>()
            .map(|recording| recording.recorder.clone())
    })
}

#[cfg(feature = "ai")]
fn span_scope_recorder<S: Subscriber + for<'lookup> LookupSpan<'lookup>>(
    id: &Id,
    context: &Context<'_, S>,
) -> Option<Arc<Recorder>> {
    recorder_in(context.span(id)?.scope())
}

pub fn span_recorder() -> Option<Arc<Recorder>> {
    let id = Span::current().id()?;

    tracing::dispatcher::get_default(|dispatch| {
        let registry = dispatch.downcast_ref::<Registry>()?;
        let span = registry.span(&id)?;

        recorder_in(span.scope())
    })
}

fn view_file(view: &str) -> Option<String> {
    let root = std::env::current_dir().ok()?;
    let name = view.replace('.', "/");

    ["html", "jinja", "j2"].into_iter().find_map(|extension| {
        let file = format!("resources/views/{name}.{extension}");
        root.join(&file).exists().then_some(file)
    })
}

fn event_location(metadata: &tracing::Metadata<'_>) -> Option<String> {
    let file = metadata.file()?;
    let file = std::env::current_dir()
        .ok()
        .and_then(|root| file.strip_prefix(&format!("{}/", root.display())).map(str::to_owned))
        .unwrap_or_else(|| file.to_owned());

    Some(match metadata.line() {
        Some(line) => format!("{}:{line}", crate::queries::short_path(&file)),
        None => crate::queries::short_path(&file),
    })
}

fn is_noise(event: &Event<'_>) -> bool {
    let target = event.metadata().target();

    *event.metadata().level() == Level::TRACE
        || TRANSPORT_TARGETS
            .iter()
            .any(|transport| target == *transport || target.starts_with(&format!("{transport}::")))
        || target.starts_with("hyper_util")
}

#[derive(Default)]
struct Fields {
    message: String,
    rest: Vec<(String, String)>,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.store(field, value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.store(field, format!("{value:?}"));
    }
}

impl Fields {
    fn value(&self, name: &str) -> Option<&str> {
        self.rest
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    fn take(&mut self, name: &str) -> Option<String> {
        let position = self.rest.iter().position(|(field, _)| field == name)?;
        Some(self.rest.remove(position).1)
    }

    fn into_activity(self, kind: ActivityKind, at_ms: f64, sending_ms: Option<f64>, trace: Vec<Frame>) -> Activity {
        Activity {
            kind,
            duration_ms: self.duration_ms().or(sending_ms),
            code: (kind == ActivityKind::Exceptions)
                .then(|| self.value("location").and_then(crate::api::snippet))
                .flatten(),
            message: self.message,
            fields: self.rest,
            at_ms,
            trace,
            value: None,
        }
    }

    fn into_message(self, metadata: &tracing::Metadata<'_>, at_ms: f64) -> Message {
        Message {
            level: metadata.level().to_string(),
            target: metadata.target().to_owned(),
            message: self.message,
            fields: self.rest,
            at_ms,
            location: event_location(metadata),
            value: None,
        }
    }

    fn duration_ms(&self) -> Option<f64> {
        self.rest
            .iter()
            .find(|(name, _)| name == "duration_ms")
            .and_then(|(_, value)| value.parse().ok())
    }

    fn store(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
        } else {
            self.rest.push((field.name().to_owned(), value));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tracing_subscriber::layer::SubscriberExt;

    use super::MessagesLayer;
    use crate::history::ActivityKind;
    use crate::recorder::{Collected, Recorder};
    use crate::trace::Frame;

    async fn record_events(layer: MessagesLayer, events: impl std::future::Future<Output = ()>) -> Collected {
        let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));
        let recorder = Arc::new(Recorder::with_active(true));
        recorder.clone().scope(events).await;

        recorder.take()
    }

    #[tokio::test]
    async fn a_log_event_inside_a_request_is_recorded_with_its_level_message_and_fields() {
        let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::default()));
        let recorder = Arc::new(Recorder::with_active(true));

        recorder
            .clone()
            .scope(async { tracing::warn!(user = 7, "page rendered") })
            .await;
        tracing::warn!("outside any request");

        let messages = recorder.take().messages;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].level, "WARN");
        assert_eq!(messages[0].message, "page rendered");
        assert_eq!(messages[0].fields, [("user".to_owned(), "7".to_owned())]);
    }

    #[tokio::test]
    async fn framework_lines_become_activity_of_their_kind_and_sqlx_lines_are_dropped() {
        let collected = record_events(MessagesLayer::default(), async {
            tracing::debug!(target: "laravel::cache", store = "redis", key = "user:7", duration_ms = 1.5, "Cache hit");
            tracing::debug!(target: "laravel::view", view = "app", duration_ms = 0.25, "View rendered");
            tracing::debug!(target: "laravel::mail", mailer = "log", "Mail sent");
            tracing::debug!(target: "sqlx::query", "select 1");
            tracing::debug!(target: "hyper_util::client::legacy::pool", "reuse idle connection");
            tracing::trace!(target: "app::orders", "too fine-grained");
        })
        .await;

        let kinds: Vec<_> = collected.activity.iter().map(|activity| activity.kind).collect();
        assert_eq!(kinds, [ActivityKind::Cache, ActivityKind::Views, ActivityKind::Mail]);
        assert_eq!(collected.activity[0].message, "Cache hit");
        assert_eq!(collected.activity[0].duration_ms, Some(1.5));
        assert!(
            collected.activity[0]
                .fields
                .contains(&("key".to_owned(), "user:7".to_owned()))
        );
        assert_eq!(collected.activity[2].duration_ms, None);
        assert!(collected.messages.is_empty());
    }

    async fn mail_line_inside_a_span_named(name: &'static str) -> Collected {
        record_events(MessagesLayer::default(), async move {
            let span = tracing::debug_span!(target: "laravel::mail", "mail", otel.name = name);
            span.in_scope(|| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                tracing::debug!(target: "laravel::mail", mailer = "log", "Mail sent");
            });
        })
        .await
    }

    #[tokio::test]
    async fn a_sent_line_takes_its_duration_from_the_send_span() {
        let collected = mail_line_inside_a_span_named("mail.send").await;

        assert!(
            collected.activity[0]
                .duration_ms
                .is_some_and(|duration| duration >= 20.0)
        );
    }

    #[tokio::test]
    async fn a_sent_line_has_no_duration_inside_another_span() {
        let collected = mail_line_inside_a_span_named("mail.render").await;

        assert_eq!(collected.activity[0].duration_ms, None);
    }

    #[tokio::test]
    async fn a_reported_error_keeps_the_frames_its_reporter_resolved() {
        let frame = Frame {
            function: "app::orders::show".to_owned(),
            location: "src/orders.rs:12".to_owned(),
        };

        let activity = record_events(MessagesLayer::default(), async {
            crate::trace::remember(vec![frame.clone()]);
            tracing::error!(target: "laravel::errors", "Order not found");
            tracing::error!(target: "laravel::errors", "Order gone");
        })
        .await
        .activity;

        assert_eq!(activity[0].trace, [frame]);
        assert!(activity[1].trace.is_empty());
    }

    #[tokio::test]
    async fn a_reported_error_becomes_an_exception() {
        let activity = record_events(MessagesLayer::default(), async {
            tracing::error!(target: "laravel::errors", r#type = "app::OrderMissing", location = "src/orders.rs:12", "Order not found");
        })
        .await
        .activity;

        assert_eq!(activity[0].kind, ActivityKind::Exceptions);
        assert_eq!(activity[0].message, "Order not found");
        assert!(
            activity[0]
                .fields
                .contains(&("location".to_owned(), "src/orders.rs:12".to_owned()))
        );
    }

    fn layer_with_history() -> (Arc<crate::history::History>, MessagesLayer) {
        let history = Arc::new(crate::history::History::new(
            crate::storage::MemoryStorage::default(),
            10,
            100,
        ));
        (history.clone(), MessagesLayer::new(history))
    }

    #[tokio::test]
    async fn a_command_span_is_stored_as_a_command_record_with_its_exit_code_and_messages() {
        let (history, layer) = layer_with_history();
        let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));

        {
            let span = tracing::info_span!(
                target: "laravel::console",
                "command",
                command = "orders:sync",
                process.exit.code = tracing::field::Empty
            );
            let _entered = span.enter();
            tracing::info!("Synced 3 orders");
            crate::recorder::record(|_, collected| {
                collected.measures.push(crate::history::Measure {
                    label: "sync".to_owned(),
                    start_ms: 0.0,
                    duration_ms: 1.0,
                    params: Vec::new(),
                })
            });
            span.record("process.exit.code", 2);
        }

        let record = history.latest().await.unwrap().unwrap();
        assert_eq!(record.kind, crate::history::RecordKind::Command);
        assert_eq!(record.method, "CLI");
        assert_eq!(record.uri, "orders:sync");
        assert_eq!(record.status, 2);
        assert_eq!(record.messages[0].message, "Synced 3 orders");
        assert_eq!(record.measures[0].label, "sync");
    }

    #[tokio::test]
    async fn a_failed_job_span_is_stored_as_a_failed_job_with_its_queue_details() {
        let (history, layer) = layer_with_history();
        let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));

        {
            let span = tracing::info_span!(
                target: "laravel::queue",
                "job",
                id = "abc",
                job = "app::jobs::SendInvoice",
                queue = "default",
                otel.status_code = tracing::field::Empty
            );
            let _entered = span.enter();
            span.record("otel.status_code", "ERROR");
        }

        let record = history.latest().await.unwrap().unwrap();
        assert_eq!(record.kind, crate::history::RecordKind::Job);
        assert_eq!(record.uri, "app::jobs::SendInvoice");
        assert_eq!(record.status, 1);
        assert!(record.details.contains(&("queue".to_owned(), "default".to_owned())));
    }

    #[tokio::test]
    async fn the_debugbar_commands_and_other_spans_are_not_recorded() {
        let (history, layer) = layer_with_history();
        let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));

        tracing::info_span!(target: "laravel::console", "command", command = "debugbar:find").in_scope(|| {});
        tracing::info_span!("command", command = "orders:sync").in_scope(|| {});

        assert!(history.latest().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn excluded_views_are_not_recorded() {
        let layer = MessagesLayer::default().excluding_views(&["vendor.".to_owned()]);

        let activity = record_events(layer, async {
            tracing::debug!(target: "laravel::view", view = "vendor.mail", duration_ms = 1.0, "View rendered");
            tracing::debug!(target: "laravel::view", view = "welcome", duration_ms = 1.0, "View rendered");
        })
        .await
        .activity;

        assert_eq!(activity.len(), 1);
        assert!(activity[0].fields.contains(&("view".to_owned(), "welcome".to_owned())));
    }
}
