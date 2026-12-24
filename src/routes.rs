use laravel::container::Inject;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::config::DebugbarConfig;
use crate::history::{Filter, History, RecordKind, RequestRecord, RequestSummary};
use crate::query_plan;

static ROUTE_MIDDLEWARE: std::sync::OnceLock<laravel::http::MiddlewareGroup> = std::sync::OnceLock::new();

pub fn use_route_middleware(middleware: impl laravel::http::IntoMiddleware) -> bool {
    ROUTE_MIDDLEWARE.set(middleware.into_group()).is_ok()
}

pub(crate) fn extra_middleware() -> Option<laravel::http::MiddlewareGroup> {
    ROUTE_MIDDLEWARE.get().cloned()
}

#[laravel::query]
pub struct HistoryFilter {
    pub method: Option<String>,
    pub uri: Option<String>,
    pub ip: Option<String>,
    pub kind: Option<String>,
    #[default = 0]
    pub offset: usize,
    #[default = 50]
    #[validate(min_value(1), max_value(500))]
    pub limit: usize,
}

impl From<HistoryFilter> for Filter {
    fn from(filter: HistoryFilter) -> Self {
        Self {
            method: filter.method.filter(|method| !method.is_empty()),
            uri: filter.uri.filter(|uri| !uri.is_empty()),
            ip: filter.ip.filter(|ip| !ip.is_empty()),
            kind: filter.kind.as_deref().and_then(RecordKind::parse),
            offset: filter.offset,
            limit: Some(filter.limit),
        }
    }
}

pub async fn index(
    Query(filter): Query<HistoryFilter>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Json<Vec<RequestSummary>>> {
    guard(settings().allows_history_from(request.ip()))?;

    Ok(Json(history.summaries(&filter.into()).await?))
}

pub async fn show(
    Params(id): Params<u64>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Json<RequestRecord>> {
    guard(settings().allows_record_from(request.ip()))?;

    history.find(id).await?.map(Json).ok_or_else(|| laravel::abort(404))
}

pub async fn destroy(history: Inject<History>, request: Request) -> laravel::Result<StatusCode> {
    guard(settings().allows_history_from(request.ip()))?;
    history.clear().await?;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn explain(
    Params((id, index)): Params<(u64, usize)>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Response> {
    let settings = settings();
    guard(settings.allows_record_from(request.ip()))?;

    let query = recorded_query(&history, id, index).await?;

    if !query.explainable {
        return Ok(unprocessable("This query can't be explained."));
    }

    let connection = laravel::db::connection(&query.connection)?;

    Ok(match query_plan::plan(&connection, &query).await {
        Ok(plan) => Json(json!({ "plan": plan })).into_response(),
        Err(error) => unprocessable(&error.to_string()),
    })
}

pub async fn result(
    Params((id, index)): Params<(u64, usize)>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Response> {
    guard(settings().allows_record_from(request.ip()))?;

    let query = recorded_query(&history, id, index).await?;

    if !query.runnable {
        return Ok(unprocessable("This query can't be run again."));
    }

    let connection = laravel::db::connection(&query.connection)?;

    Ok(match query_plan::result(&connection, &query.sql).await {
        Ok(result) => Json(json!({ "columns": result.columns, "rows": result.rows })).into_response(),
        Err(error) => unprocessable(&error.to_string()),
    })
}

async fn recorded_query(history: &History, id: u64, index: usize) -> laravel::Result<crate::history::Query> {
    let record = history.find(id).await?.ok_or_else(|| laravel::abort(404))?;

    record.queries.into_iter().nth(index).ok_or_else(|| laravel::abort(404))
}

#[laravel::query]
pub struct CacheKey {
    pub store: Option<String>,
    pub key: String,
}

pub async fn forget_cache(Query(target): Query<CacheKey>, request: Request) -> laravel::Result<Json<Value>> {
    guard(settings().allows_history_from(request.ip()))?;

    let forgotten = match &target.store {
        Some(store) => laravel::cache::store(store)?.forget(&target.key).await?,
        None => laravel::cache::forget(&target.key).await?,
    };

    Ok(Json(json!({ "forgotten": forgotten })))
}

pub async fn logs(request: Request) -> laravel::Result<Json<Value>> {
    let settings = settings();
    guard(settings.log_tail && settings.allows_history_from(request.ip()))?;

    let config = laravel::config();
    let directory = if config.logging.path.is_absolute() {
        config.logging.path.clone()
    } else {
        config.app.base_path.join(&config.logging.path)
    };
    let newest = std::fs::read_dir(&directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("laravel") && name.contains(".log"))
        })
        .max();
    let Some(file) = newest else {
        return Ok(Json(json!({ "file": null, "lines": [] })));
    };

    let content = std::fs::read_to_string(&file)?;
    let lines: Vec<&str> = content.lines().collect();
    let tail = &lines[lines.len().saturating_sub(settings.log_tail_lines)..];

    Ok(Json(json!({ "file": file.display().to_string(), "lines": tail })))
}

pub async fn config_values(request: Request) -> laravel::Result<Json<Value>> {
    let settings = settings();
    guard(settings.config && settings.allows_history_from(request.ip()))?;

    let dump = format!("{:#?}", *laravel::config());

    Ok(Json(json!({ "lines": mask_config(&dump) })))
}

fn mask_config(dump: &str) -> Vec<String> {
    const SECRET: [&str; 7] = ["secret", "password", "key", "token", "dsn", "url", "credentials"];

    let mut lines = Vec::new();
    let mut hiding_deeper_than: Option<usize> = None;

    for line in dump.lines() {
        let indent = line.len() - line.trim_start().len();
        if let Some(depth) = hiding_deeper_than {
            if indent > depth {
                continue;
            }
            hiding_deeper_than = None;
            if line.trim_start().starts_with([')', ']', '}']) {
                continue;
            }
        }

        let Some((name, value)) = line.split_once(": ") else {
            lines.push(line.to_owned());
            continue;
        };
        if !SECRET.iter().any(|secret| name.to_lowercase().contains(secret)) {
            lines.push(line.to_owned());
            continue;
        }

        lines.push(format!("{name}: \"••••••\","));
        if value.trim_end_matches(',').ends_with(['(', '[', '{']) {
            hiding_deeper_than = Some(indent);
        }
    }

    lines
}

pub async fn clockwork(
    Params(id): Params<u64>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Json<Value>> {
    guard(settings().clockwork && settings().allows_record_from(request.ip()))?;

    let record = history.find(id).await?.ok_or_else(|| laravel::abort(404))?;
    let started = record.time_ms as f64 / 1000.0;

    Ok(Json(json!({
        "id": record.id.to_string(),
        "version": 1,
        "type": "request",
        "time": started,
        "method": record.method,
        "uri": record.uri,
        "controller": record.route,
        "responseStatus": record.status,
        "responseTime": started + record.duration_ms / 1000.0,
        "responseDuration": record.duration_ms,
        "headers": record.request_headers.iter().map(|(name, value)| (name.clone(), json!([value]))).collect::<serde_json::Map<_, _>>(),
        "databaseQueries": record.queries.iter().map(clockwork_query).collect::<Vec<_>>(),
        "databaseQueriesCount": record.queries.len(),
        "databaseDuration": record.queries.iter().fold(0.0, |total, query| total + query.duration_ms),
        "log": record.messages.iter().map(|message| clockwork_message(started, message)).collect::<Vec<_>>(),
        "timelineData": record.measures.iter().map(|measure| json!({
            "description": measure.label,
            "start": started + measure.start_ms / 1000.0,
            "end": started + (measure.start_ms + measure.duration_ms) / 1000.0,
            "duration": measure.duration_ms,
        })).collect::<Vec<_>>(),
        "memoryUsage": record.memory_request_peak_bytes.or(record.memory_peak_bytes),
    })))
}

fn clockwork_query(query: &crate::history::Query) -> Value {
    let (file, line) = split_location(query.origin.as_ref().unwrap_or(&query.location));

    json!({
        "query": query.sql,
        "duration": query.duration_ms,
        "connection": query.connection,
        "file": file,
        "line": line,
    })
}

fn clockwork_message(started: f64, message: &crate::history::Message) -> Value {
    json!({
        "message": message.message,
        "level": message.level.to_lowercase(),
        "time": started + message.at_ms / 1000.0,
        "context": message.fields.iter().map(|(name, value)| (name.clone(), Value::String(value.clone()))).collect::<serde_json::Map<_, _>>(),
    })
}

fn split_location(location: &str) -> (Option<&str>, Option<u64>) {
    match location.rsplit_once(':') {
        Some((file, line)) => (Some(file), line.parse().ok()),
        None => (None, None),
    }
}

fn settings() -> DebugbarConfig {
    laravel::config().section::<DebugbarConfig>().clone()
}

fn guard(allowed: bool) -> laravel::Result<()> {
    if allowed { Ok(()) } else { Err(laravel::abort(403)) }
}

fn unprocessable(message: &str) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "message": message }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::mask_config;

    #[test]
    fn secret_values_are_hidden_even_when_they_span_several_lines() {
        let dump = "Config {\n    key: Some(\n        Key(\n            [1, 2],\n        ),\n    ),\n    debug: true,\n    password: \"hunter2\",\n}";

        assert_eq!(
            mask_config(dump),
            [
                "Config {",
                "    key: \"••••••\",",
                "    debug: true,",
                "    password: \"••••••\",",
                "}"
            ]
        );
    }
}
