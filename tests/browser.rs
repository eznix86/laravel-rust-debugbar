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
use laravel_rust_debugbar::{Annotation, AnnotationStatus, FileStorage, Storage as _};
use serde::de::DeserializeOwned;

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

async fn start() -> Fixture {
    let root = app_root();
    let directory = root.join(format!("storage-{}", unique()));
    let app = common::configure()
        .with_envs([
            ("DEBUGBAR_STORAGE", "file"),
            ("DEBUGBAR_STORAGE_PATH", directory.to_str().unwrap()),
            ("APP_DEBUG", "true"),
        ])
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/fixture", fixture_page);
                route.get("/failing", failing_page);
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
