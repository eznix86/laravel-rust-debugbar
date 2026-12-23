#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chromiumoxide::cdp::browser_protocol::input::{
    DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
};
use chromiumoxide::{Browser, BrowserConfig, Page};
use futures_util::StreamExt as _;
use laravel::http::header;
use laravel::prelude::*;
use laravel_rust_debugbar::{Annotation, AnnotationStatus, FileStorage, MessagesLayer, Storage as _};
use serde::de::DeserializeOwned;
use tracing_subscriber::layer::SubscriberExt as _;

const FIXTURE: &str = r#"<html><body>
<h1>Fixture</h1>
<ul id="list"><li>One</li><li>Two</li><li>Three</li></ul>
<button id="counter">0</button>
<div id="vue"><span id="vue-leaf">Vue leaf</span></div>
<p id="svelte">Svelte leaf</p>
<button id="react">React leaf</button>
<script>
document.getElementById('counter').addEventListener('click', function () {
  this.textContent = String(Number(this.textContent) + 1);
});
document.getElementById('vue').__vueParentComponent = {
  type: { __file: VUE_FILE, __name: 'Card' },
  parent: null
};
document.getElementById('svelte').__svelte_meta = { loc: { file: 'resources/js/Badge.svelte' } };
document.getElementById('react')['__reactFiber$test'] = {
  type: 'button',
  _debugStack: { stack: 'Error: react-stack-top-frame\n    at exports.jsxDEV (http://localhost:5174/node_modules/.vite/deps/react_jsx-dev-runtime.js?v=1:196:25)\n    at ReactButton (http://localhost:5174/resources/js/Button.tsx?t=1:7:25)' },
  return: null
};
</script>
</body></html>"#;

struct Fixture {
    page: Page,
    base: String,
    _browser: Browser,
    directory: Folder,
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("debugbar-browser-{}", std::process::id()));
        std::fs::create_dir_all(root.join("resources/js")).unwrap();
        std::fs::write(root.join("resources/js/Button.tsx"), "").unwrap();
        std::env::set_current_dir(&root).unwrap();
        std::env::current_dir().unwrap()
    })
}

async fn fixture_page() -> laravel::Result<impl IntoResponse> {
    record_fixture_activity().await?;
    let vue_file = app_root().join("resources/js/Card.vue");

    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        FIXTURE.replace("VUE_FILE", &serde_json::to_string(&vue_file).unwrap()),
    ))
}

async fn timeline_page() -> laravel::Result<impl IntoResponse> {
    record_timeline_activity().await?;

    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        FIXTURE.replace("VUE_FILE", "''"),
    ))
}

async fn record_timeline_activity() -> laravel::Result<()> {
    let pause = |milliseconds| tokio::time::sleep(Duration::from_millis(milliseconds));
    let connection = laravel::db::default_connection()?;
    laravel_rust_debugbar::measure("boot step", pause(15)).await;
    laravel_rust_debugbar::measure("slow work", async {
        laravel_rust_debugbar::measure("prepare rows", pause(10)).await;
        laravel_rust_debugbar::measure("render rows", async {
            laravel_rust_debugbar::measure("format a row", pause(10)).await;
            pause(10).await;
        })
        .await;
        connection.query("select 1").scalar::<i64>().await?;
        pause(60).await;
        connection.query("select 1").scalar::<i64>().await
    })
    .await?;
    laravel_rust_debugbar::measure("notify", async {
        connection.query("pragma user_version").scalar::<i64>().await
    })
    .await?;
    laravel_rust_debugbar::measure("last step", pause(8)).await;

    Ok(())
}

async fn concepts_page() -> laravel::Result<impl IntoResponse> {
    laravel_rust_debugbar::measure("checkout", send_concepts()).await?;
    laravel_rust_debugbar::measure("receipt", tokio::time::sleep(Duration::from_millis(1))).await;

    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        FIXTURE.replace("VUE_FILE", "''"),
    ))
}

async fn send_concepts() -> laravel::Result<()> {
    laravel::cache::put("greeting", "hello", Duration::from_secs(60)).await?;
    let message = laravel::mail::Message::new().subject("Shipped").text("On its way");
    laravel::mail::to("taylor@example.com").send(message).await?;
    laravel::sms::to("+15555550123").send("Your order shipped").await?;
    for _ in 0..2 {
        laravel::broadcast::public("orders")
            .send_now("OrderShipped", serde_json::json!({ "order": 42 }))
            .via("log")
            .await?;
    }

    Ok(())
}

async fn ai_page() -> laravel::Result<impl IntoResponse> {
    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        FIXTURE.replace("VUE_FILE", "''"),
    ))
}

async fn failing_page() -> laravel::Result<&'static str> {
    Err(laravel::Error::msg("the payment gateway timed out"))
}

async fn record_fixture_activity() -> laravel::Result<()> {
    let pause = || tokio::time::sleep(Duration::from_millis(5));
    pause().await;
    laravel_rust_debugbar::measure("outer work", async {
        pause().await;
        laravel_rust_debugbar::measure("inner work", pause()).await;
    })
    .await;
    let connection = laravel::db::default_connection()?;
    connection.query("select 1").scalar::<i64>().await?;
    connection.query("pragma user_version").scalar::<i64>().await?;

    Ok(())
}

const PINNED_TIMES: &str = r#"(() => {
  const times = {
    'boot step': [5, 15], 'slow work': [25, 120], 'prepare rows': [26, 10], 'render rows': [40, 25],
    'format a row': [41, 10], 'notify': [160, 20], 'last step': [186, 10],
  };
  const queries = [[70, 0.5], [140, 0.5], [165, 1]];
  const send = window.fetch;
  window.fetch = async (...args) => {
    const response = await send(...args);
    if (!/\/requests\/\d+$/.test(String(args[0])) || !response.ok) return response;
    const record = await response.json();
    if (record.uri === '/ai') {
      const span = (kind, name, parent, start_ms, duration_ms, extra = {}) => ({ kind, name, parent, start_ms, duration_ms, provider: kind === 'tool' ? '' : 'scripted', model: kind === 'tool' ? '' : 'scripted-1', usage: null, finish_reason: null, error: null, failovers: [], approvals: [], ...extra });
      const usage = (input_tokens, output_tokens, cached_tokens = 0, reasoning_tokens = 0) => ({ usage: { input_tokens, output_tokens, cached_tokens, reasoning_tokens } });
      record.duration_ms = 5000;
      record.phases = [];
      record.activity = [];
      record.queries = [];
      record.measures = [{ label: 'load rows', start_ms: 1400, duration_ms: 5, params: [] }];
      record.ai = [
        span('agent', 'concierge', null, 100, 3400, { ...usage(1000, 300), finish_reason: 'model' }),
        span('model', 'scripted-1', 0, 110, 500, usage(400, 50)),
        span('tool', 'look_up', 0, 620, 900),
        span('tool', 'forecast', 0, 630, 1200),
        span('model', 'scripted-1', 0, 1900, 400, { ...usage(600, 250, 128, 40), finish_reason: 'stop' }),
        span('tool', 'explode', 0, 2310, 100, { error: 'closed <img src=x>' }),
        span('agent', 'helper', 2, 640, 700, usage(40, 5)),
        span('model', 'scripted-1', 6, 650, 600, usage(40, 5)),
        span('embeddings', 'Embeddings', null, 3600, 200, usage(12, 0)),
      ];
      return new Response(JSON.stringify(record), response);
    }
    if (record.uri !== '/timeline') return new Response(JSON.stringify(record), response);
    record.duration_ms = 200;
    record.phases = [
      { kind: 'middleware', detail: 'before', start_ms: 0, duration_ms: 2, includes: [] },
      { kind: 'handler', detail: 'app::timeline', start_ms: 2, duration_ms: 196, includes: ['app::Audit', 'app::<Throttle>'] },
      { kind: 'middleware', detail: 'after', start_ms: 198, duration_ms: 2, includes: [] },
    ];
    for (const measure of record.measures) [measure.start_ms, measure.duration_ms] = times[measure.label];
    record.queries.forEach((query, index) => ([query.start_ms, query.duration_ms] = queries[index]));
    if (window.__asJob) Object.assign(record, { kind: 'job', method: 'JOB', status: 0, uri: 'App\\Jobs\\Ship', route: null });
    if (window.__longSql) record.queries.forEach((query) => (query.sql = 'select "users"."id", "users"."name", "users"."email", "users"."created_at" from "users" where "users"."id" in (1, 2, 3, 4, 5, 6, 7, 8, 9) order by "users"."created_at" desc limit 50'));
    if (window.__longAi) record.ai = [
      { kind: 'agent', name: 'concierge_with_a_very_long_agent_name', parent: null, start_ms: 10, duration_ms: 150, provider: 'a-provider-with-a-long-name', model: 'model-with-a-long-name-1', usage: null, finish_reason: null, error: null, failovers: [], approvals: [] },
      { kind: 'model', name: 'a_model_call_named_at_great_length', parent: 0, start_ms: 20, duration_ms: 40, provider: 'a-provider-with-a-long-name', model: 'model-with-a-long-name-1', usage: null, finish_reason: null, error: null, failovers: [], approvals: [] },
    ];
    if (window.__noPhases) delete record.phases;
    if (window.__repeatedPhases) record.phases[2].detail = 'before';
    if (window.__extras) {
      const entry = (kind, message, at_ms, duration_ms, fields = []) => ({ kind, message, at_ms, duration_ms, fields, code: null, trace: null });
      record.activity = [
        entry('http', 'GET https://api.example.com/users 200 12ms', 40, 12),
        entry('views', 'View rendered', 60, 3, [['view', 'welcome']]),
        entry('views', 'View rendered', 90, 3, [['view', 'footer']]),
        entry('cache', 'Cache key written', 100, 2, [['store', 'memory']]),
      ];
    }
    if (window.__unnamedViews) {
      const render = (at_ms, file) => ({ kind: 'views', message: 'view.Render', at_ms, fields: [['view', 'view.Render'], ['file', file]], code: null, trace: null });
      record.activity = [render(60, 'handlers/orders.go:45'), render(90, 'handlers/reports.go:12')];
    }
    if (window.__sameView) {
      const render = (at_ms, fields, value) => ({ kind: 'views', message: 'View rendered', at_ms, duration_ms: 1, fields: [['view', 'orders.index'], ...fields], code: null, trace: null, value });
      record.activity = [render(60, []), render(90, [['params', '2']], { total: 3, note: '<img src=x>' })];
    }
    return new Response(JSON.stringify(record), response);
  };
})()"#;

async fn start() -> Fixture {
    let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(MessagesLayer::default()));
    let root = app_root();
    let directory = root.join(format!("storage-{}", unique()));
    let app = common::configure()
        .with_envs([
            ("DEBUGBAR_STORAGE", "file"),
            ("DEBUGBAR_STORAGE_PATH", directory.to_str().unwrap()),
            ("APP_DEBUG", "true"),
            ("SMS_FROM", "+15555550100"),
        ])
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/fixture", fixture_page);
                route.get("/failing", failing_page);
                route.get("/timeline", timeline_page);
                route.get("/ai", ai_page);
                route.get("/concepts", concepts_page);
            });
        })
        .create();
    app.boot().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = app.into_router();
    tokio::spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .unwrap();
    });

    let mut config = BrowserConfig::builder()
        .window_size(1280, 900)
        .viewport(chromiumoxide::handler::viewport::Viewport {
            width: 1280,
            height: 900,
            ..Default::default()
        })
        .new_headless_mode()
        .user_data_dir(directory.join("chrome"));
    if let Ok(path) = std::env::var("CHROME_PATH") {
        config = config.chrome_executable(path);
    }
    let (browser, mut handler) = Browser::launch(config.build().unwrap()).await.unwrap();
    tokio::spawn(async move { while handler.next().await.is_some() {} });
    let page = browser.new_page(format!("{base}/fixture")).await.unwrap();
    let fixture = Fixture {
        page,
        base,
        _browser: browser,
        directory: Folder(directory),
    };
    fixture
        .wait_for(r#"!!document.querySelector('[data-action="annotate"]')"#)
        .await;
    fixture
}

fn unique() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

async fn step<T, E: std::fmt::Debug>(what: &str, action: impl Future<Output = Result<T, E>>) -> T {
    match tokio::time::timeout(Duration::from_secs(10), action).await {
        Ok(result) => result.unwrap_or_else(|error| panic!("{what}: {error:?}")),
        Err(_) => panic!("{what} took more than 10 seconds"),
    }
}

impl Fixture {
    async fn eval<T: DeserializeOwned>(&self, script: &str) -> T {
        step(script, self.page.evaluate(script)).await.into_value().unwrap()
    }

    async fn click(&self, selector: &str) {
        let selector_json = serde_json::to_string(selector).unwrap();
        let [x, y]: [f64; 2] = self
            .eval(&format!(
                "(() => {{ const element = document.querySelector({selector_json}); element.scrollIntoView({{ block: 'center' }}); \
                 const box = element.getBoundingClientRect(); return [box.x + box.width / 2, box.y + box.height / 2] }})()"
            ))
            .await;
        for kind in [
            DispatchMouseEventType::MouseMoved,
            DispatchMouseEventType::MousePressed,
            DispatchMouseEventType::MouseReleased,
        ] {
            let event = DispatchMouseEventParams::builder()
                .r#type(kind)
                .x(x)
                .y(y)
                .button(MouseButton::Left)
                .click_count(1)
                .build()
                .unwrap();
            step(&format!("click {selector}"), self.page.execute(event)).await;
        }
    }

    async fn press_escape(&self) {
        for kind in [DispatchKeyEventType::KeyDown, DispatchKeyEventType::KeyUp] {
            let event = DispatchKeyEventParams::builder()
                .r#type(kind)
                .key("Escape")
                .code("Escape")
                .windows_virtual_key_code(27)
                .native_virtual_key_code(27)
                .build()
                .unwrap();
            step("press Escape", self.page.execute(event)).await;
        }
    }

    async fn wait_for(&self, script: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.eval::<bool>(script).await {
            assert!(Instant::now() < deadline, "the page never satisfied {script}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn show_bar(&self, tab: &str, dock: &str, width: u32, ready: &str) {
        let saved = serde_json::json!({ "view": "open", "tab": tab, "dock": dock, "width": width }).to_string();
        let saved = serde_json::to_string(&saved).unwrap();
        self.eval::<bool>(&format!("(localStorage.setItem('laravel-debugbar', {saved}), true)"))
            .await;
        step("open the page", self.page.goto(format!("{}/fixture", self.base))).await;
        self.wait_for(&format!(
            "!!document.querySelector({})",
            serde_json::to_string(ready).unwrap()
        ))
        .await;
    }

    async fn show_timeline(&self, dock: &str, width: u32) {
        self.show_timeline_with(dock, width, serde_json::json!({}), "").await;
    }

    async fn show_timeline_with(&self, dock: &str, width: u32, extra: serde_json::Value, script: &str) {
        let mut saved =
            serde_json::json!({ "view": "open", "tab": "timeline", "dock": dock, "width": width, "height": 600 });
        saved
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let saved = saved.to_string();
        let saved = serde_json::to_string(&saved).unwrap();
        self.eval::<bool>(&format!("(localStorage.setItem('laravel-debugbar', {saved}), true)"))
            .await;
        step(
            "pin the recorded times",
            self.page.evaluate_on_new_document(format!("{script};{PINNED_TIMES}")),
        )
        .await;
        step("open the page", self.page.goto(format!("{}/timeline", self.base))).await;
        self.wait_for(
            "!!document.querySelector('.dbb-tl-label') && getComputedStyle(document.querySelector('.dbb-tl-label')).position === 'sticky' && \
             !!document.querySelector('[data-tab=\"logs\"]') && !!document.querySelector('[data-tab=\"config\"]')",
        )
        .await;
        self.settle().await;
    }

    async fn settle(&self) {
        self.eval::<bool>(
            "(window.__settled = false, requestAnimationFrame(() => requestAnimationFrame(() => window.__settled = true)), true)",
        )
        .await;
        self.wait_for("window.__settled").await;
    }

    async fn mouse(&self, kind: DispatchMouseEventType, x: f64, y: f64) {
        self.mouse_times(kind, x, y, 1).await;
    }

    async fn mouse_times(&self, kind: DispatchMouseEventType, x: f64, y: f64, count: i64) {
        let event = DispatchMouseEventParams::builder()
            .r#type(kind)
            .x(x)
            .y(y)
            .button(MouseButton::Left)
            .click_count(count)
            .build()
            .unwrap();
        step("move the mouse", self.page.execute(event)).await;
    }

    async fn handle_point(&self) -> [f64; 2] {
        self.eval(
            "(() => { const axis = document.querySelector('.dbb-tl-axis').getBoundingClientRect(); \
             const handle = document.querySelector('.dbb-tl-handle').getBoundingClientRect(); \
             return [handle.left + handle.width / 2, axis.top + axis.height / 2] })()",
        )
        .await
    }

    async fn double_click_handle(&self) {
        let [x, y] = self.handle_point().await;
        for count in [1, 2] {
            self.mouse_times(DispatchMouseEventType::MousePressed, x, y, count)
                .await;
            self.mouse_times(DispatchMouseEventType::MouseReleased, x, y, count)
                .await;
        }
    }

    async fn drag_names(&self, by: f64) {
        let [x, y] = self.handle_point().await;
        self.mouse(DispatchMouseEventType::MouseMoved, x, y).await;
        self.mouse(DispatchMouseEventType::MousePressed, x, y).await;
        for part in 1..=4 {
            self.mouse(DispatchMouseEventType::MouseMoved, x + by * f64::from(part) / 4.0, y)
                .await;
        }
        self.mouse(DispatchMouseEventType::MouseReleased, x + by, y).await;
    }

    async fn press(&self, key: &str, code: i64) {
        for kind in [DispatchKeyEventType::KeyDown, DispatchKeyEventType::KeyUp] {
            let event = DispatchKeyEventParams::builder()
                .r#type(kind)
                .key(key)
                .code(key)
                .windows_virtual_key_code(code)
                .native_virtual_key_code(code)
                .build()
                .unwrap();
            step(&format!("press {key}"), self.page.execute(event)).await;
        }
    }

    async fn names_width(&self) -> f64 {
        self.eval("document.querySelector('.dbb-tl-axis .dbb-tl-label').getBoundingClientRect().width")
            .await
    }

    async fn row_key(&self, name: &str) -> String {
        self.eval(&format!(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].find((row) => \
             row.querySelector('.dbb-tl-name').textContent === {}).dataset.focusKey",
            serde_json::to_string(name).unwrap()
        ))
        .await
    }

    async fn click_row(&self, name: &str) {
        let key = self.row_key(name).await;
        self.click(&format!(r#"[data-focus-key="{key}"] .dbb-tl-name"#)).await;
    }

    async fn selected(&self) -> Vec<String> {
        self.eval(
            "[...document.querySelectorAll('.dbb-tl-row.is-selected .dbb-tl-name')].map((name) => name.textContent)",
        )
        .await
    }

    async fn edges(&self) -> HashMap<String, f64> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let edges: HashMap<String, f64> = self.eval(EDGES).await;
            if (edges["wrong"] == 0.0 && edges["under"] == 0.0) || Instant::now() > deadline {
                return edges;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn zoom(&self, level: u32) {
        self.click(&format!(r#"[data-zoom="{level}"]"#)).await;
        self.wait_for(&format!(
            r#"document.querySelector('[data-zoom="{level}"]').getAttribute('aria-pressed') === 'true'"#
        ))
        .await;
    }

    async fn render_again(&self) {
        self.click(r#"[data-action="settings"]"#).await;
        self.wait_for("!document.querySelector('.dbb-timeline')").await;
        self.click(r#"[data-action="settings"]"#).await;
        self.wait_for("!!document.querySelector('.dbb-timeline')").await;
    }

    async fn row_names(&self) -> Vec<String> {
        self.eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip] .dbb-tl-name')].map((name) => name.textContent)",
        )
        .await
    }

    async fn toggle(&self, name: &str) {
        let key: String = self
            .eval(&format!(
                "[...document.querySelectorAll('.dbb-tl-toggle')].find((button) => \
                 button.closest('.dbb-tl-row').querySelector('.dbb-tl-name').textContent === '{name}').dataset.focusKey"
            ))
            .await;
        self.click(&format!(r#"[data-focus-key="{key}"]"#)).await;
    }

    async fn show_error_page(&self) {
        step(
            "open the failing page",
            self.page.goto(format!("{}/failing", self.base)),
        )
        .await;
        self.wait_for(
            r#"!!document.querySelector('.laravel-error') && !!document.querySelector('#laravel-debugbar [data-tab="request"]')"#,
        )
        .await;
    }

    async fn annotate(&self, selector: &str, note: &str) {
        self.click(r#"[data-action="annotate"]"#).await;
        self.click(selector).await;
        self.wait_for("!!document.querySelector('.dbb-popup-note')").await;
        let textarea = step("textarea", self.page.find_element(".dbb-popup-note")).await;
        step("type the note", async {
            textarea.focus().await?.type_str(note).await.map(drop)
        })
        .await;
        self.click(r#"[data-popup="save"]"#).await;
        self.wait_for("document.querySelectorAll('.dbb-pin').length > 0").await;
    }

    async fn only(&self) -> Annotation {
        let storage = FileStorage::new(&self.directory.0);
        let mut saved = storage.annotation_store().unwrap().annotations().await.unwrap();
        assert_eq!(saved.len(), 1, "{saved:?}");
        saved.remove(0)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_an_element_and_saving_a_note_stores_it_with_a_marker() {
    let fixture = start().await;
    let request_id: u64 = fixture.eval("window.__debugbar.id").await;

    fixture.annotate("#list li:nth-child(2)", "Make this bolder").await;

    let saved = fixture.only().await;
    assert_eq!(saved.note, "Make this bolder");
    assert_eq!(saved.status, AnnotationStatus::Pending);
    assert_eq!(saved.path, "/fixture");
    assert_eq!((saved.element.tag.as_str(), saved.element.text.as_str()), ("li", "Two"));
    assert!(saved.selector.contains("li"), "{}", saved.selector);
    assert_eq!(saved.request_id, Some(request_id));
    assert_eq!(saved.request.as_deref(), Some("GET /fixture"));
    assert_eq!(
        fixture
            .eval::<String>("document.querySelector('.dbb-pin').textContent")
            .await,
        "1"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pick_mode_swallows_the_pages_click_and_escape_leaves_it() {
    let fixture = start().await;
    let counter = "document.getElementById('counter').textContent";

    fixture.click(r#"[data-action="annotate"]"#).await;
    fixture.click("#counter").await;
    fixture.wait_for("!!document.querySelector('.dbb-popup-note')").await;
    assert_eq!(fixture.eval::<String>(counter).await, "0");

    fixture.click(r#"[data-popup="cancel"]"#).await;
    fixture.click(r#"[data-action="annotate"]"#).await;
    assert!(
        fixture
            .eval::<bool>("document.documentElement.classList.contains('dbb-picking')")
            .await
    );
    fixture.press_escape().await;
    fixture
        .wait_for("!document.documentElement.classList.contains('dbb-picking')")
        .await;

    fixture.click("#counter").await;
    assert_eq!(fixture.eval::<String>(counter).await, "1");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_framework_adapters_give_the_component_name_and_file() {
    for (selector, framework, name, file) in [
        ("#vue-leaf", "vue", "Card", "resources/js/Card.vue"),
        ("#svelte", "svelte", "Badge", "resources/js/Badge.svelte"),
        ("#react", "react", "ReactButton", "resources/js/Button.tsx"),
    ] {
        let fixture = start().await;

        fixture.annotate(selector, "Check the component").await;

        let component = fixture.only().await.component.expect("a component");
        assert_eq!(
            (
                component.framework.as_str(),
                component.name.as_str(),
                component.file.as_deref()
            ),
            (framework, name, Some(file)),
            "{framework}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_follows_its_element_by_text_and_goes_when_the_element_is_removed() {
    let fixture = start().await;
    fixture.annotate("#list li:nth-child(2)", "Rename this row").await;

    fixture
        .eval::<bool>(
            "(() => { const row = document.createElement('li'); row.textContent = 'Zero'; \
             const list = document.getElementById('list'); list.insertBefore(row, list.firstChild); return true })()",
        )
        .await;
    fixture
        .wait_for(
            "(() => { const pin = document.querySelector('.dbb-pin'); \
             const row = [...document.querySelectorAll('#list li')].find((li) => li.textContent === 'Two'); \
             return !!pin && !pin.hidden && Math.abs(parseFloat(pin.style.top) - row.getBoundingClientRect().top) < 1 })()",
        )
        .await;

    fixture
        .eval::<bool>(
            "([...document.querySelectorAll('#list li')].find((li) => li.textContent === 'Two').remove(), true)",
        )
        .await;
    fixture
        .wait_for("document.querySelectorAll('.dbb-pin').length === 0")
        .await;
    fixture.click(r#"[data-tab="annotations"]"#).await;
    fixture
        .wait_for(
            "document.querySelector('.dbb-annotation-line.is-missing')?.textContent === 'The element is not on this page anymore.'",
        )
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn resolving_a_note_from_another_process_removes_its_marker_without_a_reload() {
    let fixture = start().await;
    fixture
        .annotate("#list li:nth-child(3)", "Resolve me from outside")
        .await;
    fixture
        .eval::<bool>("(window.__stayed = performance.timeOrigin, true)")
        .await;
    let mut annotation = fixture.only().await;

    annotation.set_status(AnnotationStatus::Resolved);
    let cli = FileStorage::new(&fixture.directory.0);
    cli.annotation_store()
        .unwrap()
        .save_annotation(&annotation)
        .await
        .unwrap();

    fixture
        .wait_for("document.querySelectorAll('.dbb-pin').length === 0")
        .await;
    assert!(
        fixture.eval::<bool>("window.__stayed === performance.timeOrigin").await,
        "the page reloaded"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buttons_of_a_query_row_end_at_the_edge_of_the_toolbar_with_or_without_explain() {
    let fixture = start().await;
    fixture
        .show_bar("queries", "bottom", 0, ".dbb-table .dbb-actions .dbb-action")
        .await;

    let edges: HashMap<String, f64> = fixture
        .eval(
            "(() => { \
             const right = (element) => element.getBoundingClientRect().right; \
             const rows = [...document.querySelectorAll('.dbb-table tr')]; \
             const lastButton = (row) => [...row.querySelectorAll('.dbb-actions .dbb-action')].at(-1); \
             return { \
               toolbar: right(document.querySelector('.dbb-toolbar .dbb-group')), \
               divider: right(document.querySelector('.dbb-table')), \
               withExplain: right(lastButton(rows.find((row) => row.querySelector('[data-action=\"explain\"]')))), \
               withoutExplain: right(lastButton(rows.find((row) => !row.querySelector('[data-action=\"explain\"]')))) \
             } })()",
        )
        .await;

    let misaligned: Vec<String> = ["divider", "withExplain", "withoutExplain"]
        .into_iter()
        .filter(|name| (edges[*name] - edges["toolbar"]).abs() > 0.5)
        .map(|name| format!("{name} ends at {}", edges[name]))
        .collect();
    assert!(
        misaligned.is_empty(),
        "got {misaligned:?}, want the edge of the toolbar at {}",
        edges["toolbar"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn timeline_labels_start_at_the_same_left_edge_in_the_bottom_dock() {
    let fixture = start().await;
    fixture
        .show_bar("timeline", "bottom", 0, ".dbb-tl-row .dbb-tl-bar")
        .await;

    let lefts: HashMap<String, Vec<f64>> = fixture
        .eval(
            "(() => { \
             const rows = [...document.querySelectorAll('.dbb-tl-row:not(.dbb-tl-axis)')]; \
             const left = (row, selector) => row.querySelector(selector).getBoundingClientRect().left; \
             return { \
               labels: rows.map((row) => left(row, '.dbb-tl-label')), \
               bars: rows.map((row) => left(row, '.dbb-tl-bar')) \
             } })()",
        )
        .await;

    let spread = |values: &[f64]| {
        values.iter().cloned().fold(f64::MIN, f64::max) - values.iter().cloned().fold(f64::MAX, f64::min)
    };
    assert!(
        lefts["labels"].len() >= 3 && spread(&lefts["bars"]) >= 20.0,
        "got labels at {:?} and bars at {:?}, want rows whose bars start apart",
        lefts["labels"],
        lefts["bars"]
    );
    assert!(
        spread(&lefts["labels"]) <= 0.5,
        "got labels at {:?}, want the same left edge",
        lefts["labels"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn names_and_bars_sit_side_by_side_at_every_width_and_the_panel_never_scrolls_sideways() {
    let fixture = start().await;
    for (dock, width) in [("bottom", 0_u32), ("right", 600), ("right", 440), ("right", 280)] {
        fixture.show_timeline(dock, width).await;

        let got: HashMap<String, f64> = fixture
            .eval(
                "(() => { \
                 const body = document.querySelector('.dbb-body'); \
                 const rows = [...document.querySelectorAll('.dbb-tl-row:not(.dbb-tl-axis)')]; \
                 const sideBySide = (row) => { \
                   const label = row.querySelector('.dbb-tl-label').getBoundingClientRect(); \
                   const track = row.querySelector('.dbb-tl-track').getBoundingClientRect(); \
                   return label.right <= track.left + 0.5 && Math.abs(label.top - track.top) <= 0.5; \
                 }; \
                 return { \
                   scrolls: body.scrollWidth > body.clientWidth ? 1 : 0, \
                   stacked: rows.filter((row) => !sideBySide(row)).length, \
                   rows: rows.length \
                 } })()",
            )
            .await;

        assert!(
            got["rows"] >= 3.0,
            "got {} rows in the {dock} dock {width}",
            got["rows"]
        );
        assert_eq!(got["stacked"], 0.0, "names above their bars in the {dock} dock {width}");
        assert_eq!(
            got["scrolls"], 0.0,
            "the panel scrolls sideways in the {dock} dock {width}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn in_the_side_dock_the_queries_tab_does_not_scroll_sideways_and_keeps_every_button_inside_the_bar() {
    let fixture = start().await;
    for width in [440_u32, 280] {
        fixture
            .show_bar("queries", "right", width, ".dbb-table .dbb-actions .dbb-action")
            .await;

        let got: HashMap<String, serde_json::Value> = fixture
            .eval(
                "(() => { \
                 const body = document.querySelector('.dbb-body'); \
                 const bar = document.getElementById('laravel-debugbar').getBoundingClientRect(); \
                 const buttons = [...document.querySelectorAll('.dbb-table .dbb-actions .dbb-action')]; \
                 return { \
                   dock: bar.width, \
                   scrolls: body.scrollWidth > body.clientWidth, \
                   buttons: buttons.length, \
                   outside: buttons.filter((button) => { \
                     const box = button.getBoundingClientRect(); \
                     return box.left < bar.left || box.right > bar.right; \
                   }).length \
                 } })()",
            )
            .await;

        let number = |name: &str| got[name].as_f64().unwrap();
        assert!(
            (number("dock") - f64::from(width)).abs() <= 1.0 && number("buttons") >= 4.0,
            "got a dock {} wide with {} buttons, want {width} wide with the buttons of every row",
            number("dock"),
            number("buttons")
        );
        assert_eq!(got["scrolls"], false, "the Queries tab scrolls sideways at {width}px");
        assert_eq!(number("outside"), 0.0, "buttons outside the bar at {width}px");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_debugbar_stays_usable_on_the_error_page() {
    let fixture = start().await;
    fixture.show_error_page().await;

    let tab_is_on_top: bool = fixture
        .eval(
            "(() => { \
             const box = document.querySelector('[data-tab=\"request\"]').getBoundingClientRect(); \
             const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2); \
             return !!hit?.closest('#laravel-debugbar') })()",
        )
        .await;
    assert!(tab_is_on_top, "the error page covers the Request tab of the bar");

    fixture.click(r#"[data-tab="request"]"#).await;
    fixture
        .wait_for("document.getElementById('laravel-debugbar').classList.contains('is-open') && !!document.querySelector('.dbb-body')")
        .await;

    let got: HashMap<String, f64> = fixture
        .eval(
            "(() => { \
             const overlay = document.querySelector('.laravel-error'); \
             overlay.scrollTop = overlay.scrollHeight; \
             const bar = document.getElementById('laravel-debugbar').getBoundingClientRect(); \
             const panel = document.querySelector('.dbb-body').getBoundingClientRect(); \
             const hit = document.elementFromPoint(panel.x + panel.width / 2, panel.y + panel.height / 2); \
             return { \
               panelOnTop: hit?.closest('#laravel-debugbar') ? 1 : 0, \
               contentBottom: overlay.querySelector('main').getBoundingClientRect().bottom, \
               barTop: bar.top \
             } })()",
        )
        .await;

    assert_eq!(got["panelOnTop"], 1.0, "the error page covers the open panel");
    assert!(
        got["contentBottom"] <= got["barTop"] + 0.5,
        "got the end of the error page at {}, want it above the bar at {}",
        got["contentBottom"],
        got["barTop"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn annotation_markers_show_above_the_error_page_and_stay_under_the_debugbar() {
    let fixture = start().await;
    fixture.show_error_page().await;
    let on_top = |selector: &str, container: &str| {
        format!(
            "(() => {{ const box = document.querySelector({}).getBoundingClientRect(); \
             const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2); \
             return !!hit?.closest({}) }})()",
            serde_json::to_string(selector).unwrap(),
            serde_json::to_string(container).unwrap()
        )
    };

    let button_on_top: bool = fixture
        .eval(&on_top(
            r#"#laravel-debugbar [data-action="annotate"]"#,
            "#laravel-debugbar",
        ))
        .await;
    assert!(button_on_top, "the error page covers the Annotate button of the bar");

    fixture.annotate(".laravel-error h1", "Name the exception").await;
    let pin_on_top: bool = fixture.eval(&on_top(".dbb-pin", "#dbb-annotations")).await;
    assert!(pin_on_top, "the error page covers the annotation marker");

    fixture.click(".dbb-pin").await;
    fixture.wait_for("!document.querySelector('.dbb-popup').hidden").await;
    let bar_over_popup: bool = fixture
        .eval(
            "(() => { \
             const tab = document.querySelector('#laravel-debugbar [data-tab=\"request\"]').getBoundingClientRect(); \
             const popup = document.querySelector('.dbb-popup'); \
             popup.style.left = tab.left + 'px'; \
             popup.style.top = tab.top + 'px'; \
             const hit = document.elementFromPoint(tab.left + tab.width / 2, tab.top + tab.height / 2); \
             return !!hit?.closest('#laravel-debugbar') })()",
        )
        .await;
    assert!(bar_over_popup, "the annotation popup covers the debugbar");
}

const EDGES: &str = r#"(() => {
  const scroller = document.querySelector('.dbb-tl-scroll');
  const names = scroller.querySelector('.dbb-tl-label').getBoundingClientRect().right;
  const edge = scroller.getBoundingClientRect().right;
  let wrong = 0, shown = 0, under = 0;
  for (const row of scroller.querySelectorAll('.dbb-tl-row[data-tip]')) {
    const left = row.querySelector('.dbb-tl-edge.is-left');
    const right = row.querySelector('.dbb-tl-edge.is-right');
    if (!left) continue;
    const track = row.querySelector('.dbb-tl-track').getBoundingClientRect();
    const box = row.querySelector('.dbb-tl-bar').getBoundingClientRect();
    const from = Math.max(track.left, names);
    const to = Math.min(track.right, edge);
    if (to - from >= 90 && (left.hidden !== !(box.right <= from + 0.5) || right.hidden !== !(box.left >= to - 0.5))) wrong++;
    for (const mark of [left, right].filter((mark) => !mark.hidden)) {
      shown++;
      const at = mark.getBoundingClientRect();
      if (at.left < names - 0.5 || at.right > edge + 0.5) under++;
    }
    const time = row.querySelector('.dbb-tl-time');
    if (time.parentElement.classList.contains('dbb-tl-track') && getComputedStyle(time).visibility !== 'hidden') {
      const at = time.getBoundingClientRect();
      if (at.left < names - 0.5 || at.right > edge + 0.5) under++;
    }
  }
  return { wrong, shown, under };
})()"#;

const DURATIONS: &str = r#"(() => [...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => {
  const box = (selector) => row.querySelector(selector).getBoundingClientRect();
  const time = row.querySelector('.dbb-tl-time');
  const text = time.getBoundingClientRect();
  const holder = time.parentElement.getBoundingClientRect();
  const bar = box('.dbb-tl-bar');
  const edge = time.dataset.side === 'before' || time.dataset.side === 'after';
  return {
    name: row.querySelector('.dbb-tl-name').textContent,
    side: edge ? time.dataset.side : time.parentElement.classList.contains('dbb-tl-label') ? 'name' : text.left >= bar.right ? 'right' : text.right <= bar.left ? 'left' : 'on the bar',
    cut: text.left < holder.left - 0.5 || text.right > holder.right + 0.5,
    badge: !!time.querySelector('.dbb-tl-slowest'),
  };
}))()"#;

#[derive(Debug, serde::Deserialize)]
struct Placed {
    name: String,
    side: String,
    cut: bool,
    badge: bool,
}

const TRACK_WIDTH: &str = "document.querySelector('.dbb-tl-axis .dbb-tl-track').getBoundingClientRect().width";

#[tokio::test(flavor = "multi_thread")]
async fn the_bars_area_is_420px_at_least_so_small_sizes_scroll_inside_the_timeline_and_wide_ones_fit() {
    let fixture = start().await;
    let overflow = "(() => { const scroller = document.querySelector('.dbb-tl-scroll'); \
                    return scroller.scrollWidth - scroller.clientWidth })()";
    for (dock, width, fits) in [("bottom", 0, true), ("right", 440, false), ("right", 280, false)] {
        fixture.show_timeline(dock, width).await;
        let at_1x: f64 = fixture.eval(TRACK_WIDTH).await;
        let sideways: f64 = fixture.eval(overflow).await;
        assert!(
            at_1x >= 419.5,
            "got a bars area of {at_1x}px at 1x in the {dock} dock {width}"
        );
        assert_eq!(
            sideways <= 0.0,
            fits,
            "got {sideways}px of overflow at 1x in the {dock} dock {width}"
        );

        fixture.zoom(4).await;
        let zoomed: f64 = fixture.eval(TRACK_WIDTH).await;
        assert!(
            (zoomed - at_1x * 4.0).abs() <= 1.0,
            "got a bars area of {zoomed}px at 4x, want 4 times {at_1x}px"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_timeline_name_column_stays_put_and_covers_the_bars_when_scrolled_sideways_at_4x() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    fixture.zoom(4).await;

    let got: HashMap<String, f64> = fixture
        .eval(
            "(() => { \
             const scroller = document.querySelector('.dbb-tl-scroll'); \
             const rows = [...document.querySelectorAll('.dbb-tl-row')]; \
             scroller.scrollLeft = 0; \
             const lefts = (selector) => rows.map((row) => row.querySelector(selector).getBoundingClientRect().left); \
             const labels = lefts('.dbb-tl-label'); \
             const tracks = lefts('.dbb-tl-track'); \
             scroller.scrollLeft = 400; \
             const moved = lefts('.dbb-tl-label').map((left, index) => Math.abs(left - labels[index])); \
             const shifted = lefts('.dbb-tl-track').map((left, index) => tracks[index] - left); \
             const request = rows[1].querySelector('.dbb-tl-label').getBoundingClientRect(); \
             const hit = document.elementFromPoint(request.right - 14, request.top + request.height / 2); \
             const background = getComputedStyle(rows[1].querySelector('.dbb-tl-label')).backgroundColor; \
             return { \
               moved: Math.max(...moved), \
               shifted: Math.min(...shifted), \
               covered: hit.closest('.dbb-tl-label') ? 1 : 0, \
               opaque: background.startsWith('rgb(') ? 1 : 0 \
             } })()",
        )
        .await;

    assert!(got["moved"] <= 0.5, "got names moved by {}px", got["moved"]);
    assert!(
        (got["shifted"] - 400.0).abs() <= 1.0,
        "got tracks moved by {}px",
        got["shifted"]
    );
    assert_eq!(got["covered"], 1.0, "the Request bar shows through its name");
    assert_eq!(got["opaque"], 1.0, "the name column has no opaque background");
}

#[tokio::test(flavor = "multi_thread")]
async fn zooming_keeps_the_time_at_the_center_and_a_re_render_keeps_the_sideways_scroll() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let center = "(() => { const scroller = document.querySelector('.dbb-tl-scroll'); \
                  const track = scroller.querySelector('.dbb-tl-track').getBoundingClientRect(); \
                  const label = scroller.querySelector('.dbb-tl-label').getBoundingClientRect(); \
                  return ((label.right + scroller.getBoundingClientRect().right) / 2 - track.left) / track.width })()";
    let left = "document.querySelector('.dbb-tl-scroll').scrollLeft";

    fixture.zoom(4).await;
    fixture
        .eval::<bool>("(document.querySelector('.dbb-tl-scroll').scrollLeft = 700, true)")
        .await;
    let before: f64 = fixture.eval(center).await;
    fixture.zoom(8).await;
    let after: f64 = fixture.eval(center).await;
    assert!(
        (before - after).abs() < 0.005,
        "got the center at {after} of the track after zooming, want {before}"
    );

    let scrolled: f64 = fixture.eval(left).await;
    fixture.render_again().await;
    let restored: f64 = fixture.eval(left).await;
    assert!(
        scrolled > 700.0 && (scrolled - restored).abs() <= 1.0,
        "got a scroll of {restored} after a re-render, want {scrolled}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duration_sits_right_of_its_bar_flips_left_near_the_end_and_joins_the_name_without_room() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let rows: Vec<Placed> = fixture.eval(DURATIONS).await;
    let side = |name: &str| rows.iter().find(|row| row.name == name).unwrap().side.clone();

    assert_eq!(side("boot step"), "right", "{rows:?}");
    assert_eq!(side("last step"), "left");
    assert_eq!(side("Request"), "name");
    assert!(rows.iter().all(|row| !row.cut && row.side != "on the bar"), "{rows:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duration_never_sits_on_its_bar_or_under_the_name_column_at_any_zoom_dock_or_scroll() {
    let fixture = start().await;
    for (dock, width) in [("bottom", 0), ("right", 280)] {
        fixture.show_timeline(dock, width).await;
        for zoom in [1, 4, 8, 1] {
            fixture.zoom(zoom).await;
            for left in [0, 300, 900] {
                fixture
                    .eval::<bool>(&format!(
                        "(document.querySelector('.dbb-tl-scroll').scrollLeft = {left}, true)"
                    ))
                    .await;
                fixture.settle().await;
                let rows: Vec<Placed> = fixture.eval(DURATIONS).await;
                assert!(
                    rows.iter().all(|row| !row.cut && row.side != "on the bar"),
                    "at {zoom}x scrolled {left} in {dock} {width} got {rows:?}"
                );
                let edges = fixture.edges().await;
                assert_eq!(edges["wrong"], 0.0, "at {zoom}x scrolled {left} in {dock} {width}");
                assert_eq!(edges["under"], 0.0, "at {zoom}x scrolled {left} in {dock} {width}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bar_fully_off_screen_shows_its_duration_at_that_edge_and_the_marks_follow_scroll_zoom_drag_and_resize() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    assert_eq!(fixture.edges().await["shown"], 0.0, "no bar is off-screen at 1x");

    fixture.zoom(4).await;
    fixture
        .eval::<bool>("(document.querySelector('.dbb-tl-scroll').scrollLeft = 900, true)")
        .await;
    fixture.settle().await;
    let marks: Vec<String> = fixture
        .eval("[...document.querySelectorAll('.dbb-tl-edge:not([hidden])')].map((mark) => mark.textContent)")
        .await;
    assert!(
        marks.iter().any(|mark| mark.starts_with("‹ ") && mark.ends_with("ms")),
        "{marks:?}"
    );
    assert!(marks.iter().any(|mark| mark.ends_with("ms ›")), "{marks:?}");
    let edges = fixture.edges().await;
    assert!(
        edges["shown"] > 0.0 && edges["wrong"] == 0.0 && edges["under"] == 0.0,
        "{edges:?}"
    );

    fixture.zoom(8).await;
    let edges = fixture.edges().await;
    assert!(
        edges["shown"] > 0.0 && edges["wrong"] == 0.0 && edges["under"] == 0.0,
        "{edges:?}"
    );

    fixture.zoom(1).await;
    fixture
        .eval::<bool>("(document.querySelector('.dbb-timeline').style.width = '600px', true)")
        .await;
    fixture.settle().await;
    let before = fixture.edges().await;
    assert!(
        before["shown"] > 0.0 && before["wrong"] == 0.0 && before["under"] == 0.0,
        "{before:?}"
    );

    fixture.drag_names(100.0).await;
    let after = fixture.edges().await;
    assert!(
        after["shown"] > 0.0 && after["wrong"] == 0.0 && after["under"] == 0.0,
        "{after:?}"
    );

    fixture
        .eval::<bool>("(document.querySelector('.dbb-timeline').style.width = '500px', true)")
        .await;
    fixture.settle().await;
    let narrowed = fixture.edges().await;
    assert!(narrowed["wrong"] == 0.0 && narrowed["under"] == 0.0, "{narrowed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duration_is_placed_again_when_the_debugbar_is_resized() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let narrow = "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].every((row) => { \
                  const track = row.querySelector('.dbb-tl-track').getBoundingClientRect(); \
                  const time = row.querySelector('.dbb-tl-track .dbb-tl-time')?.getBoundingClientRect(); \
                  return !time || (time.left >= track.left - 0.5 && time.right <= track.right + 0.5) })";

    fixture
        .eval::<bool>("(document.querySelector('.dbb-timeline').style.width = '600px', true)")
        .await;

    fixture.wait_for(narrow).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_slowest_badge_marks_the_longest_item_only_and_collapsing_does_not_move_it() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let marked = || async {
        let rows: Vec<Placed> = fixture.eval(DURATIONS).await;
        rows.into_iter()
            .filter(|row| row.badge)
            .map(|row| row.name)
            .collect::<Vec<_>>()
    };

    assert_eq!(marked().await, ["slow work"]);

    fixture.toggle("slow work").await;
    assert_eq!(marked().await, ["slow work"]);

    fixture.toggle("Request").await;
    assert_eq!(marked().await, Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collapsed_row_hides_its_descendants_through_a_re_render_but_not_in_another_request() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let all = fixture.row_names().await;
    let slow = all.iter().position(|name| name == "slow work").unwrap();
    assert_eq!(
        all[slow + 1..slow + 6],
        ["prepare rows", "render rows", "format a row", "Query", "Query"]
    );
    let outside: Vec<String> = all[..=slow].iter().chain(&all[slow + 6..]).cloned().collect();

    fixture.toggle("slow work").await;
    assert_eq!(fixture.row_names().await, outside);
    let expanded: String = fixture
        .eval("document.activeElement.getAttribute('aria-expanded') + ' ' + document.activeElement.getAttribute('aria-label')")
        .await;
    assert_eq!(expanded, "false Expand slow work");

    fixture.render_again().await;
    assert_eq!(fixture.row_names().await, outside);

    fixture.eval::<bool>("(fetch('/timeline'), true)").await;
    fixture
        .wait_for(&format!(
            "document.querySelectorAll('.dbb-tl-row[data-tip]').length === {}",
            all.len()
        ))
        .await;
    assert_eq!(fixture.row_names().await, all);
}

async fn show_concepts(fixture: &Fixture) {
    let saved = serde_json::json!({ "view": "open", "tab": "timeline", "dock": "bottom", "height": 600 }).to_string();
    let saved = serde_json::to_string(&saved).unwrap();
    fixture
        .eval::<bool>(&format!("(localStorage.setItem('laravel-debugbar', {saved}), true)"))
        .await;
    step("open the page", fixture.page.goto(format!("{}/concepts", fixture.base))).await;
    fixture
        .wait_for(
            "!!document.querySelector('.dbb-tl-row .is-dot') && !!document.querySelector('[data-tab=\"logs\"]') \
             && !!document.querySelector('[data-tab=\"config\"]')",
        )
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_notification_broadcast_and_cache_rows_show_their_driver() {
    let fixture = start().await;
    show_concepts(&fixture).await;

    let rows: Vec<String> = fixture
        .eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [row.querySelector('.dbb-tl-name').textContent, \
             row.querySelector('.dbb-tl-label .dbb-tl-driver, .dbb-tl-label .dbb-tl-detail')?.textContent].join(': '))",
        )
        .await;

    for want in [
        "Mail: log",
        "Notification: sms · log",
        "Broadcast: log",
        "Cache: key written · memory",
    ] {
        assert!(rows.iter().any(|row| row == want), "got {rows:?}, want {want}");
    }
    let tabs: bool = fixture
        .eval("!!document.querySelector('[data-tab=\"notification\"]') && !!document.querySelector('[data-tab=\"broadcast\"]')")
        .await;
    assert!(tabs, "the Notifications and Broadcasts tabs are missing");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_without_a_duration_is_a_dot_with_no_duration_text_percent_badge_or_repeat_count() {
    let fixture = start().await;
    show_concepts(&fixture).await;

    let got: serde_json::Value = fixture
        .eval(
            "(() => { \
             const dots = [...document.querySelectorAll('.dbb-tl-row[data-tip]')].filter((row) => row.querySelector('.is-dot')); \
             return { \
               names: dots.map((row) => row.querySelector('.dbb-tl-name').textContent), \
               extras: dots.filter((row) => row.querySelector('.dbb-tl-time, .dbb-tl-slowest, .dbb-tl-toggle') || row.querySelector('.dbb-tl-percent').textContent).length, \
               tips: dots.map((row) => [...row.querySelectorAll('.dbb-tip-source dt')].slice(0, 2).map((term) => term.textContent)), \
               widths: dots.map((row) => row.querySelector('.is-dot').getBoundingClientRect().width), \
               badges: document.querySelectorAll('.dbb-tl-slowest').length, \
               repeats: [...document.querySelectorAll('.dbb-tl-repeats .dbb-tl-name')].map((name) => name.textContent) \
             } })()",
        )
        .await;

    assert_eq!(got["names"], serde_json::json!(["Broadcast", "Broadcast"]));
    assert_eq!(got["extras"], 0);
    assert_eq!(got["widths"], serde_json::json!([8, 8]));
    for tip in got["tips"].as_array().unwrap() {
        assert_eq!(tip[0], "Start");
        assert_ne!(tip[1], "Duration");
    }
    assert_eq!(got["badges"], 1);
    assert!(
        !got["repeats"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("Broadcast")),
        "{got}"
    );
}

async fn show_ai(fixture: &Fixture, tab: &str) {
    let saved = serde_json::json!({ "view": "open", "tab": tab, "height": 600 }).to_string();
    let saved = serde_json::to_string(&saved).unwrap();
    fixture
        .eval::<bool>(&format!("(localStorage.setItem('laravel-debugbar', {saved}), true)"))
        .await;
    step(
        "pin the AI activity",
        fixture.page.evaluate_on_new_document(PINNED_TIMES),
    )
    .await;
    step("open the page", fixture.page.goto(format!("{}/ai", fixture.base))).await;
    fixture
        .wait_for("!!document.querySelector('[data-tab=\"ai\"]') && !!document.querySelector('.dbb-timeline, .dbb-ai')")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_runs_form_a_tree_by_who_called_whom_and_other_work_sits_under_the_shortest_row_around_it() {
    let fixture = start().await;
    show_ai(&fixture, "timeline").await;

    let rows: serde_json::Value = fixture
        .eval(
            r#"(() => [...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [
	row.querySelectorAll('.dbb-tl-guide').length,
	row.querySelector('.dbb-tl-name').textContent,
	row.querySelector('.dbb-tl-ms')?.textContent ?? '',
	[row.classList.contains('is-failed') ? 'failed' : '', row.querySelector('.dbb-tl-slowest') ? 'slowest' : ''].join(''),
]))()"#,
        )
        .await;

    assert_eq!(
        rows,
        serde_json::json!([
            [0, "Request", "5.00s", ""],
            [1, "concierge", "3.40s · 1.3K tok", ""],
            [2, "scripted-1", "500ms · 450 tok", ""],
            [2, "look_up", "900ms", ""],
            [3, "helper", "700ms · 45 tok", ""],
            [4, "scripted-1", "600ms · 45 tok", ""],
            [3, "load rows", "5.00ms", ""],
            [2, "forecast", "1.20s", "slowest"],
            [2, "scripted-1", "400ms · 850 tok", ""],
            [2, "explode", "100ms", "failed"],
            [1, "Embeddings", "200ms · 12 tok", ""]
        ])
    );
    let tip: (bool, usize) = fixture.eval(r#"(() => { const row = [...document.querySelectorAll('.dbb-tl-row.is-failed')][0]; return [row.querySelector('.dbb-tip-source').textContent.includes('closed <img src=x>'), row.querySelectorAll('img').length]; })()"#).await;
    assert_eq!(tip, (true, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ai_tab_sums_each_call_once_and_lists_every_run() {
    let fixture = start().await;
    show_ai(&fixture, "ai").await;

    let strip: Vec<String> = fixture.eval(r#"[...document.querySelectorAll('.dbb-ai-summary > div')].map((item) => item.querySelector('dt').textContent + ' ' + item.querySelector('dd').textContent)"#).await;
    assert_eq!(
        strip,
        [
            "Duration 3.60s",
            "Tokens 1.4K",
            "LLM calls 3",
            "Tool calls 3",
            "Errors 1"
        ]
    );
    let runs: Vec<String> = fixture
        .eval(r#"[...document.querySelectorAll('.dbb-ai-run header .dbb-ai-name')].map((name) => name.textContent)"#)
        .await;
    assert_eq!(runs, ["concierge", "helper", "Embeddings"]);
    let facts: Vec<String> = fixture.eval(r#"[...document.querySelectorAll('.dbb-ai-run')[1].querySelectorAll(':scope > dl div')].map((fact) => fact.textContent)"#).await;
    assert_eq!(facts, ["Input40", "Output5", "Called by toollook_up"]);
    let calls: Vec<String> = fixture.eval(r#"[...document.querySelectorAll('.dbb-ai-run')[0].querySelectorAll('tbody tr')].map((row) => [...row.cells].slice(1, 5).map((cell) => cell.textContent).join('/'))"#).await;
    assert_eq!(calls, ["400/50//", "///", "///", "600/250/128/40", "///"]);
    let finish: String = fixture
        .eval("[...document.querySelectorAll('.dbb-ai-run')[0].querySelectorAll(':scope > dl div')].at(-1).textContent")
        .await;
    assert_eq!(finish, "Finishstop");
}

const CONTRAST: &str = r#"(() => {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1;
  const paint = canvas.getContext('2d', { willReadFrequently: true });
  const rgb = (css) => {
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = '#000';
    paint.fillStyle = css;
    paint.fillRect(0, 0, 1, 1);
    return [...paint.getImageData(0, 0, 1, 1).data].slice(0, 3);
  };
  const light = ([r, g, b]) => [r, g, b].map((value) => { const v = value / 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const ratio = (a, b) => { const [high, low] = [light(rgb(a)), light(rgb(b))].sort((x, y) => y - x); return (high + 0.05) / (low + 0.05); };
  const row = document.querySelector('.dbb-tl-row.is-selected');
  const label = row.querySelector('.dbb-tl-label');
  const bar = row.querySelector('.dbb-tl-bar');
  const plain = getComputedStyle(document.querySelector('.dbb-tl-row:not(.is-selected):not(.dbb-tl-axis) .dbb-tl-label')).backgroundColor;
  return {
    text: ratio(getComputedStyle(label.querySelector('.dbb-tl-name')).color, getComputedStyle(label).backgroundColor),
    muted: ratio(getComputedStyle(label.querySelector('.dbb-tl-icon')).color, getComputedStyle(label).backgroundColor),
    outline: ratio(getComputedStyle(bar).outlineColor, getComputedStyle(row).backgroundColor),
    tinted: getComputedStyle(label).backgroundColor !== plain ? 1 : 0,
    same: getComputedStyle(label).backgroundColor === getComputedStyle(row).backgroundColor ? 1 : 0,
    outlined: getComputedStyle(bar).outlineStyle === 'solid' ? 1 : 0,
  };
})()"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_name_column_defaults_to_40_percent_of_the_bar_within_160_and_292px_and_400px_with_agent_rows() {
    let fixture = start().await;
    let width = "(() => { const box = document.querySelector('.dbb-timeline').getBoundingClientRect().width; \
                 return [document.querySelector('.dbb-tl-axis .dbb-tl-label').getBoundingClientRect().width, box] })()";
    for (dock, size) in [("bottom", 0_u32), ("right", 600), ("right", 440), ("right", 280)] {
        fixture.show_timeline(dock, size).await;
        let [names, container]: [f64; 2] = fixture.eval(width).await;
        let want = (container * 0.4).clamp(160.0, 292.0);
        assert!(
            (names - want).abs() <= 1.0,
            "got a name column of {names}px in a {container}px timeline in the {dock} dock {size}, want {want}"
        );
    }

    show_ai(&fixture, "timeline").await;
    let [names, container]: [f64; 2] = fixture.eval(width).await;
    let want = (container * 0.4).clamp(160.0, 400.0);
    assert!(
        (names - want).abs() <= 1.0 && names > 292.0,
        "got {names}px with agent rows, want {want}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_name_column_edge_is_a_separator_that_drags_within_160px_and_half_the_bar_and_resets_on_double_click() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let attributes = "(() => { const handle = document.querySelector('.dbb-tl-handle'); \
                      return ['role', 'aria-orientation', 'aria-valuemin', 'aria-valuemax', 'aria-valuenow', 'tabindex'].map((name) => handle.getAttribute(name)) })()";
    let container: f64 = fixture
        .eval("document.querySelector('.dbb-timeline').getBoundingClientRect().width")
        .await;
    let max = (container / 2.0).floor();

    let got: Vec<String> = fixture.eval(attributes).await;
    assert_eq!(&got[..4], ["separator", "vertical", "160", &max.to_string()]);
    assert_eq!(got[5], "0");
    assert!(
        (got[4].parse::<f64>().unwrap() - fixture.names_width().await).abs() <= 1.0,
        "{got:?}"
    );

    fixture.drag_names(-100.0).await;
    let dragged = fixture.names_width().await;
    assert!(
        (dragged - 192.0).abs() <= 2.0,
        "got {dragged}px after dragging 100px left from 292px"
    );
    let saved: f64 = fixture
        .eval("JSON.parse(localStorage.getItem('laravel-debugbar')).timelineNames")
        .await;
    assert!((saved - dragged).abs() <= 1.0, "got {saved} remembered, want {dragged}");
    let now: String = fixture
        .eval("document.querySelector('.dbb-tl-handle').getAttribute('aria-valuenow')")
        .await;
    assert!(
        (now.parse::<f64>().unwrap() - dragged).abs() <= 1.0,
        "got aria-valuenow {now}"
    );

    fixture.drag_names(-500.0).await;
    assert!((fixture.names_width().await - 160.0).abs() <= 1.0);
    fixture.drag_names(2000.0).await;
    assert!((fixture.names_width().await - max).abs() <= 1.0);

    fixture
        .eval::<bool>("(document.querySelector('.dbb-tl-handle').focus(), true)")
        .await;
    fixture.press("Home", 36).await;
    assert!((fixture.names_width().await - 160.0).abs() <= 1.0);
    fixture.press("ArrowRight", 39).await;
    assert!((fixture.names_width().await - 176.0).abs() <= 1.0);
    fixture.press("ArrowLeft", 37).await;
    fixture.press("ArrowLeft", 37).await;
    assert!(
        (fixture.names_width().await - 160.0).abs() <= 1.0,
        "arrow keys never go under 160px"
    );
    fixture.press("End", 35).await;
    assert!((fixture.names_width().await - max).abs() <= 1.0);

    fixture.double_click_handle().await;
    assert!(
        (fixture.names_width().await - 292.0).abs() <= 1.0,
        "double click brings back the default"
    );
    let saved: String = fixture
        .eval("String(JSON.parse(localStorage.getItem('laravel-debugbar')).timelineNames)")
        .await;
    assert_eq!(saved, "null", "a reset width is still remembered");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dragged_width_is_remembered_after_a_reload_and_clamped_again_when_the_bar_gets_narrower() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    fixture.drag_names(100.0).await;
    let dragged = fixture.names_width().await;
    assert!((dragged - 392.0).abs() <= 2.0, "got {dragged}px");

    step("reload", fixture.page.reload()).await;
    fixture
        .wait_for("!!document.querySelector('.dbb-tl-axis .dbb-tl-label')")
        .await;
    fixture.settle().await;
    assert!(
        (fixture.names_width().await - dragged).abs() <= 1.0,
        "the width is lost after a reload"
    );

    fixture
        .eval::<bool>("(document.querySelector('.dbb-timeline').style.width = '600px', true)")
        .await;
    fixture.settle().await;
    let narrow = fixture.names_width().await;
    assert!(
        (narrow - 300.0).abs() <= 1.0,
        "got {narrow}px in a 600px timeline, want half of it"
    );
    let attributes: Vec<String> = fixture
        .eval("['aria-valuenow', 'aria-valuemax'].map((name) => document.querySelector('.dbb-tl-handle').getAttribute(name))")
        .await;
    assert_eq!(attributes, ["300", "300"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_narrow_name_column_cuts_names_with_an_ellipsis_and_never_reaches_the_bars() {
    let fixture = start().await;
    fixture
        .show_timeline_with(
            "bottom",
            0,
            serde_json::json!({ "timelineNames": 160 }),
            "window.__extras = true",
        )
        .await;

    let got: HashMap<String, f64> = fixture
        .eval(
            "(() => { \
             const rows = [...document.querySelectorAll('.dbb-tl-row')]; \
             const cut = (selector) => [...document.querySelectorAll(selector)].filter((node) => node.scrollWidth > node.clientWidth); \
             return { \
               reaching: rows.filter((row) => row.querySelector('.dbb-tl-label').getBoundingClientRect().right > row.querySelector('.dbb-tl-track').getBoundingClientRect().left + 0.5).length, \
               open: rows.filter((row) => getComputedStyle(row.querySelector('.dbb-tl-label')).overflow !== 'hidden').length, \
               details: cut('.dbb-tl-detail').length, \
               ellipsis: cut('.dbb-tl-detail').filter((node) => getComputedStyle(node).textOverflow === 'ellipsis').length, \
               names: [...document.querySelectorAll('.dbb-tl-name')].filter((node) => getComputedStyle(node).textOverflow !== 'ellipsis').length \
             } })()",
        )
        .await;

    assert_eq!(got["reaching"], 0.0, "a name column reaches its bars");
    assert_eq!(got["open"], 0.0, "a name column lets content spill out");
    assert!(got["details"] > 0.0 && got["details"] == got["ellipsis"], "{got:?}");
    assert_eq!(got["names"], 0.0, "{got:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_row_with_timed_children_shows_self_time_after_its_duration_unless_it_rounds_to_zero() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;

    let selves: Vec<(String, String)> = fixture
        .eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [row.querySelector('.dbb-tl-name').textContent, \
             row.querySelector('.dbb-tl-self')?.textContent ?? '']).filter(([, text]) => text)",
        )
        .await;

    assert_eq!(
        selves,
        [
            ("Handler", "self 31ms"),
            ("slow work", "self 84ms"),
            ("render rows", "self 15ms"),
            ("notify", "self 19ms"),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
    );
    let order: bool = fixture
        .eval(
            "(() => { const time = document.querySelector('.dbb-tl-row[data-tip] .dbb-tl-self').parentElement; \
             return time.firstElementChild.classList.contains('dbb-tl-ms') && time.children[1].classList.contains('dbb-tl-self') && \
             getComputedStyle(time.children[1]).color !== getComputedStyle(time.firstElementChild).color })()",
        )
        .await;
    assert!(order, "self time comes after the duration in a lighter color");

    let tips: Vec<(String, bool)> = fixture
        .eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [row.querySelector('.dbb-tl-name').textContent, \
             [...row.querySelectorAll('.dbb-tip-source dt')].some((term) => term.textContent === 'Self time')]).filter(([name]) => ['Request', 'Handler', 'boot step'].includes(name))",
        )
        .await;
    assert_eq!(
        tips,
        [
            ("Request".to_owned(), false),
            ("Handler".to_owned(), true),
            ("boot step".to_owned(), false)
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_row_has_a_method_chip_a_status_chip_bold_request_and_the_route() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;

    let got: serde_json::Value = fixture
        .eval(
            "(() => { const label = document.querySelector('.dbb-tl-row[data-tip] .dbb-tl-label'); \
             return { chips: [...label.querySelectorAll('.dbb-tl-chip, .dbb-status')].map((chip) => chip.textContent), \
             name: label.querySelector('.dbb-tl-name').textContent, \
             bold: Number(getComputedStyle(label.querySelector('.dbb-tl-name')).fontWeight), \
             detail: label.querySelector('.dbb-tl-detail').textContent } })()",
        )
        .await;

    assert_eq!(got["chips"], serde_json::json!(["GET", "200"]));
    assert_eq!(got["name"], "Request");
    assert!(got["bold"].as_f64().unwrap() >= 600.0);
    assert_eq!(got["detail"], "/timeline");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_record_shows_its_kind_and_name_with_no_empty_chips() {
    let fixture = start().await;
    fixture
        .show_timeline_with("bottom", 0, serde_json::json!({}), "window.__asJob = true")
        .await;

    let got: serde_json::Value = fixture
        .eval(
            "(() => { const label = document.querySelector('.dbb-tl-row[data-tip] .dbb-tl-label'); \
             return { chips: label.querySelectorAll('.dbb-tl-chip, .dbb-status').length, \
             name: label.querySelector('.dbb-tl-name').textContent, detail: label.querySelector('.dbb-tl-detail').textContent } })()",
        )
        .await;

    assert_eq!(got["chips"], 0);
    assert_eq!(got["name"], "Job");
    assert_eq!(got["detail"], "App\\Jobs\\Ship");
}

#[tokio::test(flavor = "multi_thread")]
async fn rows_give_their_type_in_bold_first_and_the_detail_muted_after_it() {
    let fixture = start().await;
    fixture
        .show_timeline_with("bottom", 0, serde_json::json!({}), "window.__extras = true")
        .await;

    let rows: Vec<(String, String)> = fixture
        .eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [row.querySelector('.dbb-tl-name').textContent, \
             row.querySelector('.dbb-tl-label .dbb-tl-detail')?.textContent ?? ''])",
        )
        .await;
    for want in [
        ("Query", "select 1"),
        ("Query", "pragma user_version"),
        ("HTTP", "GET https://api.example.com/users 200"),
        ("View", "welcome"),
        ("View", "footer"),
        ("Cache", "key written · memory"),
        ("Handler", "app::timeline"),
        ("Middleware", "before"),
        ("Middleware", "after"),
    ] {
        assert!(
            rows.contains(&(want.0.to_owned(), want.1.to_owned())),
            "got {rows:?}, want {want:?}"
        );
    }
    let style: serde_json::Value = fixture
        .eval(
            "(() => { const row = [...document.querySelectorAll('.dbb-tl-row[data-tip]')].find((row) => row.querySelector('.dbb-tl-name').textContent === 'Query'); \
             const name = getComputedStyle(row.querySelector('.dbb-tl-name')); const detail = getComputedStyle(row.querySelector('.dbb-tl-detail')); \
             return { bold: Number(name.fontWeight), normal: Number(detail.fontWeight), mono: /mono/i.test(detail.fontFamily), muted: name.color !== detail.color } })()",
        )
        .await;
    assert!(
        style["bold"].as_f64().unwrap() >= 600.0 && style["normal"].as_f64().unwrap() < 600.0,
        "{style}"
    );
    assert_eq!(style["mono"], true);
    assert_eq!(style["muted"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_repeated_items_summary_groups_by_the_full_detail_and_not_by_type_or_phase() {
    let fixture = start().await;
    fixture
        .show_timeline_with(
            "bottom",
            0,
            serde_json::json!({}),
            "window.__extras = true; window.__repeatedPhases = true",
        )
        .await;

    let repeats: Vec<String> = fixture
        .eval("[...document.querySelectorAll('.dbb-tl-repeats .dbb-tl-name')].map((name) => name.textContent)")
        .await;

    assert_eq!(repeats, ["Query select 1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_header_says_span_and_counts_every_row_even_when_a_row_is_collapsed() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    let header = "[...document.querySelector('.dbb-tl-axis .dbb-tl-label').children].map((part) => part.textContent)";

    assert_eq!(fixture.eval::<Vec<String>>(header).await, ["Span", "14 rows"]);
    fixture.toggle("slow work").await;
    assert_eq!(fixture.row_names().await.len(), 9);
    assert_eq!(fixture.eval::<Vec<String>>(header).await, ["Span", "14 rows"]);
    let sides: bool = fixture
        .eval(
            "(() => { const label = document.querySelector('.dbb-tl-axis .dbb-tl-label'); \
             return label.children[0].getBoundingClientRect().left < label.children[1].getBoundingClientRect().left })()",
        )
        .await;
    assert!(sides, "Span sits left of the row count");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_selects_one_row_and_a_second_click_escape_or_a_new_record_clears_it() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;
    assert!(fixture.selected().await.is_empty());

    fixture.click_row("boot step").await;
    assert_eq!(fixture.selected().await, ["boot step"]);
    fixture.click_row("notify").await;
    assert_eq!(fixture.selected().await, ["notify"]);
    fixture.click_row("notify").await;
    assert!(fixture.selected().await.is_empty());

    fixture.click_row("boot step").await;
    fixture.press_escape().await;
    assert!(fixture.selected().await.is_empty(), "Escape keeps the selection");

    fixture.toggle("slow work").await;
    assert!(
        fixture.selected().await.is_empty(),
        "the collapse toggle selects the row"
    );

    let key = fixture.row_key("last step").await;
    fixture
        .eval::<bool>(&format!(
            r#"(document.querySelector('[data-focus-key="{key}"]').focus(), true)"#
        ))
        .await;
    fixture.press("Enter", 13).await;
    assert_eq!(fixture.selected().await, ["last step"]);

    fixture.render_again().await;
    assert_eq!(
        fixture.selected().await,
        ["last step"],
        "a re-render drops the selection"
    );
    fixture.zoom(2).await;
    assert_eq!(fixture.selected().await, ["last step"], "a zoom drops the selection");

    fixture.eval::<bool>("(fetch('/timeline'), true)").await;
    fixture
        .wait_for("document.querySelectorAll('.dbb-tl-row[data-tip]').length > 0 && !document.querySelector('.dbb-tl-row.is-selected')")
        .await;
    assert!(
        fixture.selected().await.is_empty(),
        "the selection moved to another record"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selected_row_is_tinted_across_its_name_and_its_bar_is_outlined_in_both_themes() {
    let fixture = start().await;
    for theme in ["light", "dark"] {
        fixture
            .show_timeline_with("bottom", 0, serde_json::json!({ "theme": theme }), "")
            .await;
        fixture.click_row("boot step").await;
        let got: HashMap<String, f64> = fixture.eval(CONTRAST).await;

        assert_eq!(got["tinted"], 1.0, "the name column is not tinted in {theme}");
        assert_eq!(got["same"], 1.0, "the tint stops at the name column in {theme}");
        assert_eq!(got["outlined"], 1.0, "the bar has no outline in {theme}");
        assert!(got["text"] >= 7.0, "got a text contrast of {} in {theme}", got["text"]);
        assert!(
            got["muted"] >= 3.0,
            "got an icon contrast of {} in {theme}",
            got["muted"]
        );
        assert!(
            got["outline"] >= 3.0,
            "got an outline contrast of {} in {theme}",
            got["outline"]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn time_marks_are_1_2_or_5_times_a_power_of_ten_80px_apart_with_grid_lines_on_them() {
    let fixture = start().await;
    for (dock, width) in [("bottom", 0), ("right", 440)] {
        fixture.show_timeline(dock, width).await;
        for zoom in [1, 2, 4, 8] {
            fixture.zoom(zoom).await;
            let got: serde_json::Value = fixture
                .eval(
                    "(() => { \
                     const track = document.querySelector('.dbb-tl-axis .dbb-tl-track'); \
                     const box = track.getBoundingClientRect(); \
                     const marks = [...track.children].map((mark) => ({ text: mark.textContent, left: parseFloat(mark.style.left) / 100 * box.width, rect: mark.getBoundingClientRect() })); \
                     const value = (text) => parseFloat(text) * (text.endsWith('ms') ? 1 : 1000); \
                     const line = getComputedStyle(document.querySelector('.dbb-tl-row:not(.dbb-tl-axis) .dbb-tl-track')); \
                     return { \
                       values: marks.map((mark) => value(mark.text)), \
                       gaps: marks.slice(1).map((mark, index) => mark.left - marks[index].left), \
                       overlapping: marks.slice(1).filter((mark, index) => mark.rect.left < marks[index].rect.right).length, \
                       cut: marks.filter((mark) => mark.rect.left < box.left - 0.5 || mark.rect.right > box.right + 0.5).length, \
                       grid: parseFloat(line.backgroundSize) / 100 * box.width, \
                       origin: line.backgroundPosition \
                     } })()",
                )
                .await;

            let values: Vec<f64> = got["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let step = values[1] - values[0];
            let mantissa = step / 10_f64.powf(step.log10().floor());
            assert!(
                [1.0, 2.0, 5.0, 10.0].iter().any(|want| (mantissa - want).abs() < 1e-6),
                "got marks {values:?} at {zoom}x in the {dock} dock {width}"
            );
            for pair in values.windows(2) {
                assert!((pair[1] - pair[0] - step).abs() < 1e-6, "{values:?}");
            }
            for gap in got["gaps"].as_array().unwrap() {
                let gap = gap.as_f64().unwrap();
                assert!(
                    gap >= 79.5,
                    "got marks {gap}px apart at {zoom}x in the {dock} dock {width}"
                );
                assert!(
                    (gap - got["grid"].as_f64().unwrap()).abs() <= 0.5,
                    "grid lines are not on the marks: {got}"
                );
            }
            assert_eq!(got["values"][0], 0.0);
            assert_eq!(
                got["overlapping"], 0,
                "labels overlap at {zoom}x in the {dock} dock {width}: {got}"
            );
            assert_eq!(
                got["cut"], 0,
                "labels are cut at {zoom}x in the {dock} dock {width}: {got}"
            );
            assert!(
                got["origin"].as_str().unwrap().starts_with("0%") || got["origin"].as_str().unwrap().starts_with("0px"),
                "{got}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn middleware_and_handler_rows_nest_the_work_they_contain_and_never_get_slowest_or_a_repeat_line() {
    let fixture = start().await;
    fixture
        .show_timeline_with("bottom", 0, serde_json::json!({}), "window.__repeatedPhases = true")
        .await;

    let rows: Vec<(usize, String, String, String)> = fixture
        .eval(
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => [row.querySelectorAll('.dbb-tl-guide').length, \
             row.querySelector('.dbb-tl-name').textContent, row.querySelector('.dbb-tl-label .dbb-tl-detail')?.textContent ?? '', \
             row.querySelector('.dbb-tl-icon').className])",
        )
        .await;
    let find = |name: &str| rows.iter().filter(|row| row.1 == name).collect::<Vec<_>>();

    assert_eq!(find("Middleware").len(), 2);
    assert!(
        find("Middleware")
            .iter()
            .all(|row| row.0 == 1 && row.2 == "before" && row.3.contains("is-middleware"))
    );
    assert_eq!(
        (find("Handler")[0].0, find("Handler")[0].2.as_str()),
        (1, "app::timeline")
    );
    assert!(find("Handler")[0].3.contains("is-handler"));
    assert_eq!(find("boot step")[0].0, 2);
    assert_eq!(find("slow work")[0].0, 2);
    assert_eq!(find("prepare rows")[0].0, 3);

    let badges: Vec<String> = fixture
        .eval("[...document.querySelectorAll('.dbb-tl-row:has(.dbb-tl-slowest) .dbb-tl-name')].map((name) => name.textContent)")
        .await;
    assert_eq!(badges, ["slow work"]);
    let repeats: Vec<String> = fixture
        .eval("[...document.querySelectorAll('.dbb-tl-repeats .dbb-tl-name')].map((name) => name.textContent)")
        .await;
    assert_eq!(repeats, ["Query select 1"]);
    let legend: Vec<String> = fixture
        .eval("[...document.querySelectorAll('.dbb-tl-legend span')].map((item) => item.textContent)")
        .await;
    assert!(
        legend.contains(&"Middleware".to_owned()) && legend.contains(&"Handler".to_owned()),
        "{legend:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handler_tooltip_lists_the_middleware_inside_it_escaped_and_an_old_record_still_renders() {
    let fixture = start().await;
    fixture.show_timeline("bottom", 0).await;

    let tip: serde_json::Value = fixture
        .eval(
            "(() => { const row = [...document.querySelectorAll('.dbb-tl-row[data-tip]')].find((row) => row.querySelector('.dbb-tl-name').textContent === 'Handler'); \
             const source = row.querySelector('.dbb-tip-source'); \
             const terms = [...source.querySelectorAll('dt')].map((term) => term.textContent); \
             return { terms, includes: source.querySelectorAll('dd')[terms.indexOf('Includes middleware')]?.textContent, injected: source.querySelectorAll('throttle').length, \
             others: [...document.querySelectorAll('.dbb-tl-row[data-tip]')].filter((other) => other !== row).filter((other) => other.querySelector('.dbb-tip-source').textContent.includes('Includes middleware')).length } })()",
        )
        .await;
    assert_eq!(tip["includes"], "app::Audit, app::<Throttle>");
    assert_eq!(tip["injected"], 0);
    assert_eq!(tip["others"], 0, "only the handler lists middleware");

    fixture
        .show_timeline_with("bottom", 0, serde_json::json!({}), "window.__noPhases = true")
        .await;
    let names = fixture.row_names().await;
    assert_eq!(names[0], "Request");
    assert!(
        !names.contains(&"Handler".to_owned()) && !names.contains(&"Middleware".to_owned()),
        "{names:?}"
    );
    assert!(names.contains(&"boot step".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duration_in_the_name_column_is_whole_or_absent_and_never_clipped_or_over_other_text() {
    let fixture = start().await;
    for (dock, width, names) in [
        ("bottom", 0, 160),
        ("right", 280, 160),
        ("right", 420, 160),
        ("bottom", 0, 220),
    ] {
        fixture
            .show_timeline_with(
                dock,
                width,
                serde_json::json!({ "timelineNames": names }),
                "window.__extras = true",
            )
            .await;
        fixture.zoom(1).await;
        let got: serde_json::Value = fixture
            .eval(
                "(() => { \
                 const inside = (inner, outer) => inner.left >= outer.left - 0.5 && inner.right <= outer.right + 0.5; \
                 const apart = (a, b) => a.right <= b.left + 0.5 || b.right <= a.left + 0.5; \
                 const rows = [...document.querySelectorAll('.dbb-tl-row[data-tip]')].filter((row) => row.querySelector('.dbb-tl-label .dbb-tl-time')); \
                 const shown = (node) => node && getComputedStyle(node).display !== 'none'; \
                 return { \
                   rows: rows.map((row) => row.querySelector('.dbb-tl-name').textContent), \
                   clipped: rows.filter((row) => { const label = row.querySelector('.dbb-tl-label'); const time = row.querySelector('.dbb-tl-time'); \
                     return shown(time) && !inside(time.getBoundingClientRect(), label.getBoundingClientRect()); }).map((row) => row.querySelector('.dbb-tl-name').textContent), \
                   half: rows.filter((row) => { const ms = row.querySelector('.dbb-tl-ms'); \
                     return shown(row.querySelector('.dbb-tl-time')) && ms.scrollWidth > ms.clientWidth; }).length, \
                   overlapping: rows.filter((row) => { const time = row.querySelector('.dbb-tl-time'); \
                     return shown(time) && [...row.querySelectorAll('.dbb-tl-label > :is(.dbb-tl-name, .dbb-tl-detail, .dbb-tl-driver, .dbb-tl-chip, .dbb-status)')] \
                       .filter(shown).some((part) => !apart(part.getBoundingClientRect(), time.getBoundingClientRect())); }).length, \
                   request: (() => { const row = document.querySelector('.dbb-tl-row[data-tip]'); const time = row.querySelector('.dbb-tl-time'); \
                     return { shown: shown(time), text: time.querySelector('.dbb-tl-ms').textContent, name: row.querySelector('.dbb-tl-name').textContent.length } })() \
                 } })()",
            )
            .await;

        let at = format!("in the {dock} dock {width} with a {names}px column");
        assert_eq!(
            got["clipped"],
            serde_json::json!([]),
            "a duration is clipped {at}: {got}"
        );
        assert_eq!(got["half"], 0, "a duration is cut {at}: {got}");
        assert_eq!(got["overlapping"], 0, "text sits over a duration {at}: {got}");
        assert_eq!(
            got["request"]["shown"], true,
            "the Request duration is gone {at}: {got}"
        );
        assert_eq!(got["request"]["text"], "200ms", "{at}: {got}");
        assert!(got["request"]["name"].as_u64().unwrap() >= 4, "{at}: {got}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_detail_is_cut_before_its_type_label_at_any_column_width_and_depth() {
    let fixture = start().await;
    for names in [292, 160] {
        fixture
            .show_timeline_with(
                "bottom",
                0,
                serde_json::json!({ "timelineNames": names }),
                "window.__longSql = true",
            )
            .await;

        let got: serde_json::Value = fixture
            .eval(
                "(() => { \
                 const rows = [...document.querySelectorAll('.dbb-tl-row[data-tip]')].filter((row) => row.querySelector('.dbb-tl-name').textContent === 'Query'); \
                 const cut = (node) => node.scrollWidth > node.clientWidth; \
                 const short = (node) => { const range = document.createRange(); range.selectNodeContents(node); return range.getBoundingClientRect().width > node.getBoundingClientRect().width + 0.01; }; \
                 return { \
                   rows: rows.length, \
                   depths: rows.map((row) => row.querySelectorAll('.dbb-tl-guide').length), \
                   labelsCut: rows.filter((row) => cut(row.querySelector('.dbb-tl-name')) || short(row.querySelector('.dbb-tl-name'))).length, \
                   detailsCut: rows.filter((row) => cut(row.querySelector('.dbb-tl-detail'))).length \
                 } })()",
            )
            .await;

        assert_eq!(got["rows"], 3, "{got}");
        assert!(
            got["depths"]
                .as_array()
                .unwrap()
                .iter()
                .any(|depth| depth.as_u64().unwrap() >= 3),
            "{got}"
        );
        assert_eq!(
            got["labelsCut"], 0,
            "the Query label is cut with a {names}px column: {got}"
        );
        assert_eq!(
            got["detailsCut"], 3,
            "the detail is not what gets the ellipsis with a {names}px column: {got}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_row_with_a_long_label_and_a_long_detail_stays_inside_a_160px_column_and_keeps_some_label() {
    let fixture = start().await;
    fixture
        .show_timeline_with(
            "bottom",
            0,
            serde_json::json!({ "timelineNames": 160 }),
            "window.__longAi = true; window.__longSql = true",
        )
        .await;

    let got: serde_json::Value = fixture
        .eval(
            "(() => { \
             const rows = [...document.querySelectorAll('.dbb-tl-row[data-tip]')]; \
             const label = (row) => row.querySelector('.dbb-tl-label'); \
             const spill = (row) => [...label(row).children].filter((part) => getComputedStyle(part).display !== 'none' && part.getBoundingClientRect().right > label(row).getBoundingClientRect().right + 0.5); \
             const long = rows.filter((row) => row.querySelector('.dbb-tl-name').textContent.length > 20); \
             return { \
               long: long.length, \
               spilling: rows.filter((row) => spill(row).length).map((row) => row.querySelector('.dbb-tl-name').textContent), \
               shortened: long.filter((row) => row.querySelector('.dbb-tl-name').scrollWidth > row.querySelector('.dbb-tl-name').clientWidth).length, \
               kept: Math.min(...long.map((row) => row.querySelector('.dbb-tl-name').getBoundingClientRect().width)), \
               ellipsis: long.filter((row) => getComputedStyle(row.querySelector('.dbb-tl-name')).textOverflow === 'ellipsis').length \
             } })()",
        )
        .await;

    assert_eq!(got["long"], 2, "{got}");
    assert_eq!(
        got["spilling"],
        serde_json::json!([]),
        "content leaves the 160px column: {got}"
    );
    assert_eq!(got["shortened"], 2, "a long label is not shortened: {got}");
    assert_eq!(got["ellipsis"], 2, "{got}");
    assert!(
        got["kept"].as_f64().unwrap() >= 20.0,
        "the label keeps no characters: {got}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_rendered_twice_shows_the_data_and_parameter_count_of_the_render_that_has_them() {
    let fixture = start().await;
    fixture
        .show_timeline_with("bottom", 1200, serde_json::json!({}), "window.__sameView = true")
        .await;

    fixture.click(r#"[data-tab="views"]"#).await;
    fixture
        .wait_for("!!document.querySelector('#laravel-debugbar .dbb-table .dbb-json')")
        .await;

    let row: String = fixture
        .eval("document.querySelector('#laravel-debugbar .dbb-table tr').textContent")
        .await;
    assert!(row.contains("orders.index"), "{row}");
    assert!(row.contains("×2"), "{row}");
    assert!(row.contains("2 params"), "{row}");
    assert!(row.contains("total"), "{row}");
    assert!(row.contains("<img src=x>"), "{row}");
}

#[tokio::test(flavor = "multi_thread")]
async fn views_without_a_known_name_keep_one_row_for_each_line_that_rendered_them() {
    let fixture = start().await;
    fixture
        .show_timeline_with("bottom", 1200, serde_json::json!({}), "window.__unnamedViews = true")
        .await;

    fixture.click(r#"[data-tab="views"]"#).await;
    fixture
        .wait_for(
            "!!document.querySelector('#laravel-debugbar .dbb-table') && !document.querySelector('.dbb-timeline')",
        )
        .await;

    let files: Vec<String> = fixture
        .eval("[...document.querySelectorAll('#laravel-debugbar .dbb-table .dbb-sub')].map((file) => file.textContent.trim())")
        .await;
    assert_eq!(files, ["handlers/orders.go:45", "handlers/reports.go:12"]);
}
