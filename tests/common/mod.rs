use laravel::config::database::{ConnectionConfig, Database};
use laravel::foundation::ApplicationBuilder;
use laravel::http::header;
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

pub async fn record_of(app: &Application, path: &str) -> Value {
    let id = app.get(path).await.header("x-debugbar-id").unwrap().to_owned();
    app.get(format!("/_debugbar/requests/{id}")).await.json()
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
    route.get("/redirect", redirect);
    route.get("/disabled", disabled);
    route.get("/enabled", enabled);
    route.post("/form", form);
    route.get("/remember", remember);
    route.get("/session", session);
    route.get("/person", person);
    route.get("/stream", stream);
    route.get("/allocate", allocate);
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
    "stored"
}
