use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use axum::body::{Body, HttpBody, to_bytes};
use axum::http::HeaderMap;
use axum::http::response::Parts;
use laravel::http::{HeaderValue, Middleware, Next, Request, Response, header};
use laravel::session::Session;
use laravel_http::context::Internals as _;
use laravel_http::view::RenderedView;
use serde_json::{Map, Value, json};

use crate::config::DebugbarConfig;
use crate::history::{
    ActivityKind, History, Phase, RecordKind, RequestRecord, now_ms, store_soon, warn_unstored, wildcard,
};
use crate::memory::{self, Measured, Usage};
use crate::recorder::{Collected, Recorder, in_request, milliseconds};
use crate::routing::MatchedRoute;
use crate::streaming::OnEnd;

const MASK: &str = "••••••";
const STACK_COOKIE: &str = "laravel_debugbar_stack";
const BODY_LIMIT: usize = 64 * 1024;
const SESSION_URLS: [&str; 2] = ["/url/intended", "/_previous/url"];
const URL_HEADERS: [&str; 4] = ["referer", "location", "x-inertia-location", "x-inertia-redirect"];

pub(crate) fn mask_url(url: &str, settings: &DebugbarConfig) -> String {
    let Some((base, rest)) = url.split_once('?') else {
        return url.to_owned();
    };
    let (query, fragment) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
    let pairs: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, _)) if settings.is_masked_field(&decode(name)) => format!("{name}={MASK}"),
            _ => pair.to_owned(),
        })
        .collect();

    format!("{base}?{}{fragment}", pairs.join("&"))
}

pub(crate) fn mask_keys(value: Value, settings: &DebugbarConfig) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| {
                    let value = if settings.is_masked_field(&key) {
                        Value::String(MASK.to_owned())
                    } else {
                        mask_keys(value, settings)
                    };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(|value| mask_keys(value, settings)).collect()),
        value => value,
    }
}

pub struct CollectRequests {
    history: Arc<History>,
    settings: Arc<DebugbarConfig>,
    root: String,
    active: bool,
}

impl CollectRequests {
    pub fn new(history: Arc<History>, settings: Arc<DebugbarConfig>, root: String, active: bool) -> Self {
        Self {
            history,
            settings,
            root,
            active,
        }
    }

    fn headers(&self, headers: &HeaderMap) -> Vec<(String, String)> {
        if !self.settings.headers {
            return Vec::new();
        }

        headers
            .iter()
            .filter(|(name, _)| !name.as_str().starts_with("x-debugbar") && !name.as_str().starts_with("x-clockwork"))
            .map(|(name, value)| {
                let value = if self.settings.is_masked(name.as_str()) {
                    MASK.to_owned()
                } else if URL_HEADERS.contains(&name.as_str()) {
                    mask_url(&String::from_utf8_lossy(value.as_bytes()), &self.settings)
                } else {
                    String::from_utf8_lossy(value.as_bytes()).into_owned()
                };

                (name.as_str().to_owned(), value)
            })
            .collect()
    }

    fn skips(&self, path: &str) -> bool {
        let prefix = format!("{}/", self.settings.prefix());

        path.starts_with(&prefix)
            || path.starts_with("/vendor/debugbar/")
            || path.starts_with("/__clockwork/")
            || self
                .settings
                .except
                .iter()
                .map(|pattern| pattern.trim())
                .filter(|pattern| !pattern.is_empty())
                .any(|pattern| wildcard(&format!("/{}", pattern.trim_start_matches('/')), path))
    }

    async fn body(&self, request: Request) -> laravel::Result<(Request, Option<Value>)> {
        let content_type = request.header(header::CONTENT_TYPE).unwrap_or_default().to_owned();
        let readable = content_type.starts_with("application/json")
            || content_type.starts_with("application/x-www-form-urlencoded");
        let small = request
            .header(header::CONTENT_LENGTH)
            .and_then(|length| length.parse::<usize>().ok())
            .is_some_and(|length| length <= BODY_LIMIT);
        if !self.settings.body || !readable || !small {
            return Ok((request, None));
        }

        let (parts, body) = request.into_http().into_parts();
        let bytes = to_bytes(body, BODY_LIMIT).await?;
        let value = if content_type.starts_with("application/json") {
            serde_json::from_slice(&bytes).ok()
        } else {
            Some(Value::Object(
                form_urlencoded(&bytes)
                    .into_iter()
                    .map(|(key, value)| (key, Value::String(value)))
                    .collect(),
            ))
        };
        let request = Request::from_http(axum::http::Request::from_parts(parts, Body::from(bytes)));

        Ok((request, value.map(|value| self.mask(value))))
    }

    fn attach_view_data(&self, activity: &mut [crate::history::Activity], rendered: &RenderedView) {
        let Some((value, params)) = self.view_data(&rendered.data) else {
            return;
        };
        let page = activity.iter_mut().rev().find(|entry| {
            entry.kind == ActivityKind::Views
                && entry
                    .fields
                    .iter()
                    .any(|(name, view)| name == "view" && *view == rendered.name)
        });
        if let Some(entry) = page {
            entry.fields.push(("params".to_owned(), params.to_string()));
            entry.value = Some(value);
        }
    }

    fn view_data(&self, data: &laravel_http::view::ViewData) -> Option<(Value, usize)> {
        if data.is_empty() {
            return None;
        }
        let value = serde_json::to_value(data).ok()?;
        if serde_json::to_vec(&value).ok()?.len() > BODY_LIMIT {
            return None;
        }
        let value = self.mask(value);
        let params = match &value {
            Value::Object(map) => map.len(),
            Value::Array(items) => items.len(),
            _ => 1,
        };

        Some((value, params))
    }

    fn mask(&self, value: Value) -> Value {
        mask_keys(value, &self.settings)
    }

    fn cookies(&self, header: &str) -> Vec<(String, String)> {
        header
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .filter(|(name, _)| *name != STACK_COOKIE)
            .map(|(name, value)| {
                let value = if self.settings.is_masked_cookie(name) {
                    MASK
                } else {
                    value
                };
                (name.to_owned(), value.to_owned())
            })
            .collect()
    }

    fn boot(&self, id: u64, stacked: &[u64]) -> Value {
        json!({
            "id": id,
            "editor": self.settings.editor,
            "root": self.settings.editor_root(&self.root),
            "prefix": self.settings.prefix(),
            "language": "rust",
            "stacked": stacked,
            "features": {
                "logs": self.settings.log_tail,
                "config": self.settings.config,
                "explain": self.settings.explain,
                "query_result": self.settings.show_query_result,
                "timeline_queries": self.settings.timeline_queries,
                "annotations": self.history.annotations().is_some(),
            },
        })
    }

    fn environment(&self) -> Value {
        let config = laravel::config();

        json!({
            "laravel_version": laravel::VERSION,
            "app_name": config.app.name,
            "environment": config.app.env.as_str(),
            "debug": config.app.debug,
            "url": config.app.url.to_string(),
            "locale": config.app.locale,
            "request_locale": laravel::lang::locale(),
        })
    }

    fn page_file(&self, component: &str) -> Option<String> {
        ["tsx", "jsx", "ts", "js", "vue", "svelte"]
            .into_iter()
            .find_map(|extension| {
                let file = format!("resources/js/pages/{component}.{extension}");
                Path::new(&self.root).join(&file).exists().then_some(file)
            })
    }
}

impl Middleware for CollectRequests {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if self.skips(request.path()) {
            return Ok(next.run(request).await);
        }

        let incoming = self.read(&request);
        let (request, request_body) = self.body(request).await?;
        let recorder = Arc::new(Recorder::with_active(self.active));
        #[cfg(feature = "ai")]
        crate::ai_trace::follow(&recorder);
        let (response, usage) = run_measured(&recorder, next.run(request)).await;
        let duration_ms = milliseconds(recorder.elapsed());
        if !recorder.is_active() {
            return Ok(response);
        }

        let finished = Finished {
            recorder,
            usage,
            duration_ms,
        };

        self.record(incoming, request_body, finished, response).await
    }
}

struct Incoming {
    method: String,
    uri: String,
    headers: Vec<(String, String)>,
    stacked: Vec<u64>,
    cookies: Vec<(String, String)>,
    ip: String,
    time_ms: u64,
}

struct Finished {
    recorder: Arc<Recorder>,
    usage: Option<Arc<Usage>>,
    duration_ms: f64,
}

struct Inertia {
    component: Option<String>,
    page_file: Option<String>,
    props: Option<Value>,
}

async fn run_measured(
    recorder: &Arc<Recorder>,
    next: impl Future<Output = Response>,
) -> (Response, Option<Arc<Usage>>) {
    let usage = memory::installed().then(|| Arc::new(Usage::default()));
    let running = recorder.clone().scope(next);
    let response = match &usage {
        Some(usage) => Measured::new(running, usage.clone()).await,
        None => running.await,
    };

    (response, usage)
}

impl CollectRequests {
    fn read(&self, request: &Request) -> Incoming {
        let cookie_header = request.header(header::COOKIE).unwrap_or_default();

        Incoming {
            method: request.method().to_string(),
            uri: mask_url(
                &request
                    .uri()
                    .path_and_query()
                    .map_or_else(|| request.path().to_owned(), ToString::to_string),
                &self.settings,
            ),
            headers: self.headers(request.headers()),
            stacked: stacked_ids(cookie_header),
            cookies: self.cookies(cookie_header),
            ip: request.ip().to_string(),
            time_ms: now_ms(),
        }
    }

    async fn record(
        &self,
        incoming: Incoming,
        request_body: Option<Value>,
        finished: Finished,
        response: Response,
    ) -> laravel::Result<Response> {
        let Finished {
            recorder,
            usage,
            duration_ms,
        } = finished;
        let mut route = MatchedRoute::current();
        let (mut parts, body) = response.into_http().into_parts();
        let kind = Kind::of(&parts.headers);
        let rendered = parts.extensions.get::<RenderedView>().cloned();
        let id = self.history.next_id();
        let response_headers = self.headers(&parts.headers);
        parts.headers.insert("x-debugbar-id", HeaderValue::from(id));

        let streamed = matches!(kind, Kind::Other) && body.size_hint().exact().is_none();
        let (body, page) = self
            .read_page(kind, body, &mut parts.headers, id, &incoming.stacked)
            .await?;
        let inertia = self.inertia(page);
        stack_redirects(&mut parts, kind, id, &incoming.stacked);

        let mut collected = recorder.take();
        if let Some(rendered) = rendered {
            self.attach_view_data(&mut collected.activity, &rendered);
        }
        let marker = std::any::type_name::<MarkHandler>();
        let phases = Phase::around_handler(
            route.handler.as_deref(),
            &route.middleware,
            marker,
            collected.handler_start_ms.zip(collected.handler_end_ms),
            duration_ms,
        );
        route.middleware.retain(|name| name != marker);
        if self.settings.server_timing {
            add_server_timing(&mut parts.headers, duration_ms, &collected);
        }
        if self.settings.clockwork {
            add_clockwork(&mut parts.headers, id);
        }

        let record = RequestRecord {
            time_ms: incoming.time_ms,
            status: parts.status.as_u16(),
            duration_ms,
            ip: Some(incoming.ip),
            route: route.uri,
            handler: route.handler,
            handler_location: route.location,
            middleware: route.middleware,
            request_headers: incoming.headers,
            response_headers,
            inertia_component: inertia.component,
            inertia_props: inertia.props,
            inertia_page_file: inertia.page_file,
            request_body,
            cookies: incoming.cookies,
            environment: Some(self.environment()),
            memory_peak_bytes: peak_memory(),
            memory_request_peak_bytes: usage.map(|usage| usage.peak()),
            phases,
            ..RequestRecord::new(id, RecordKind::Request, incoming.method, incoming.uri)
        };
        let body = if streamed {
            store_at_end(body, recorder, self.history.clone(), record, collected)
        } else {
            self.store_now(body, &recorder, record, collected).await
        };

        Ok(Response::from_http(axum::http::Response::from_parts(parts, body)))
    }

    async fn read_page(
        &self,
        kind: Kind,
        body: Body,
        headers: &mut HeaderMap,
        id: u64,
        stacked: &[u64],
    ) -> laravel::Result<(Body, Option<Value>)> {
        if matches!(kind, Kind::Other) {
            return Ok((body, None));
        }

        let bytes = to_bytes(body, usize::MAX).await?;
        let page = kind.inertia_page(&bytes);
        if matches!(kind, Kind::Html) && self.settings.inject {
            headers.remove(header::CONTENT_LENGTH);
            let html = inject(&String::from_utf8_lossy(&bytes), &self.boot(id, stacked));

            return Ok((Body::from(html), page));
        }

        Ok((Body::from(bytes), page))
    }

    fn inertia(&self, page: Option<Value>) -> Inertia {
        let component = page
            .as_ref()
            .and_then(|page| page.get("component")?.as_str().map(str::to_owned));
        let page_file = component.as_deref().and_then(|component| self.page_file(component));
        let props = page
            .filter(|_| self.settings.inertia_props)
            .and_then(|mut page| page.get_mut("props").map(Value::take))
            .map(|props| self.mask(props));

        Inertia {
            component,
            page_file,
            props,
        }
    }

    async fn store_now(
        &self,
        body: Body,
        recorder: &Recorder,
        mut record: RequestRecord,
        collected: Collected,
    ) -> Body {
        record.ai = recorder.take_ai();
        if let Err(error) = self.history.store(record, collected).await {
            warn_unstored(&error);
        }

        body
    }
}

fn store_at_end(
    body: Body,
    recorder: Arc<Recorder>,
    history: Arc<History>,
    mut record: RequestRecord,
    collected: Collected,
) -> Body {
    let app = laravel::context::Context::current();

    Body::new(OnEnd::new(body, move || {
        record.duration_ms = milliseconds(recorder.elapsed());
        record.ai = recorder.take_ai();
        if let (Some(app), Some(environment)) = (app.clone(), record.environment.as_mut()) {
            environment["request_locale"] = app.sync_scope(laravel::lang::locale).into();
        }
        store_soon(app, history, record, collected);
    }))
}

fn stack_redirects(parts: &mut Parts, kind: Kind, id: u64, stacked: &[u64]) {
    if parts.status.is_redirection() {
        let ids: Vec<String> = stacked.iter().chain([&id]).map(u64::to_string).collect();
        set_cookie(
            &mut parts.headers,
            &format!("{STACK_COOKIE}={}; Path=/; HttpOnly; SameSite=Lax", ids.join(".")),
        );
    } else if !stacked.is_empty() && matches!(kind, Kind::Html) {
        set_cookie(&mut parts.headers, &format!("{STACK_COOKIE}=; Path=/; Max-Age=0"));
    }
}

fn add_server_timing(headers: &mut HeaderMap, duration_ms: f64, collected: &Collected) {
    let database: f64 = collected
        .queries
        .iter()
        .fold(0.0, |total, query| total + query.duration_ms);
    let timing = format!("app;dur={duration_ms:.2}, db;dur={database:.2}");
    if let Ok(value) = HeaderValue::from_str(&timing) {
        headers.insert("server-timing", value);
    }
}

fn add_clockwork(headers: &mut HeaderMap, id: u64) {
    headers.insert("x-clockwork-id", HeaderValue::from(id));
    headers.insert("x-clockwork-version", HeaderValue::from_static("9"));
    headers.insert("x-clockwork-path", HeaderValue::from_static("/__clockwork/"));
}

pub struct MarkHandler;

impl Middleware for MarkHandler {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(recorder) = in_request() else {
            return Ok(next.run(request).await);
        };

        recorder.collect(|recorder, collected| collected.handler_start_ms = Some(recorder.since_start(Instant::now())));
        let response = next.run(request).await;
        recorder.collect(|recorder, collected| collected.handler_end_ms = Some(recorder.since_start(Instant::now())));

        Ok(response)
    }
}

pub struct CollectSession {
    settings: Arc<DebugbarConfig>,
}

impl CollectSession {
    pub fn new(settings: Arc<DebugbarConfig>) -> Self {
        Self { settings }
    }
}

fn mask_session(value: Value, settings: &DebugbarConfig) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| {
                    let value = if settings.is_masked_session_key(&key) {
                        Value::String(MASK.to_owned())
                    } else {
                        mask_session(value, settings)
                    };
                    (key, value)
                })
                .collect::<Map<String, Value>>(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| mask_session(item, settings)).collect()),
        other => other,
    }
}

impl Middleware for CollectSession {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(recorder) = in_request() else {
            return Ok(next.run(request).await);
        };

        let session = self
            .settings
            .session
            .then(|| request.extension::<Session>().cloned())
            .flatten();
        let user = if self.settings.user {
            match laravel_http::auth::user_id(&request).await {
                Ok(Some((id, column))) => Some(json!({ "id": id, "column": column })),
                Ok(None) => Some(json!({ "guest": true })),
                Err(_) => None,
            }
        } else {
            None
        };

        let response = next.run(request).await;

        let session = session.map(|session| {
            let mut values = mask_session(Value::Object(session.all().into_iter().collect()), &self.settings);
            for pointer in SESSION_URLS {
                if let Some(Value::String(url)) = values.pointer_mut(pointer) {
                    *url = mask_url(url, &self.settings);
                }
            }
            values
        });
        recorder.collect(|_, collected| {
            collected.session = session;
            collected.user = user;
        });

        Ok(response)
    }
}

fn set_cookie(headers: &mut HeaderMap, cookie: &str) {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        headers.append(header::SET_COOKIE, value);
    }
}

fn stacked_ids(cookies: &str) -> Vec<u64> {
    cookies
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == STACK_COOKIE)
        .map(|(_, ids)| ids.split('.').filter_map(|id| id.parse().ok()).collect())
        .unwrap_or_default()
}

fn form_urlencoded(bytes: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(bytes)
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

pub fn peak_memory() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    let max = unsafe { usage.assume_init() }.ru_maxrss as u64;

    Some(if cfg!(target_os = "macos") { max } else { max * 1024 })
}

#[derive(Clone, Copy)]
enum Kind {
    Html,
    InertiaJson,
    Other,
}

impl Kind {
    fn of(headers: &HeaderMap) -> Self {
        let content_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");

        if content_type.starts_with("text/html") {
            Self::Html
        } else if headers.contains_key("x-inertia") && content_type.starts_with("application/json") {
            Self::InertiaJson
        } else {
            Self::Other
        }
    }

    fn inertia_page(self, body: &[u8]) -> Option<Value> {
        match self {
            Self::InertiaJson => serde_json::from_slice(body).ok(),
            Self::Html => serde_json::from_str(page_json(&String::from_utf8_lossy(body))?).ok(),
            Self::Other => None,
        }
    }
}

fn page_json(html: &str) -> Option<&str> {
    let script = &html[html.find("<script data-page=")?..];
    let start = script.find('>')? + 1;
    let end = script.find("</script>")?;

    script.get(start..end)
}

fn inject(html: &str, boot: &Value) -> String {
    let boot = boot.to_string().replace("</", "<\\/");
    let snippet = format!(
        r#"<script>window.__debugbar = {boot};</script><script src="{js}" defer></script>"#,
        js = laravel::url::vendor_asset("debugbar", "debugbar.js"),
    );

    match html.rfind("</body>") {
        Some(position) => format!("{}{snippet}{}", &html[..position], &html[position..]),
        None => format!("{html}{snippet}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, form_urlencoded, stacked_ids};

    #[test]
    fn a_form_body_is_decoded_into_pairs() {
        assert_eq!(
            form_urlencoded(b"message=hello+world&email=a%40b.c&empty="),
            [
                ("message".to_owned(), "hello world".to_owned()),
                ("email".to_owned(), "a@b.c".to_owned()),
                ("empty".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn a_lone_percent_sign_is_left_as_it_is() {
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn stacked_ids_are_read_from_the_cookie_header() {
        assert_eq!(stacked_ids("a=1; laravel_debugbar_stack=12.34; b=2"), [12, 34]);
    }

    #[test]
    fn a_cookie_header_without_the_stack_has_no_stacked_ids() {
        assert!(stacked_ids("a=1").is_empty());
    }
}
