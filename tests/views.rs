#[allow(dead_code)]
mod common;

use common::*;
use laravel::testing::prelude::*;
use laravel::view::{Engine, Html, Template, data, view};
use laravel_rust_debugbar::MessagesLayer;
use tracing_subscriber::layer::SubscriberExt as _;

fn logging(layer: MessagesLayer) -> tracing::subscriber::DefaultGuard {
    tracing::subscriber::set_default(tracing_subscriber::registry().with(layer))
}

struct Plain;

impl Engine for Plain {
    fn render(&self, template: &Template<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(template.source()?.to_string()))
    }
}

async fn with_data() -> impl IntoResponse {
    view(
        "t::page",
        data! { title => "Hello", user => json!({ "name": "Taylor", "password": "hunter2", "profile": { "api_key": "abc" }, "devices": [{ "name": "Phone", "password": "hunter3" }] }) },
    )
}

async fn two_factor_view() -> impl IntoResponse {
    let [key, qr_code, recovery_code, token] = TWO_FACTOR_SECRETS;

    view(
        "t::page",
        data! {
            setup => json!({ "qrCode": qr_code, "key": key }),
            recoveryCodes => vec![recovery_code],
            token => token,
            title => "Two factor",
        },
    )
}

async fn with_sub_view() -> laravel::Result<impl IntoResponse> {
    let partial = view("t::partial", data! { secret_row => 1 }).render()?;

    Ok(view("t::page", data! { title => "Hello" }).with_html("partial", partial))
}

async fn same_name_twice() -> laravel::Result<impl IntoResponse> {
    let _ = view("t::page", data! { title => "first" }).render()?;

    Ok(view("t::page", data! { title => "second" }))
}

async fn too_big() -> impl IntoResponse {
    view("t::page", data! { blob => "x".repeat(70 * 1024) })
}

async fn no_data() -> impl IntoResponse {
    view("t::page", data! {})
}

async fn inertia_root() -> impl IntoResponse {
    view("t::inertia", data! { page => json!({ "component": "Users/Show" }) })
}

async fn mixed() -> laravel::Result<impl IntoResponse> {
    let partial = view("t::partial", data! {}).render()?;

    Ok(view("u::page", data! { title => "Hello" }).with_html("partial", partial))
}

async fn json_only() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

fn app() -> Application {
    app_with([])
}

fn app_with<const N: usize>(envs: [(&str, &str); N]) -> Application {
    configure_with(envs)
        .with_views(|views, _| {
            views.engine("html", Plain).namespace("t", "tests/fixtures/views");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/with-data", with_data);
                route.get("/two-factor-view", two_factor_view);
                route.get("/with-sub-view", with_sub_view);
                route.get("/same-name", same_name_twice);
                route.get("/too-big", too_big);
                route.get("/no-data", no_data);
                route.get("/inertia-root", inertia_root);
                route.get("/json-only", json_only);
            });
        })
        .create()
}

fn views(record: &Value) -> Vec<Value> {
    record["activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "views")
        .cloned()
        .collect()
}

fn params(entry: &Value) -> Option<String> {
    entry["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field[0] == "params")
        .map(|field| field[1].as_str().unwrap().to_owned())
}

#[laravel::test]
async fn the_page_view_carries_the_data_the_handler_passed_and_its_parameter_count() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/with-data").await;
    let entries = views(&record);

    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0]["value"]["title"], "Hello");
    assert_eq!(entries[0]["value"]["user"]["name"], "Taylor");
    assert_eq!(params(&entries[0]).as_deref(), Some("2"));
}

#[laravel::test]
async fn sensitive_names_are_masked_at_every_depth_of_the_view_data_when_secrets_are_hidden() {
    let _logging = logging(MessagesLayer::default());
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let record = record_of(&app, "/with-data").await;
    let value = &views(&record)[0]["value"];

    assert_eq!(value["user"]["name"], "Taylor");
    assert_eq!(value["user"]["password"], "••••••");
    assert_eq!(value["user"]["profile"]["api_key"], "••••••");
    assert_eq!(value["user"]["devices"][0]["name"], "Phone");
    assert_eq!(value["user"]["devices"][0]["password"], "••••••");
    assert!(!value.to_string().contains("hunter2"));
}

#[laravel::test]
async fn two_factor_view_data_is_masked_when_secrets_are_hidden() {
    let _logging = logging(MessagesLayer::default());
    let app = app_with([("DEBUGBAR_HIDE_SECRETS", "true")]);

    let record = record_of(&app, "/two-factor-view").await;

    assert_eq!(
        views(&record)[0]["value"],
        json!({ "setup": "••••••", "recoveryCodes": "••••••", "token": "••••••", "title": "Two factor" })
    );
    for secret in TWO_FACTOR_SECRETS {
        assert!(!record.to_string().contains(secret), "{secret}");
    }
}

#[laravel::test]
async fn sensitive_names_are_shown_in_the_view_data_by_default() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/with-data").await;
    let value = &views(&record)[0]["value"];

    assert_eq!(value["user"]["password"], "hunter2");
    assert_eq!(value["user"]["profile"]["api_key"], "abc");
    assert_eq!(value["user"]["devices"][0]["password"], "hunter3");
}

#[laravel::test]
async fn a_name_in_the_masked_setting_is_masked_in_the_view_data_when_secrets_are_shown() {
    let _logging = logging(MessagesLayer::default());
    let app = app_with([("DEBUGBAR_MASKED", "title")]);

    let record = record_of(&app, "/with-data").await;
    let value = &views(&record)[0]["value"];

    assert_eq!(value["title"], "••••••");
    assert_eq!(value["user"]["password"], "hunter2");
}

#[laravel::test]
async fn a_sub_view_rendered_to_a_string_has_no_data_and_its_data_stays_out_of_the_page() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/with-sub-view").await;
    let entries = views(&record);

    assert_eq!(entries.len(), 2, "{entries:?}");
    let sub = entries
        .iter()
        .find(|entry| entry["message"] == "View rendered" && entry["fields"].to_string().contains("t::partial"))
        .unwrap();
    assert!(sub["value"].is_null() && params(sub).is_none());
    assert!(!record.to_string().contains("secret_row"));
    let page = entries.iter().find(|entry| !entry["value"].is_null()).unwrap();
    assert_eq!(page["value"]["title"], "Hello");
}

#[laravel::test]
async fn when_a_name_is_rendered_twice_only_the_last_render_gets_the_data() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/same-name").await;
    let entries = views(&record);

    assert_eq!(entries.len(), 2, "{entries:?}");
    assert!(entries[0]["value"].is_null());
    assert_eq!(entries[1]["value"]["title"], "second");
}

#[laravel::test]
async fn data_above_the_body_limit_is_not_stored_and_the_response_still_works() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let response = app.get("/too-big").await;
    let record = record_from(&app, &response).await;

    assert_eq!(response.status(), 200);
    let entries = views(&record);
    assert_eq!(entries.len(), 1);
    assert!(entries[0]["value"].is_null() && params(&entries[0]).is_none());
}

#[laravel::test]
async fn a_view_without_data_records_no_value() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/no-data").await;
    let entries = views(&record);

    assert_eq!(entries.len(), 1);
    assert!(entries[0]["value"].is_null() && params(&entries[0]).is_none());
}

#[laravel::test]
async fn an_inertia_root_view_keeps_its_data_and_the_component_is_still_recorded() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/inertia-root").await;

    assert_eq!(record["inertia_component"], "Users/Show");
    assert_eq!(views(&record)[0]["value"]["page"]["component"], "Users/Show");
}

#[laravel::test]
async fn a_json_response_has_no_view_entry() {
    let _logging = logging(MessagesLayer::default());
    let app = app();

    let record = record_of(&app, "/json-only").await;

    assert_eq!(record["status"], 200);
    assert_eq!(record["activity"], json!([]));
}

#[laravel::test]
async fn an_excluded_view_stays_out_and_the_others_stay_in() {
    let _logging = logging(MessagesLayer::default().excluding_views(&["t::".to_owned()]));
    let app = configure()
        .with_views(|views, _| {
            views.engine("html", Plain).namespace("t", "tests/fixtures/views");
            views.namespace("u", "tests/fixtures/views");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/mixed", mixed);
            });
        })
        .create();

    let record = record_of(&app, "/mixed").await;
    let entries = views(&record);

    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(entries[0]["fields"].to_string().contains("u::page"));
    assert_eq!(entries[0]["value"]["title"], "Hello");
}

#[laravel::test]
async fn a_record_stored_before_view_data_existed_still_loads() {
    let activity = json!({ "kind": "views", "message": "View rendered", "fields": [["view", "t::page"]], "at_ms": 1.0, "duration_ms": null });

    let parsed: laravel_rust_debugbar::Activity = serde_json::from_value(activity).unwrap();

    assert!(parsed.value.is_none());
}
