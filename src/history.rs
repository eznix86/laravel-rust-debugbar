use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::FutureExt as _;
use laravel::context::Context;
use laravel_http::context::Internals as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::recorder::Collected;
use crate::storage::Storage;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Query {
    pub sql: String,
    pub bindings: Vec<String>,
    pub bindings_hidden: bool,
    pub origin: Option<String>,
    #[serde(default)]
    pub backtrace: Vec<String>,
    pub explainable: bool,
    #[serde(default)]
    pub runnable: bool,
    pub connection: String,
    pub location: String,
    pub start_ms: f64,
    pub duration_ms: f64,
    pub duplicate: bool,
    pub slow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub level: String,
    pub target: String,
    pub message: String,
    pub fields: Vec<(String, String)>,
    pub at_ms: f64,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityKind {
    Cache,
    Redis,
    Mail,
    Views,
    Http,
    Exceptions,
    Notification,
    Broadcast,
}

impl ActivityKind {
    fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|kind| kind.as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    pub(crate) fn of_line(target: &str, message: &str) -> Option<Self> {
        match (target, message) {
            ("laravel::sms", "SMS sent") => Some(Self::Notification),
            ("laravel::broadcast", "Broadcasting event") => Some(Self::Broadcast),
            _ => Self::of_target(target),
        }
    }

    pub fn of_target(target: &str) -> Option<Self> {
        match target {
            "laravel::cache" => Some(Self::Cache),
            "laravel::redis" => Some(Self::Redis),
            "laravel::mail" => Some(Self::Mail),
            "laravel::view" => Some(Self::Views),
            "laravel::http::client" => Some(Self::Http),
            "laravel::errors" => Some(Self::Exceptions),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Activity {
    pub kind: ActivityKind,
    pub message: String,
    pub fields: Vec<(String, String)>,
    pub at_ms: f64,
    pub duration_ms: Option<f64>,
    #[serde(default)]
    pub code: Option<CodeSnippet>,
    #[serde(default)]
    pub trace: Vec<crate::trace::Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeSnippet {
    pub file: String,
    pub line: usize,
    pub start_line: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiKind {
    Agent,
    Model,
    Tool,
    Embeddings,
    Classification,
    Image,
    Audio,
    Transcription,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiEntry {
    pub label: String,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiPayload {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub earlier: usize,
    pub input: Vec<AiEntry>,
    pub output: Vec<AiEntry>,
}

fn is_zero(number: &usize) -> bool {
    *number == 0
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_hits: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_misses: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub questions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSpan {
    pub kind: AiKind,
    pub name: String,
    pub provider: String,
    pub model: String,
    pub start_ms: f64,
    pub duration_ms: Option<f64>,
    #[serde(default)]
    pub parent: Option<usize>,
    #[serde(default)]
    pub usage: Option<AiUsage>,
    #[serde(default)]
    pub finish_reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub failovers: Vec<String>,
    #[serde(default)]
    pub approvals: Vec<String>,
    #[serde(default)]
    pub details: Option<AiDetails>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<AiPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomTab {
    pub name: String,
    pub entries: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measure {
    pub label: String,
    pub start_ms: f64,
    pub duration_ms: f64,
    #[serde(default)]
    pub params: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phase {
    pub kind: PhaseKind,
    pub detail: String,
    pub start_ms: f64,
    pub duration_ms: f64,
    #[serde(default)]
    pub includes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhaseKind {
    Middleware,
    Handler,
}

impl Phase {
    pub fn around_handler(
        handler: Option<&str>,
        middleware: &[String],
        marker: &str,
        marks: Option<(f64, f64)>,
        total_ms: f64,
    ) -> Vec<Self> {
        let phase = |kind, detail: &str, start_ms: f64, end_ms: f64, includes: &[String]| Self {
            kind,
            detail: detail.to_owned(),
            start_ms,
            duration_ms: (end_ms - start_ms).max(0.0),
            includes: includes.to_vec(),
        };
        let marked = middleware.iter().position(|name| name == marker);
        let Some((started, ended)) = marks else {
            return match (handler, marked) {
                (Some(handler), None) => vec![phase(PhaseKind::Handler, handler, 0.0, total_ms, middleware)],
                _ => vec![phase(PhaseKind::Middleware, "before", 0.0, total_ms, &[])],
            };
        };
        let ended = ended.min(total_ms).max(started);
        let inside = marked.map_or(middleware, |position| &middleware[position + 1..]);

        vec![
            phase(PhaseKind::Middleware, "before", 0.0, started, &[]),
            phase(PhaseKind::Handler, handler.unwrap_or_default(), started, ended, inside),
            phase(PhaseKind::Middleware, "after", ended, total_ms, &[]),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordKind {
    Request,
    Command,
    Job,
}

impl RecordKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Command => "command",
            Self::Job => "job",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "request" => Some(Self::Request),
            "command" => Some(Self::Command),
            "job" => Some(Self::Job),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestRecord {
    pub id: u64,
    pub kind: RecordKind,
    pub time_ms: u64,
    pub method: String,
    pub uri: String,
    pub status: u16,
    pub duration_ms: f64,
    pub ip: Option<String>,
    pub details: Vec<(String, String)>,
    pub route: Option<String>,
    #[serde(default)]
    pub handler: Option<String>,
    #[serde(default)]
    pub handler_location: Option<String>,
    #[serde(default)]
    pub middleware: Vec<String>,
    pub request_headers: Vec<(String, String)>,
    pub response_headers: Vec<(String, String)>,
    pub inertia_component: Option<String>,
    pub inertia_props: Option<Value>,
    #[serde(default)]
    pub inertia_page_file: Option<String>,
    #[serde(default)]
    pub request_body: Option<Value>,
    #[serde(default)]
    pub cookies: Vec<(String, String)>,
    #[serde(default)]
    pub session: Option<Value>,
    #[serde(default)]
    pub user: Option<Value>,
    #[serde(default)]
    pub environment: Option<Value>,
    #[serde(default)]
    pub memory_peak_bytes: Option<u64>,
    #[serde(default)]
    pub memory_request_peak_bytes: Option<u64>,
    pub queries: Vec<Query>,
    #[serde(default)]
    pub queries_excluded: usize,
    pub messages: Vec<Message>,
    pub activity: Vec<Activity>,
    pub measures: Vec<Measure>,
    #[serde(default)]
    pub custom: Vec<CustomTab>,
    #[serde(default)]
    pub ai: Vec<AiSpan>,
    #[serde(default)]
    pub phases: Vec<Phase>,
}

impl RequestRecord {
    fn forget(&mut self, collector: &str) {
        match collector {
            "queries" => {
                self.queries_excluded += self.queries.len();
                self.queries.clear();
            }
            "messages" => self.messages.clear(),
            "timeline" => {
                self.measures.clear();
                self.phases.clear();
            }
            "headers" => {
                self.request_headers.clear();
                self.response_headers.clear();
            }
            "cookies" => self.cookies.clear(),
            "session" => self.session = None,
            "user" => self.user = None,
            "body" => self.request_body = None,
            "environment" => self.environment = None,
            "memory" => {
                self.memory_peak_bytes = None;
                self.memory_request_peak_bytes = None;
            }
            "route" => self.forget_route(),
            "inertia" => {
                self.inertia_component = None;
                self.inertia_props = None;
                self.inertia_page_file = None;
            }
            "ai" => self.ai.clear(),
            activity => self.activity.retain(|entry| entry.kind.name() != activity),
        }
    }

    fn forget_route(&mut self) {
        self.route = None;
        self.handler = None;
        self.handler_location = None;
        self.middleware.clear();
        for phase in &mut self.phases {
            if phase.kind == PhaseKind::Handler {
                phase.detail.clear();
                phase.includes.clear();
            }
        }
    }

    pub fn new(id: u64, kind: RecordKind, method: impl Into<String>, uri: impl Into<String>) -> Self {
        Self {
            id,
            kind,
            time_ms: now_ms(),
            method: method.into(),
            uri: uri.into(),
            status: 0,
            duration_ms: 0.0,
            ip: None,
            details: Vec::new(),
            route: None,
            handler: None,
            handler_location: None,
            middleware: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            inertia_component: None,
            inertia_props: None,
            inertia_page_file: None,
            request_body: None,
            cookies: Vec::new(),
            session: None,
            user: None,
            environment: None,
            memory_peak_bytes: None,
            memory_request_peak_bytes: None,
            queries: Vec::new(),
            queries_excluded: 0,
            messages: Vec::new(),
            activity: Vec::new(),
            measures: Vec::new(),
            custom: Vec::new(),
            ai: Vec::new(),
            phases: Vec::new(),
        }
    }

    pub fn summary(&self) -> RequestSummary {
        RequestSummary {
            id: self.id,
            kind: self.kind,
            time_ms: self.time_ms,
            method: self.method.clone(),
            uri: self.uri.clone(),
            status: self.status,
            duration_ms: self.duration_ms,
            ip: self.ip.clone(),
            queries: self.queries.len(),
            messages: self.messages.len(),
            duplicates: self.queries.iter().filter(|query| query.duplicate).count(),
            exceptions: self
                .activity
                .iter()
                .filter(|activity| activity.kind == ActivityKind::Exceptions)
                .count(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestSummary {
    pub id: u64,
    pub kind: RecordKind,
    pub time_ms: u64,
    pub method: String,
    pub uri: String,
    pub status: u16,
    pub duration_ms: f64,
    pub ip: Option<String>,
    pub queries: usize,
    pub messages: usize,
    #[serde(default)]
    pub duplicates: usize,
    pub exceptions: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub method: Option<String>,
    pub uri: Option<String>,
    pub ip: Option<String>,
    pub kind: Option<RecordKind>,
    pub offset: usize,
    pub limit: Option<usize>,
}

impl Filter {
    fn matches(&self, summary: &RequestSummary) -> bool {
        self.method
            .as_ref()
            .is_none_or(|method| method.eq_ignore_ascii_case(&summary.method))
            && self.uri.as_ref().is_none_or(|pattern| wildcard(pattern, &summary.uri))
            && self.ip.as_ref().is_none_or(|ip| summary.ip.as_ref() == Some(ip))
            && self.kind.is_none_or(|kind| kind == summary.kind)
    }
}

pub struct History {
    storage: Box<dyn Storage>,
    capacity: usize,
    max_age: Option<std::time::Duration>,
    slow_query_ms: f64,
    only_slow_queries: bool,
    disabled_collectors: Vec<String>,
    last_id: AtomicU64,
}

impl History {
    pub fn new(storage: impl Storage + 'static, capacity: usize, slow_query_ms: u64) -> Self {
        Self {
            storage: Box::new(storage),
            capacity: capacity.max(1),
            max_age: None,
            slow_query_ms: slow_query_ms as f64,
            only_slow_queries: false,
            disabled_collectors: Vec::new(),
            last_id: AtomicU64::new(0),
        }
    }

    pub fn disabled_collectors(mut self, collectors: &[String]) -> Self {
        self.disabled_collectors = collectors
            .iter()
            .map(|collector| collector.trim().to_lowercase())
            .collect();
        self
    }

    fn strip(&self, record: &mut RequestRecord) {
        for collector in &self.disabled_collectors {
            record.forget(collector);
        }
    }

    pub fn max_age_hours(mut self, hours: u64) -> Self {
        self.max_age = (hours > 0).then(|| std::time::Duration::from_secs(hours * 3600));
        self
    }

    fn oldest_kept_id(&self) -> u64 {
        self.max_age
            .and_then(|age| SystemTime::now().checked_sub(age))
            .and_then(|cutoff| cutoff.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_micros() as u64)
    }

    pub fn only_slow_queries(mut self, only: bool) -> Self {
        self.only_slow_queries = only;
        self
    }

    pub fn next_id(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_micros() as u64);
        let previous = self.last_id.fetch_max(now, Ordering::Relaxed);

        if previous >= now {
            self.last_id.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            now
        }
    }

    pub async fn store(&self, mut record: RequestRecord, collected: Collected) -> laravel::Result<RequestRecord> {
        let recorded = collected.queries.len();
        record.queries = self.flag(collected.queries);
        record.queries_excluded = collected.queries_excluded + recorded - record.queries.len();
        record.messages = collected.messages;
        record.activity = collected.activity;
        record.measures = collected.measures;
        record.custom = collected.custom;
        record.session = record.session.take().or(collected.session);
        record.user = record.user.take().or(collected.user);
        for collector in crate::api::collectors() {
            if let Some(entry) = collector.collect(&record) {
                crate::api::push_custom(&mut record.custom, collector.name(), entry);
            }
        }

        self.strip(&mut record);
        self.storage.save(&record).await?;
        self.storage.prune(self.capacity, self.oldest_kept_id()).await?;

        Ok(record)
    }

    pub async fn find(&self, id: u64) -> laravel::Result<Option<RequestRecord>> {
        Ok(self.storage.find(id).await?)
    }

    pub async fn latest(&self) -> laravel::Result<Option<RequestRecord>> {
        match self.storage.summaries().await?.first() {
            Some(summary) => self.find(summary.id).await,
            None => Ok(None),
        }
    }

    pub async fn summaries(&self, filter: &Filter) -> laravel::Result<Vec<RequestSummary>> {
        Ok(self
            .storage
            .summaries()
            .await?
            .into_iter()
            .filter(|summary| filter.matches(summary))
            .skip(filter.offset)
            .take(filter.limit.unwrap_or(usize::MAX))
            .collect())
    }

    pub async fn clear(&self) -> laravel::Result<()> {
        Ok(self.storage.clear().await?)
    }

    pub fn annotations(&self) -> Option<&dyn crate::annotations::AnnotationStore> {
        self.storage.annotation_store()
    }

    fn flag(&self, mut queries: Vec<Query>) -> Vec<Query> {
        let mut seen: HashMap<(String, Vec<String>), usize> = HashMap::new();

        for query in &queries {
            *seen.entry((query.sql.clone(), query.bindings.clone())).or_default() += 1;
        }

        for query in &mut queries {
            query.duplicate = !query.bindings_hidden && seen[&(query.sql.clone(), query.bindings.clone())] > 1;
            query.slow = query.duration_ms >= self.slow_query_ms;
        }

        if self.only_slow_queries {
            queries.retain(|query| query.slow);
        }

        queries
    }
}

pub fn store_soon(app: Option<Context>, history: Arc<History>, record: RequestRecord, collected: Collected) {
    let mut storing = Box::pin(async move { history.store(record, collected).await.map(drop) });
    let Some(app) = app else {
        match (&mut storing).now_or_never() {
            Some(Err(error)) => warn_unstored(&error),
            Some(Ok(())) => {}
            None => tracing::warn!(
                target: "laravel_rust_debugbar",
                "The debugbar couldn't store a record outside the application"
            ),
        }
        return;
    };

    app.sync_scope(|| match (&mut storing).now_or_never() {
        Some(Err(error)) => warn_unstored(&error),
        Some(Ok(())) => {}
        None => {
            let later = laravel::task::background(async move {
                if let Err(error) = storing.await {
                    warn_unstored(&error);
                }
                Ok(())
            });
            if let Err(error) = later {
                warn_unstored(&error);
            }
        }
    });
}

pub fn warn_unstored(error: &laravel::Error) {
    tracing::warn!(target: "laravel_rust_debugbar", %error, "The debugbar couldn't store a record");
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

pub fn wildcard(pattern: &str, value: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = value.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();

    if parts.is_empty() {
        return rest.is_empty();
    }

    for (index, part) in parts.iter().enumerate() {
        if index == parts.len() - 1 {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(position) => rest = &rest[position + part.len()..],
            None => return false,
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{History, RecordKind, RequestRecord, RequestSummary, wildcard};
    use crate::recorder::Collected;
    use crate::storage::{MemoryStorage, Storage};

    async fn storage_with_an_old_record() -> std::sync::Arc<MemoryStorage> {
        let storage = std::sync::Arc::new(MemoryStorage::default());
        storage
            .save(&RequestRecord::new(1, RecordKind::Request, "GET", "/old"))
            .await
            .unwrap();

        storage
    }

    async fn store_new_record(history: &History) {
        history
            .store(
                RequestRecord::new(history.next_id(), RecordKind::Request, "GET", "/new"),
                Collected::default(),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn records_are_kept_when_the_history_has_no_age_limit() {
        let storage = storage_with_an_old_record().await;
        let history = History::new(storage.clone(), 50, 100).max_age_hours(0);

        store_new_record(&history).await;

        assert!(storage.find(1).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn records_older_than_the_history_hours_are_dropped_on_the_next_store() {
        let storage = storage_with_an_old_record().await;
        let history = History::new(storage.clone(), 50, 100).max_age_hours(24);

        store_new_record(&history).await;

        assert!(storage.find(1).await.unwrap().is_none());
        let uris: Vec<_> = storage
            .summaries()
            .await
            .unwrap()
            .into_iter()
            .map(|summary| summary.uri)
            .collect();
        assert_eq!(uris, ["/new"]);
    }

    #[test]
    fn a_uri_pattern_matches_with_stars_as_wildcards() {
        assert!(wildcard("/users/*", "/users/42"));
        assert!(wildcard("/users/*/posts", "/users/42/posts"));
        assert!(wildcard("*", "/anything"));
        assert!(wildcard("/pings", "/pings"));
        assert!(!wildcard("/pings", "/pings/1"));
        assert!(!wildcard("/users/*/posts", "/users/42/comments"));
    }

    #[test]
    fn a_stored_summary_without_duplicates_still_loads() {
        let stored = r#"{"id":1,"kind":"request","time_ms":5,"method":"GET","uri":"/","status":200,"duration_ms":1.5,"ip":null,"queries":2,"messages":0,"exceptions":0}"#;

        let summary: RequestSummary = serde_json::from_str(stored).unwrap();

        assert_eq!(summary.duplicates, 0);
    }
}
