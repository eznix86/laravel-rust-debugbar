mod common;

use common::*;
use laravel::http::header;
use laravel::testing::prelude::*;

fn messages(record: &Value) -> &Vec<Value> {
    record["messages"].as_array().unwrap()
}

#[laravel::test(app = create)]
async fn the_developer_api_adds_dumps_labels_measures_errors_and_custom_tabs(app: Application) {
    let record = record_of(&app, "/api").await;

    let dump = messages(&record)
        .iter()
        .find(|message| message["target"] == "dump")
        .unwrap();
    assert_eq!(dump["value"], json!({ "order": 42 }));
    assert!(dump["location"].as_str().unwrap().starts_with("tests/common/mod.rs:"));

    let label = messages(&record)
        .iter()
        .find(|message| message["target"] == "orders")
        .unwrap();
    assert_eq!(label["message"], "Order shipped");

    let measures: Vec<&str> = record["measures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|measure| measure["label"].as_str().unwrap())
        .collect();
    assert_eq!(measures, ["work", "import"]);
    assert_eq!(record["measures"][1]["params"], json!([["rows", "3"]]));

    let error = &record["activity"][0];
    assert_eq!(error["kind"], "exceptions");
    assert_eq!(error["message"], "disk is full");
    let code = &error["code"];
    assert_eq!(code["file"], "tests/common/mod.rs");
    assert!(
        code["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("add_error"))
    );

    assert_eq!(
        record["custom"],
        json!([{ "name": "orders", "entries": [{ "id": 42 }] }])
    );
}

#[laravel::test(app = create)]
async fn a_request_can_turn_the_bar_off_for_itself(app: Application) {
    app.get("/disabled")
        .await
        .assert_ok()
        .assert_header_missing("x-debugbar-id")
        .assert_dont_see("__debugbar");
}

#[laravel::test]
async fn force_allowed_bars_stay_off_until_a_request_turns_them_on() {
    let app = configure()
        .with_envs([("DEBUGBAR_ENABLED", "false"), ("DEBUGBAR_FORCE_ALLOW_ENABLE", "true")])
        .create();

    app.get("/page").await.assert_header_missing("x-debugbar-id");
    let id = app.get("/enabled").await.header("x-debugbar-id").unwrap().to_owned();
    app.get(format!("/_debugbar/requests/{id}")).await.assert_ok();
}

#[laravel::test(app = create)]
async fn a_redirect_passes_its_record_to_the_next_page(app: Application) {
    let redirect = app.get("/redirect").await;
    let id = redirect.header("x-debugbar-id").unwrap().to_owned();
    assert_eq!(redirect.cookie("laravel_debugbar_stack").as_deref(), Some(id.as_str()));

    let page = app
        .get("/page")
        .header("cookie", format!("laravel_debugbar_stack={id}"))
        .await;

    page.assert_see(&format!(r#""stacked":[{id}]"#));
    assert_eq!(page.cookie("laravel_debugbar_stack").as_deref(), Some(""));
}

#[laravel::test]
async fn server_timing_and_clockwork_headers_can_be_turned_on() {
    let app = configure()
        .with_envs([("DEBUGBAR_SERVER_TIMING", "true"), ("DEBUGBAR_CLOCKWORK", "true")])
        .create();

    let response = app.get("/data").await;
    let id = response.header("x-clockwork-id").unwrap().to_owned();
    assert!(response.header("server-timing").unwrap().starts_with("app;dur="));

    let clockwork = app.get(format!("/__clockwork/{id}")).await.assert_ok().json();
    assert_eq!(clockwork["uri"], "/data");
    assert_eq!(clockwork["databaseQueries"][0]["query"], "select 1");
    assert_eq!(clockwork["timelineData"][0]["description"], "slow part");
}

#[laravel::test]
async fn clockwork_can_be_turned_off() {
    let app = configure().with_envs([("DEBUGBAR_CLOCKWORK", "false")]).create();

    let response = app.get("/data").await;
    response.assert_header_missing("x-clockwork-id");
    let id = response.header("x-debugbar-id").unwrap().to_owned();

    app.get(format!("/__clockwork/{id}")).await.assert_forbidden();
}

#[laravel::test]
async fn ignored_paths_are_not_recorded() {
    let app = configure().with_envs([("DEBUGBAR_EXCEPT", "da*")]).create();

    app.get("/data").await.assert_header_missing("x-debugbar-id");
    assert!(app.get("/page").await.header("x-debugbar-id").is_some());
}

#[laravel::test]
async fn the_route_prefix_moves_the_bar_endpoints() {
    let app = configure().with_envs([("DEBUGBAR_ROUTE_PREFIX", "_bar")]).create();

    app.get("/page").await.assert_see(r#""prefix":"/_bar""#);
    app.get("/_bar/requests").await.assert_ok();
    app.get("/_debugbar/requests").await.assert_not_found();
}

#[laravel::test]
async fn without_injection_the_page_is_untouched_but_still_recorded() {
    let app = configure().with_envs([("DEBUGBAR_INJECT", "false")]).create();

    let response = app.get("/page").await;
    response.assert_dont_see("__debugbar");
    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test]
async fn editor_paths_can_be_mapped_from_a_remote_root() {
    let root = env!("CARGO_MANIFEST_DIR");
    let app = configure()
        .with_envs([
            ("DEBUGBAR_REMOTE_SITES_PATH", root),
            ("DEBUGBAR_LOCAL_SITES_PATH", "/Users/me/code"),
        ])
        .create();

    app.get("/page").await.assert_see(r#""root":"/Users/me/code""#);
}

#[laravel::test(app = create)]
async fn a_form_body_is_recorded_with_secrets_masked(app: Application) {
    let id = app
        .post("/form")
        .form([("email", "taylor@laravel.com"), ("password", "hunter2")])
        .await
        .header("x-debugbar-id")
        .unwrap()
        .to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert_eq!(
        record["request_body"],
        json!({ "email": "taylor@laravel.com", "password": "••••••" })
    );
}

#[laravel::test]
async fn the_session_is_recorded_when_turned_on_with_tokens_masked() {
    let app = configure().with_envs([("DEBUGBAR_COLLECT_SESSION", "true")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["cart"], json!(["book"]));
    assert_eq!(record["session"]["_token"], "••••••");
}

#[laravel::test]
async fn session_values_named_like_secrets_are_masked_at_every_depth() {
    let app = configure().with_envs([("DEBUGBAR_COLLECT_SESSION", "true")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["api_token"], "••••••");
    assert_eq!(record["session"]["password"], "••••••");
    assert_eq!(record["session"]["password_hash_web"], "••••••");
    assert_eq!(record["session"]["profile"]["api_key"], "••••••");
    assert_eq!(record["session"]["profile"]["name"], "Ada");
    assert_eq!(record["session"]["_previous"]["url"], "http://localhost/cart");
}

#[laravel::test]
async fn session_values_masked_by_the_settings_are_hidden() {
    let app = configure()
        .with_envs([("DEBUGBAR_COLLECT_SESSION", "true"), ("DEBUGBAR_MASKED", "cart")])
        .create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["cart"], "••••••");
}

#[laravel::test]
async fn the_route_is_left_out_when_its_collector_is_disabled() {
    let app = configure()
        .with_envs([("DEBUGBAR_DISABLED_COLLECTORS", "route")])
        .create();

    let record = record_of(&app, "/page").await;

    assert_eq!(record["route"], Value::Null);
}

#[laravel::test]
async fn the_session_is_left_out_when_turned_off() {
    let app = configure().with_envs([("DEBUGBAR_COLLECT_SESSION", "false")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"], Value::Null);
}

#[laravel::test(app = create)]
async fn cookies_environment_and_memory_are_recorded(app: Application) {
    let id = app
        .get("/page")
        .header("cookie", "theme=dark; laravel_session=abc")
        .await
        .header("x-debugbar-id")
        .unwrap()
        .to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert!(
        record["cookies"]
            .as_array()
            .unwrap()
            .contains(&json!(["theme", "dark"]))
    );
    assert!(
        record["cookies"]
            .as_array()
            .unwrap()
            .contains(&json!(["laravel_session", "••••••"]))
    );
    assert_eq!(record["environment"]["environment"], "testing");
    assert_eq!(record["environment"]["laravel_version"], laravel::VERSION);
    assert!(record["memory_peak_bytes"].as_u64().unwrap() > 0);
}

#[laravel::test]
async fn disabled_collectors_are_left_out_of_records() {
    let app = configure()
        .with_envs([("DEBUGBAR_DISABLED_COLLECTORS", "queries, messages,environment")])
        .create();

    let record = record_of(&app, "/page").await;

    assert_eq!(record["queries"], json!([]));
    assert_eq!(record["queries_excluded"], 2);
    assert_eq!(record["environment"], Value::Null);
}

#[laravel::test(app = create)]
async fn a_cache_key_can_be_forgotten_from_the_bar(app: Application) {
    app.get("/remember").await.assert_ok();

    let forgotten = app.delete("/_debugbar/cache?key=color").await.assert_ok().json();
    assert_eq!(forgotten, json!({ "forgotten": true }));
    let again = app.delete("/_debugbar/cache?key=color").await.json();
    assert_eq!(again, json!({ "forgotten": false }));
}

#[laravel::test]
async fn logs_and_config_are_closed_when_turned_off() {
    let app = configure()
        .with_envs([("DEBUGBAR_LOG_TAIL", "false"), ("DEBUGBAR_COLLECT_CONFIG", "false")])
        .create();

    app.get("/_debugbar/logs").await.assert_forbidden();
    app.get("/_debugbar/config").await.assert_forbidden();
}

#[laravel::test]
async fn the_config_can_be_read_with_secrets_masked() {
    let app = configure().with_envs([("DEBUGBAR_COLLECT_CONFIG", "true")]).create();

    let config = app.get("/_debugbar/config").await.assert_ok().json();
    let lines: Vec<&str> = config["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();

    assert!(lines.iter().any(|line| line.trim_start().starts_with("debug:")));
    assert!(
        lines
            .iter()
            .filter(|line| line.trim_start().starts_with("key:"))
            .all(|line| line.contains("••••••"))
    );
}

#[laravel::test]
async fn the_newest_log_file_can_be_tailed() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("storage/logs");
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("laravel.2999-01-01.log");
    std::fs::write(&file, "first\nsecond\nthird\n").unwrap();
    let app = configure()
        .with_envs([("DEBUGBAR_LOG_TAIL", "true"), ("DEBUGBAR_LOG_TAIL_LINES", "2")])
        .create();

    let logs = app.get("/_debugbar/logs").await.assert_ok().json();

    std::fs::remove_file(&file).unwrap();
    assert_eq!(logs["lines"], json!(["second", "third"]));
}

#[laravel::test(app = create)]
async fn response_headers_include_the_ones_added_outside_the_web_group(app: Application) {
    let record = record_of(&app, "/session").await;
    let names: Vec<&str> = record["response_headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|header| header[0].as_str().unwrap())
        .collect();

    assert!(names.contains(&header::SET_COOKIE.as_str()));
}

struct QueryCounter;

impl laravel_rust_debugbar::Collector for QueryCounter {
    fn name(&self) -> &str {
        "query counter"
    }

    fn collect(&self, record: &laravel_rust_debugbar::RequestRecord) -> Option<Value> {
        record
            .uri
            .ends_with("?counted")
            .then(|| json!({ "queries": record.queries.len() }))
    }
}

#[laravel::test(app = create)]
async fn a_custom_collector_adds_its_own_tab(app: Application) {
    laravel_rust_debugbar::add_collector(QueryCounter);

    let counted = record_of(&app, "/page?counted").await;
    let other = record_of(&app, "/page").await;

    assert_eq!(
        counted["custom"],
        json!([{ "name": "query counter", "entries": [{ "queries": 2 }] }])
    );
    assert_eq!(other["custom"], json!([]));
}

#[laravel::test]
async fn the_page_tells_the_bar_which_optional_features_are_on() {
    let app = configure()
        .with_envs([
            ("DEBUGBAR_LOG_TAIL", "false"),
            ("DEBUGBAR_COLLECT_CONFIG", "false"),
            ("DEBUGBAR_SHOW_QUERY_RESULT", "false"),
            ("DEBUGBAR_TIMELINE_QUERIES", "false"),
        ])
        .create();

    app.get("/page").await.assert_see(
        r#""features":{"logs":false,"config":false,"explain":true,"query_result":false,"timeline_queries":false,"annotations":true}"#,
    );
}

#[laravel::test]
async fn turned_on_features_are_announced_to_the_bar() {
    let app = configure()
        .with_envs([
            ("DEBUGBAR_LOG_TAIL", "true"),
            ("DEBUGBAR_COLLECT_CONFIG", "true"),
            ("DEBUGBAR_SHOW_QUERY_RESULT", "true"),
            ("DEBUGBAR_TIMELINE_QUERIES", "true"),
        ])
        .create();

    app.get("/page").await.assert_see(
        r#""features":{"logs":true,"config":true,"explain":true,"query_result":true,"timeline_queries":true,"annotations":true}"#,
    );
}
