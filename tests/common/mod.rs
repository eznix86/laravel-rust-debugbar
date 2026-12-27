use laravel::config::database::{ConnectionConfig, Database};
use laravel::foundation::ApplicationBuilder;
use laravel::http::header;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::DebugbarServiceProvider;
pub use serde_json::Value;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("DB_CONNECTION", "sqlite"),
            ("DEBUGBAR_ENABLED", "true"),
            ("DEBUGBAR_STORAGE", "memory"),
            ("DEBUGBAR_SLOW_QUERY_MS", "0"),
        ])
        .with_providers(|providers| {
            providers.add(DebugbarServiceProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<Database>()
                .add_connection("sqlite", ConnectionConfig::new("sqlite::memory:"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/page", page);
                route.get("/data", data);
                route.get("/bound", bound);
                route.get("/inertia", inertia_page);
                route.get("/insert", insert);
                crate::common::extra_routes(route);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}

pub fn configure_with<const N: usize>(envs: [(&str, &str); N]) -> ApplicationBuilder {
    configure().with_envs(envs)
}

pub fn sqlite_file(name: &str) -> std::path::PathBuf {
    let file = std::env::temp_dir().join(format!("debugbar-{name}-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&file);
    file
}

pub fn sqlite_app(file: &std::path::Path) -> ApplicationBuilder {
    let url = format!("sqlite://{}?mode=rwc", file.display());

    configure_with([("DEBUGBAR_STORAGE", "database")]).with_config(move |config, _| {
        config
            .section_mut::<Database>()
            .add_connection("sqlite", ConnectionConfig::new(url.as_str()));
    })
}

pub async fn page() -> laravel::Result<impl IntoResponse> {
    select_one().await?;
    select_one().await?;

    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        "<html><body><h1>Hello</h1></body></html>",
    ))
}

pub async fn data() -> laravel::Result<Json<serde_json::Value>> {
    laravel_rust_debugbar::measure("slow part", select_one()).await?;

    Ok(Json(json!({ "ok": true })))
}

pub async fn bound() -> laravel::Result<&'static str> {
    let connection = laravel::db::default_connection()?;
    connection.query("select ?").bind(1).scalar::<i64>().await?;
    connection.query("select ?").bind(2).scalar::<i64>().await?;
    connection.query("select ? + 1").bind_visible(3).scalar::<i64>().await?;
    connection.query("select ? + 1").bind_visible(3).scalar::<i64>().await?;

    Ok("ok")
}

pub async fn inertia_page() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::HeaderName::from_static("x-team"), "blue"),
        ],
        r#"<html><body><script data-page="app" type="application/json">{"component":"Users\/Show","props":{"user":{"name":"Taylor"}}}</script></body></html>"#,
    )
}

pub async fn redirect_with_token(session: Session) -> impl IntoResponse {
    session.put("url.intended", "http://localhost/admin?token=abc");
    session.put("_previous.url", "http://localhost/cart?token=abc&tab=1");

    (
        laravel::http::StatusCode::FOUND,
        [(header::LOCATION, "/page?token=abc&tab=1#top")],
    )
}

pub const TWO_FACTOR_SECRETS: [&str; 4] = ["JBSWY3DPEHPK3PXP", "<svg>qr</svg>", "rec-1111", "7|plain"];

pub fn two_factor_props() -> serde_json::Value {
    let [key, qr_code, recovery_code, token] = TWO_FACTOR_SECRETS;

    json!({
        "setup": { "qrCode": qr_code, "key": key },
        "recoveryCodes": [recovery_code],
        "token": token,
        "team": "blue",
    })
}

pub async fn two_factor() -> impl IntoResponse {
    let page = json!({ "component": "Settings/TwoFactor", "props": two_factor_props() });

    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        format!(
            r#"<html><body><script data-page="app" type="application/json">{}</script></body></html>"#,
            page.to_string().replace('/', "\\/")
        ),
    )
}

pub async fn insert() -> laravel::Result<&'static str> {
    let connection = laravel::db::default_connection()?;
    connection
        .query("create table if not exists notes (body text)")
        .statement()
        .await?;
    connection.query("select 1").scalar::<i64>().await?;

    Ok("ok")
}

pub async fn select_one() -> laravel::Result<()> {
    laravel::db::default_connection()?
        .query("select 1")
        .scalar::<i64>()
        .await?;

    Ok(())
}

pub async fn record_id(app: &Application, path: &str) -> String {
    app.get(path).await.header("x-debugbar-id").unwrap().to_owned()
}

pub async fn record_from(app: &Application, response: &TestResponse) -> Value {
    let id = response.header("x-debugbar-id").unwrap();
    app.get(format!("/_debugbar/requests/{id}")).await.json()
}

pub async fn record_of(app: &Application, path: &str) -> Value {
    let id = record_id(app, path).await;
    app.get(format!("/_debugbar/requests/{id}")).await.json()
}

pub fn strings<'a>(value: &'a Value, field: &str) -> Vec<&'a str> {
    value[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect()
}

pub async fn notify() -> laravel::Result<&'static str> {
    let message = laravel::mail::Message::new().subject("Shipped").text("On its way");
    laravel::mail::to("taylor@example.com").send(message).await?;
    laravel::sms::to("+15555550123").send("Your order shipped").await?;
    laravel::broadcast::public("orders")
        .send_now("OrderShipped", json!({ "order": 42 }))
        .via("log")
        .await?;

    Ok("sent")
}

pub fn extra_routes(route: &mut laravel::routing::Router) {
    route.get("/notify", notify);
    route.get("/api", api);
    route.get("/failing", failing);
    route.get("/redirect", redirect);
    route.get("/disabled", disabled);
    route.get("/enabled", enabled);
    route.post("/form", form);
    route.get("/remember", remember);
    route.get("/session", session);
    route.get("/person", person);
    route.get("/stream", stream);
    route.get("/allocate", allocate);
    route.post("/everything", everything);
    route.get("/logged", logged);
    route.get("/two-factor", two_factor);
    route.get("/redirect-with-token", redirect_with_token);
}

pub async fn logged() -> laravel::Result<&'static str> {
    select_one().await?;
    laravel_rust_debugbar::message("orders", "Order shipped");

    Ok("logged")
}

pub async fn everything(session: Session) -> laravel::Result<impl IntoResponse> {
    select_one().await?;
    laravel_rust_debugbar::message("orders", "Order shipped");
    laravel_rust_debugbar::measure("work", async {}).await;
    laravel_rust_debugbar::add_error(&std::io::Error::other("disk is full"));
    session.put("cart", json!(["book"]));
    laravel::cache::put("color", &"blue", laravel::time::ToSpan::minutes(5)).await?;
    notify().await?;

    Ok(inertia_page().await)
}

pub async fn allocate() -> String {
    let buffer = vec![1_u8; 8 * 1024 * 1024];
    tokio::task::yield_now().await;
    buffer.iter().map(|byte| u64::from(*byte)).sum::<u64>().to_string()
}

pub async fn stream() -> laravel::http::Response {
    let chunks = futures_util::stream::unfold(0, |sent| async move {
        if sent == 2 {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        Some((Ok::<_, std::io::Error>(format!("chunk {sent};")), sent + 1))
    });

    laravel::http::Response::from_http(axum::http::Response::new(axum::body::Body::from_stream(chunks)))
}

pub async fn person() -> laravel::Result<&'static str> {
    let connection = laravel::db::default_connection()?;
    connection
        .query("drop table if exists debugbar_people")
        .statement()
        .await?;
    connection
        .query("create table debugbar_people (id int primary key, name varchar(50))")
        .statement()
        .await?;
    connection
        .query("create index debugbar_people_name on debugbar_people (name)")
        .statement()
        .await?;
    connection
        .query("select name from debugbar_people where name = ?")
        .bind("taylor")
        .select()
        .await?;

    Ok("ok")
}

pub async fn api() -> laravel::Result<Json<Value>> {
    laravel_rust_debugbar::dump(&json!({ "order": 42 }));
    laravel_rust_debugbar::message("orders", "Order shipped");
    laravel_rust_debugbar::start_measure("work");
    laravel_rust_debugbar::stop_measure("work");
    laravel_rust_debugbar::measure_with("import", [("rows", 3)], async {}).await;
    laravel_rust_debugbar::add_error(&std::io::Error::other("disk is full"));
    laravel_rust_debugbar::collect("orders", &json!({ "id": 42 }));

    Ok(Json(json!({ "ok": true })))
}

pub async fn failing() -> laravel::Result<&'static str> {
    Err(laravel::Error::msg("the payment gateway timed out"))
}

pub async fn redirect() -> Redirect {
    Redirect::to("/page")
}

pub async fn disabled() -> impl IntoResponse {
    laravel_rust_debugbar::disable();
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        "<html><body>Hidden</body></html>",
    )
}

pub async fn enabled() -> &'static str {
    laravel_rust_debugbar::enable();
    "on"
}

pub async fn form(request: Request) -> &'static str {
    let _ = request;
    "saved"
}

pub async fn remember() -> laravel::Result<&'static str> {
    laravel::cache::put("color", &"blue", laravel::time::ToSpan::minutes(5)).await?;
    Ok("remembered")
}

pub async fn session(session: Session) -> &'static str {
    session.put("cart", json!(["book"]));
    session.put("api_token", "secret");
    session.put("password", "hunter2");
    session.put("password_hash_web", "$2y$10$abc");
    session.put("_previous", json!({ "url": "http://localhost/cart" }));
    session.put("profile", json!({ "name": "Ada", "api_key": "k-123" }));
    session.put("auth.two_factor_setup", json!({ "account": "ada@example.com" }));
    "stored"
}
