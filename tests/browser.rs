#[allow(dead_code)]
mod common;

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

async fn fixture_page() -> impl IntoResponse {
    let vue_file = app_root().join("resources/js/Card.vue");
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        FIXTURE.replace("VUE_FILE", &serde_json::to_string(&vue_file).unwrap()),
    )
}

async fn start() -> Fixture {
    let root = app_root();
    let directory = root.join(format!("storage-{}", unique()));
    let app = common::configure()
        .with_envs([
            ("DEBUGBAR_STORAGE", "file"),
            ("DEBUGBAR_STORAGE_PATH", directory.to_str().unwrap()),
        ])
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/fixture", fixture_page);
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
