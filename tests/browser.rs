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
    'format a row': [41, 10], 'notify': [160, 20], 'last step': [190, 10],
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
    for (const measure of record.measures) [measure.start_ms, measure.duration_ms] = times[measure.label];
    record.queries.forEach((query, index) => ([query.start_ms, query.duration_ms] = queries[index]));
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
        let saved =
            serde_json::json!({ "view": "open", "tab": "timeline", "dock": dock, "width": width, "height": 600 })
                .to_string();
        let saved = serde_json::to_string(&saved).unwrap();
        self.eval::<bool>(&format!("(localStorage.setItem('laravel-debugbar', {saved}), true)"))
            .await;
        step(
            "pin the recorded times",
            self.page.evaluate_on_new_document(PINNED_TIMES),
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
async fn in_the_side_dock_a_timeline_label_sits_above_its_track_and_the_timeline_does_not_scroll_sideways() {
    let fixture = start().await;
    for width in [440_u32, 280] {
        fixture
            .show_bar("timeline", "right", width, ".dbb-tl-row .dbb-tl-bar")
            .await;

        let got: HashMap<String, serde_json::Value> = fixture
            .eval(
                "(() => { \
                 const body = document.querySelector('.dbb-body'); \
                 const rows = [...document.querySelectorAll('.dbb-tl-row:not(.dbb-tl-axis)')]; \
                 return { \
                   dock: document.getElementById('laravel-debugbar').getBoundingClientRect().width, \
                   scrolls: body.scrollWidth > body.clientWidth, \
                   overlapping: rows.filter((row) => { \
                     const label = row.querySelector('.dbb-tl-label').getBoundingClientRect(); \
                     const track = row.querySelector('.dbb-tl-track').getBoundingClientRect(); \
                     return label.bottom > track.top + 0.5; \
                   }).length, \
                   rows: rows.length \
                 } })()",
            )
            .await;

        let number = |name: &str| got[name].as_f64().unwrap();
        assert!(
            (number("dock") - f64::from(width)).abs() <= 1.0 && number("rows") >= 3.0,
            "got a dock {} wide with {} rows, want {width} wide with timeline rows",
            number("dock"),
            number("rows")
        );
        assert_eq!(
            number("overlapping"),
            0.0,
            "labels overlapping their track at {width}px"
        );
        assert_eq!(got["scrolls"], false, "the timeline scrolls sideways at {width}px");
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

const DURATIONS: &str = r#"(() => [...document.querySelectorAll('.dbb-tl-row[data-tip]')].map((row) => {
  const box = (selector) => row.querySelector(selector).getBoundingClientRect();
  const time = row.querySelector('.dbb-tl-time');
  const text = time.getBoundingClientRect();
  const holder = time.parentElement.getBoundingClientRect();
  const bar = box('.dbb-tl-bar');
  return {
    name: row.querySelector('.dbb-tl-name').textContent,
    side: time.parentElement.classList.contains('dbb-tl-label') ? 'name' : text.left >= bar.right ? 'right' : text.right <= bar.left ? 'left' : 'on the bar',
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

#[tokio::test(flavor = "multi_thread")]
async fn the_timeline_fits_its_width_at_1x_and_scrolls_sideways_only_when_zoomed() {
    let fixture = start().await;
    let overflow = "(() => { const scroller = document.querySelector('.dbb-tl-scroll'); \
                    return scroller.scrollWidth - scroller.clientWidth })()";
    for (dock, width) in [("bottom", 0), ("right", 440), ("right", 280)] {
        fixture.show_timeline(dock, width).await;
        let fits: f64 = fixture.eval(overflow).await;
        assert!(fits <= 0.0, "got {fits}px of overflow at 1x in the {dock} dock {width}");

        fixture.zoom(4).await;
        let zoomed: f64 = fixture.eval(overflow).await;
        assert!(
            zoomed > 300.0,
            "got {zoomed}px of overflow at 4x in the {dock} dock {width}"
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
             const hit = document.elementFromPoint(request.right - 4, request.top + request.height / 2); \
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
    for (dock, width) in [("bottom", 0), ("right", 280)] {
        fixture.show_timeline(dock, width).await;
        for zoom in [1, 4, 1] {
            fixture.zoom(zoom).await;
            let rows: Vec<Placed> = fixture.eval(DURATIONS).await;
            let side = |name: &str| rows.iter().find(|row| row.name == name).unwrap().side.clone();
            assert_eq!(side("boot step"), "right", "at {zoom}x in {dock} {rows:?}");
            assert_eq!(side("last step"), "left", "at {zoom}x in {dock}");
            assert_eq!(side("Request"), "name", "at {zoom}x in {dock}");
            assert!(
                rows.iter().all(|row| !row.cut && row.side != "on the bar"),
                "at {zoom}x in {dock} got {rows:?}"
            );
        }
    }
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
    let inside = ["prepare rows", "render rows", "format a row", "select 1"];
    let outside: Vec<String> = all
        .iter()
        .filter(|name| !inside.contains(&name.as_str()))
        .cloned()
        .collect();
    assert_eq!(all.len(), outside.len() + 5, "{all:?}");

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
            "[...document.querySelectorAll('.dbb-tl-row[data-tip]')].filter((row) => row.querySelector('.dbb-tl-label .dbb-tl-driver')) \
             .map((row) => row.querySelector('.dbb-tl-name').textContent + ': ' + row.querySelector('.dbb-tl-label .dbb-tl-driver').textContent)",
        )
        .await;

    for want in [
        "Mail: log",
        "Notification: sms · log",
        "Broadcast: log",
        "Cache key written: memory",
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
