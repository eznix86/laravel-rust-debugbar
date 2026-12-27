#[allow(dead_code)]
mod common;

use common::*;
use laravel::http::header;
use laravel::testing::prelude::*;
use tracing_subscriber::layer::SubscriberExt;

fn messages(record: &Value) -> &Vec<Value> {
    record["messages"].as_array().unwrap()
}

fn measure_labels(record: &Value) -> Vec<&str> {
    record["measures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|measure| measure["label"].as_str().unwrap())
        .collect()
}

#[laravel::test(app = create)]
async fn dump_adds_a_message_with_its_value_and_location(app: Application) {
    let record = record_of(&app, "/api").await;

    let dump = messages(&record)
        .iter()
        .find(|message| message["target"] == "dump")
        .unwrap();

    assert_eq!(dump["value"], json!({ "order": 42 }));
    assert!(dump["location"].as_str().unwrap().starts_with("tests/common/mod.rs:"));
}

#[laravel::test(app = create)]
async fn message_adds_a_labelled_message(app: Application) {
    let record = record_of(&app, "/api").await;

    let label = messages(&record)
        .iter()
        .find(|message| message["target"] == "orders")
        .unwrap();

    assert_eq!(label["message"], "Order shipped");
}

#[laravel::test(app = create)]
async fn start_and_stop_measure_add_a_measure_in_the_order_they_ran(app: Application) {
    let record = record_of(&app, "/api").await;

    assert_eq!(measure_labels(&record), ["work", "import"]);
}

#[laravel::test(app = create)]
async fn measure_with_adds_its_params_to_the_measure(app: Application) {
    let record = record_of(&app, "/api").await;

    assert_eq!(record["measures"][1]["params"], json!([["rows", "3"]]));
}

#[laravel::test(app = create)]
async fn add_error_records_an_exception_with_the_code_around_the_call(app: Application) {
    let record = record_of(&app, "/api").await;

    let error = &record["activity"][0];

    assert_eq!(error["kind"], "exceptions");
    assert_eq!(error["message"], "disk is full");
    assert_eq!(error["code"]["file"], "tests/common/mod.rs");
    assert!(
        error["code"]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("add_error"))
    );
}

#[laravel::test(app = create)]
async fn a_reported_error_located_by_line_and_column_shows_the_code_at_that_line(app: Application) {
    let _logging = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(laravel_rust_debugbar::MessagesLayer::default()),
    );
    let record = record_of(&app, "/failing").await;

    let error = &record["activity"][0];
    let location = error["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field[0] == "location")
        .unwrap()[1]
        .as_str()
        .unwrap();
    let mut parts = location.split(':');
    assert_eq!(parts.next(), Some("tests/common/mod.rs"));
    let line: u64 = parts.next().unwrap().parse().unwrap();
    assert!(parts.next().is_some(), "{location}");

    assert_eq!(error["code"]["file"], "tests/common/mod.rs");
    assert_eq!(error["code"]["line"], line);
}

#[laravel::test(app = create)]
async fn collect_adds_a_custom_tab(app: Application) {
    let record = record_of(&app, "/api").await;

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

fn force_allowed_app() -> Application {
    configure_with([("DEBUGBAR_ENABLED", "false"), ("DEBUGBAR_FORCE_ALLOW_ENABLE", "true")]).create()
}

#[laravel::test]
async fn force_allowed_bars_stay_off_until_a_request_turns_them_on() {
    let app = force_allowed_app();

    let response = app.get("/page").await;

    response.assert_header_missing("x-debugbar-id");
}

#[laravel::test]
async fn a_request_can_turn_a_force_allowed_bar_on_for_itself() {
    let app = force_allowed_app();
    let id = record_id(&app, "/enabled").await;

    let response = app.get(format!("/_debugbar/requests/{id}")).await;

    response.assert_ok();
}

#[laravel::test(app = create)]
async fn a_redirect_names_its_record_in_the_stack_cookie(app: Application) {
    let redirect = app.get("/redirect").await;

    let id = redirect.header("x-debugbar-id").unwrap().to_owned();

    assert_eq!(redirect.cookie("laravel_debugbar_stack").as_deref(), Some(id.as_str()));
}

#[laravel::test(app = create)]
async fn the_next_page_lists_the_stacked_record_and_clears_the_cookie(app: Application) {
    let id = record_id(&app, "/redirect").await;

    let page = app
        .get("/page")
        .header("cookie", format!("laravel_debugbar_stack={id}"))
        .await;

    page.assert_see(&format!(r#""stacked":[{id}]"#));
    assert_eq!(page.cookie("laravel_debugbar_stack").as_deref(), Some(""));
}

fn clockwork_app() -> Application {
    configure_with([("DEBUGBAR_SERVER_TIMING", "true"), ("DEBUGBAR_CLOCKWORK", "true")]).create()
}

#[laravel::test]
async fn the_server_timing_header_gives_the_app_and_database_durations() {
    let app = clockwork_app();

    let response = app.get("/data").await;

    let timing = response.header("server-timing").unwrap();
    assert!(timing.starts_with("app;dur="), "{timing}");
    assert!(timing.contains(", db;dur="), "{timing}");
}

#[laravel::test]
async fn the_server_timing_header_gives_a_zero_database_duration_without_queries() {
    let app = clockwork_app();

    let response = app.get("/inertia").await;

    assert!(response.header("server-timing").unwrap().ends_with(", db;dur=0.00"));
}

#[laravel::test]
async fn the_server_timing_header_is_missing_unless_turned_on() {
    let app = configure_with([("DEBUGBAR_SERVER_TIMING", "false")]).create();

    let response = app.get("/data").await;

    response.assert_header_missing("server-timing");
}

#[laravel::test]
async fn the_clockwork_headers_name_the_record_and_where_to_fetch_it() {
    let app = clockwork_app();

    let response = app.get("/data").await;

    assert_eq!(response.header("x-clockwork-id"), response.header("x-debugbar-id"));
    assert_eq!(response.header("x-clockwork-version"), Some("9"));
    assert_eq!(response.header("x-clockwork-path"), Some("/__clockwork/"));
}

#[laravel::test]
async fn the_clockwork_record_of_a_request_has_the_fields_clockwork_reads() {
    let app = clockwork_app();
    let response = app.get("/logged").header("x-trace", "abc").await;
    let id = response.header("x-clockwork-id").unwrap();

    let clockwork = app.get(format!("/__clockwork/{id}")).await.assert_ok().json();

    let mut keys: Vec<_> = clockwork.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "controller",
            "databaseDuration",
            "databaseQueries",
            "databaseQueriesCount",
            "headers",
            "id",
            "log",
            "memoryUsage",
            "method",
            "responseDuration",
            "responseStatus",
            "responseTime",
            "time",
            "timelineData",
            "type",
            "uri",
            "version",
        ]
    );
    assert_eq!(clockwork["id"], id);
    assert_eq!(clockwork["version"], 1);
    assert_eq!(clockwork["type"], "request");
    assert_eq!(clockwork["method"], "GET");
    assert_eq!(clockwork["uri"], "/logged");
    assert_eq!(clockwork["controller"], "/logged");
    assert_eq!(clockwork["responseStatus"], 200);
    assert_eq!(clockwork["headers"]["x-trace"], json!(["abc"]));
    assert_eq!(clockwork["databaseQueriesCount"], 1);
    assert!(clockwork["memoryUsage"].as_u64().unwrap() > 0);
}

#[laravel::test]
async fn the_clockwork_record_lists_each_query_with_its_connection_and_place() {
    let app = clockwork_app();
    let id = record_id(&app, "/logged").await;

    let clockwork = app.get(format!("/__clockwork/{id}")).await.json();

    let query = &clockwork["databaseQueries"][0];
    assert_eq!(query["query"], "select 1");
    assert_eq!(query["connection"], "sqlite");
    assert!(query["file"].as_str().unwrap().ends_with(".rs"));
    assert!(query["line"].as_u64().unwrap() > 0);
    assert_eq!(query["duration"], clockwork["databaseDuration"]);
}

#[laravel::test]
async fn the_clockwork_record_lists_each_log_line_with_its_level() {
    let app = clockwork_app();
    let id = record_id(&app, "/logged").await;

    let clockwork = app.get(format!("/__clockwork/{id}")).await.json();

    assert_eq!(clockwork["log"].as_array().unwrap().len(), 1);
    assert_eq!(clockwork["log"][0]["message"], "Order shipped");
    assert_eq!(clockwork["log"][0]["level"], "info");
    assert_eq!(clockwork["log"][0]["context"], json!({}));
}

#[laravel::test]
async fn the_clockwork_record_lists_each_measure_as_a_timeline_entry() {
    let app = clockwork_app();
    let id = record_id(&app, "/data").await;

    let clockwork = app.get(format!("/__clockwork/{id}")).await.json();

    assert_eq!(clockwork["timelineData"][0]["description"], "slow part");
    assert!(clockwork["timelineData"][0]["duration"].as_f64().unwrap() > 0.0);
}

#[laravel::test]
async fn an_unknown_clockwork_record_is_not_found() {
    let app = clockwork_app();

    let response = app.get("/__clockwork/999").await;

    response.assert_not_found();
}

#[laravel::test]
async fn the_clockwork_header_is_missing_when_turned_off() {
    let app = configure_with([("DEBUGBAR_CLOCKWORK", "false")]).create();

    let response = app.get("/data").await;

    response.assert_header_missing("x-clockwork-id");
}

#[laravel::test]
async fn the_clockwork_record_is_closed_when_turned_off() {
    let app = configure_with([("DEBUGBAR_CLOCKWORK", "false")]).create();
    let id = record_id(&app, "/data").await;

    let response = app.get(format!("/__clockwork/{id}")).await;

    response.assert_forbidden();
}

#[laravel::test]
async fn ignored_paths_are_not_recorded() {
    let app = configure_with([("DEBUGBAR_EXCEPT", "da*")]).create();

    let response = app.get("/data").await;

    response.assert_header_missing("x-debugbar-id");
}

#[laravel::test]
async fn paths_that_are_not_ignored_are_still_recorded() {
    let app = configure_with([("DEBUGBAR_EXCEPT", "da*")]).create();

    let response = app.get("/page").await;

    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test]
async fn the_route_prefix_is_given_to_the_bar() {
    let app = configure_with([("DEBUGBAR_ROUTE_PREFIX", "_bar")]).create();

    let response = app.get("/page").await;

    response.assert_see(r#""prefix":"/_bar""#);
}

#[laravel::test]
async fn the_route_prefix_moves_the_bar_endpoints() {
    let app = configure_with([("DEBUGBAR_ROUTE_PREFIX", "_bar")]).create();

    app.get("/_bar/requests").await.assert_ok();
}

#[laravel::test]
async fn the_route_prefix_leaves_nothing_on_the_default_path() {
    let app = configure_with([("DEBUGBAR_ROUTE_PREFIX", "_bar")]).create();

    app.get("/_debugbar/requests").await.assert_not_found();
}

#[laravel::test]
async fn without_injection_the_page_is_untouched_but_still_recorded() {
    let app = configure_with([("DEBUGBAR_INJECT", "false")]).create();

    let response = app.get("/page").await;

    response.assert_dont_see("__debugbar");
    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test]
async fn editor_paths_can_be_mapped_from_a_remote_root() {
    let root = env!("CARGO_MANIFEST_DIR");
    let app = configure_with([
        ("DEBUGBAR_REMOTE_SITES_PATH", root),
        ("DEBUGBAR_LOCAL_SITES_PATH", "/Users/me/code"),
    ])
    .create();

    let response = app.get("/page").await;

    response.assert_see(r#""root":"/Users/me/code""#);
}

#[laravel::test]
async fn a_form_body_is_recorded_with_secrets_masked_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();
    let response = app
        .post("/form")
        .form([
            ("email", "taylor@laravel.com"),
            ("password", "hunter2"),
            ("authorization", "abc"),
        ])
        .await;

    let record = record_from(&app, &response).await;

    assert_eq!(
        record["request_body"],
        json!({ "email": "taylor@laravel.com", "password": "••••••", "authorization": "••••••" })
    );
}

#[laravel::test]
async fn two_factor_and_access_token_names_are_masked_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();
    let names = [
        "code",
        "setup",
        "QRCODE",
        "qr_code",
        "recoveryCodes",
        "recovery_codes",
        "two_factor",
        "plain_text_token",
        "plainTextToken",
        "current_password",
        "otpauth_url",
        "otpauthUrl",
        "qr_code_svg",
        "qrCodeSvg",
        "setup_key",
        "setupKey",
    ];
    let response = app.post("/form").form(names.map(|name| (name, "value"))).await;

    let record = record_from(&app, &response).await;

    for name in names {
        assert_eq!(record["request_body"][name], "••••••", "{name}");
    }
}

fn header<'a>(record: &'a Value, name: &str) -> &'a str {
    let headers = record["request_headers"].as_array().unwrap();
    headers
        .iter()
        .chain(record["response_headers"].as_array().unwrap())
        .find(|header| header[0] == name)
        .and_then(|header| header[1].as_str())
        .unwrap()
}

async fn url_record(app: &Application) -> Value {
    let response = app
        .get("/two-factor?page=2&token=abc&Code=123&to%6Ben=def&flag&sort=a%20b")
        .header("referer", "http://localhost/reset?token=ref-secret&tab=1")
        .await;

    record_from(app, &response).await
}

#[laravel::test]
async fn masked_query_values_are_hidden_in_stored_urls_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();

    let record = url_record(&app).await;

    assert_eq!(
        record["uri"],
        "/two-factor?page=2&token=••••••&Code=••••••&to%6Ben=••••••&flag&sort=a%20b"
    );
    assert_eq!(header(&record, "referer"), "http://localhost/reset?token=••••••&tab=1");
}

#[laravel::test(app = create)]
async fn stored_urls_keep_their_query_by_default(app: Application) {
    let record = url_record(&app).await;

    assert_eq!(
        record["uri"],
        "/two-factor?page=2&token=abc&Code=123&to%6Ben=def&flag&sort=a%20b"
    );
    assert_eq!(
        header(&record, "referer"),
        "http://localhost/reset?token=ref-secret&tab=1"
    );
}

#[laravel::test]
async fn masked_query_values_are_hidden_in_redirects_and_session_urls() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "true"), ("DEBUGBAR_MASKED", "token")]).create();

    let redirect = record_of(&app, "/redirect-with-token").await;

    assert_eq!(header(&redirect, "location"), "/page?token=••••••&tab=1#top");
    assert_eq!(
        redirect["session"]["url"]["intended"],
        "http://localhost/admin?token=••••••"
    );
    assert_eq!(
        redirect["session"]["_previous"]["url"],
        "http://localhost/cart?token=••••••&tab=1"
    );
}

#[laravel::test]
async fn masked_query_values_are_hidden_in_annotation_urls() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();

    let annotation = app
        .post("/_debugbar/annotations")
        .json(json!({ "note": "n", "selector": "main", "url": "http://localhost/reset?token=abc", "path": "/reset" }))
        .await
        .assert_created()
        .json();

    assert_eq!(annotation["url"], "http://localhost/reset?token=••••••");
}

#[laravel::test]
async fn two_factor_props_are_masked_and_the_others_kept_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();

    let record = record_of(&app, "/two-factor").await;

    assert_eq!(
        record["inertia_props"],
        json!({ "setup": "••••••", "recoveryCodes": "••••••", "token": "••••••", "team": "blue" })
    );
    for secret in TWO_FACTOR_SECRETS {
        assert!(!record.to_string().contains(secret), "{secret}");
    }
}

#[laravel::test(app = create)]
async fn two_factor_props_are_shown_in_full_by_default(app: Application) {
    let record = record_of(&app, "/two-factor").await;

    assert_eq!(record["inertia_props"], two_factor_props());
}

#[laravel::test]
async fn a_name_in_the_masked_setting_is_masked_in_the_props_when_secrets_are_shown() {
    let app = configure_with([("DEBUGBAR_MASKED", "team")]).create();

    let record = record_of(&app, "/two-factor").await;

    assert_eq!(record["inertia_props"]["team"], "••••••");
    assert_eq!(record["inertia_props"]["setup"], two_factor_props()["setup"]);
}

#[laravel::test]
async fn the_session_is_recorded_when_turned_on_with_tokens_masked_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "true"), ("DEBUGBAR_HIDE_SECRETS", "true")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["cart"], json!(["book"]));
    assert_eq!(record["session"]["_token"], "••••••");
}

#[laravel::test]
async fn session_values_named_like_secrets_are_masked_at_every_depth_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "true"), ("DEBUGBAR_HIDE_SECRETS", "true")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["api_token"], "••••••");
    assert_eq!(record["session"]["password"], "••••••");
    assert_eq!(record["session"]["password_hash_web"], "••••••");
    assert_eq!(record["session"]["profile"]["api_key"], "••••••");
    assert_eq!(record["session"]["profile"]["name"], "Ada");
    assert_eq!(record["session"]["_previous"]["url"], "http://localhost/cart");
    assert!(!record["session"].to_string().contains("ada@example.com"));
}

#[laravel::test]
async fn session_values_masked_by_the_settings_are_hidden() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "true"), ("DEBUGBAR_MASKED", "cart")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["cart"], "••••••");
}

#[laravel::test(app = create)]
async fn a_form_body_is_recorded_in_full_by_default(app: Application) {
    let response = app
        .post("/form")
        .form([("email", "taylor@laravel.com"), ("password", "hunter2")])
        .await;

    let record = record_from(&app, &response).await;

    assert_eq!(
        record["request_body"],
        json!({ "email": "taylor@laravel.com", "password": "hunter2" })
    );
}

#[laravel::test]
async fn the_session_is_recorded_in_full_by_default() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "true")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"]["password"], "hunter2");
    assert_eq!(record["session"]["api_token"], "secret");
    assert_eq!(record["session"]["profile"]["api_key"], "k-123");
}

#[laravel::test]
async fn a_form_body_masks_the_names_in_the_masked_setting_when_secrets_are_shown() {
    let app = configure_with([("DEBUGBAR_MASKED", "email")]).create();
    let response = app
        .post("/form")
        .form([("email", "taylor@laravel.com"), ("password", "hunter2")])
        .await;

    let record = record_from(&app, &response).await;

    assert_eq!(
        record["request_body"],
        json!({ "email": "••••••", "password": "hunter2" })
    );
}

#[laravel::test(app = create)]
async fn session_and_xsrf_cookies_are_shown_by_default(app: Application) {
    let response = app
        .get("/page")
        .header("cookie", "theme=dark; laravel_session=abc; xsrf-token=def")
        .await;

    let record = record_from(&app, &response).await;

    let cookies = record["cookies"].as_array().unwrap();
    assert!(cookies.contains(&json!(["laravel_session", "abc"])));
    assert!(cookies.contains(&json!(["xsrf-token", "def"])));
}

#[laravel::test]
async fn a_cookie_in_the_masked_setting_is_masked_when_secrets_are_shown() {
    let app = configure_with([("DEBUGBAR_MASKED", "theme")]).create();
    let response = app
        .get("/page")
        .header("cookie", "theme=dark; laravel_session=abc")
        .await;

    let record = record_from(&app, &response).await;

    let cookies = record["cookies"].as_array().unwrap();
    assert!(cookies.contains(&json!(["theme", "••••••"])));
    assert!(cookies.contains(&json!(["laravel_session", "abc"])));
}

#[laravel::test]
async fn the_config_secrets_stay_masked_when_secrets_are_shown() {
    let app = configure_with([("DEBUGBAR_COLLECT_CONFIG", "true"), ("DEBUGBAR_HIDE_SECRETS", "false")]).create();

    let config = app.get("/_debugbar/config").await.assert_ok().json();

    let lines = strings(&config, "lines");
    let keys: Vec<&&str> = lines
        .iter()
        .filter(|line| line.trim_start().starts_with("key:"))
        .collect();
    assert!(!keys.is_empty());
    assert!(keys.iter().all(|line| line.contains("••••••")));
}

#[laravel::test]
async fn the_session_is_left_out_when_turned_off() {
    let app = configure_with([("DEBUGBAR_COLLECT_SESSION", "false")]).create();

    let record = record_of(&app, "/session").await;

    assert_eq!(record["session"], Value::Null);
}

#[laravel::test]
async fn cookies_environment_and_memory_are_recorded() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();
    let response = app
        .get("/page")
        .header("cookie", "theme=dark; laravel_session=abc")
        .await;

    let record = record_from(&app, &response).await;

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

#[laravel::test(app = create)]
async fn a_cache_key_can_be_forgotten_from_the_bar(app: Application) {
    app.get("/remember").await.assert_ok();

    let forgotten = app.delete("/_debugbar/cache?key=color").await.assert_ok().json();

    assert_eq!(forgotten, json!({ "forgotten": true }));
}

#[laravel::test(app = create)]
async fn forgetting_a_cache_key_twice_finds_nothing_the_second_time(app: Application) {
    app.get("/remember").await.assert_ok();
    app.delete("/_debugbar/cache?key=color").await.assert_ok();

    let again = app.delete("/_debugbar/cache?key=color").await.json();

    assert_eq!(again, json!({ "forgotten": false }));
}

#[laravel::test]
async fn the_logs_are_closed_when_turned_off() {
    let app = configure_with([("DEBUGBAR_LOG_TAIL", "false"), ("DEBUGBAR_COLLECT_CONFIG", "false")]).create();

    let response = app.get("/_debugbar/logs").await;

    response.assert_forbidden();
}

#[laravel::test]
async fn the_config_is_closed_when_turned_off() {
    let app = configure_with([("DEBUGBAR_COLLECT_CONFIG", "false")]).create();

    let response = app.get("/_debugbar/config").await;

    response.assert_forbidden();
}

#[laravel::test]
async fn the_config_can_be_read_with_secrets_masked() {
    let app = configure_with([("DEBUGBAR_COLLECT_CONFIG", "true")]).create();

    let config = app.get("/_debugbar/config").await.assert_ok().json();

    let lines = strings(&config, "lines");
    let keys: Vec<&&str> = lines
        .iter()
        .filter(|line| line.trim_start().starts_with("key:"))
        .collect();
    assert!(lines.iter().any(|line| line.trim_start().starts_with("debug:")));
    assert!(!keys.is_empty());
    assert!(keys.iter().all(|line| line.contains("••••••")));
}

#[laravel::test]
async fn the_newest_log_file_can_be_tailed() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("storage/logs");
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("laravel.2999-01-01.log");
    std::fs::write(&file, "first\nsecond\nthird\n").unwrap();
    let app = configure_with([("DEBUGBAR_LOG_TAIL", "true"), ("DEBUGBAR_LOG_TAIL_LINES", "2")]).create();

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
