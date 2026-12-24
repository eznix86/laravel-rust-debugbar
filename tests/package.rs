mod common;

use common::*;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::DebugbarServiceProvider;

#[laravel::test(app = create)]
async fn an_html_page_gets_the_bar_injected_before_the_closing_body_tag(app: Application) {
    let response = app.get("/page").await;

    response
        .assert_ok()
        .assert_see("/vendor/debugbar/debugbar.js")
        .assert_see(r#""language":"rust""#)
        .assert_dont_see("<link")
        .assert_see(r#""editor":"vscode","root":"#);
    assert!(response.text().ends_with("</body></html>"));
}

#[laravel::test(app = create)]
async fn the_bar_is_one_script_and_its_stylesheet_is_gone(app: Application) {
    app.get("/vendor/debugbar/debugbar.js").await.assert_ok();
    app.get("/vendor/debugbar/debugbar.css").await.assert_not_found();
}

#[laravel::test(app = create)]
async fn a_request_records_its_queries(app: Application) {
    let id = app.get("/page").await.header("x-debugbar-id").unwrap().to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.assert_ok().json();

    assert_eq!(record["method"], "GET");
    assert_eq!(record["uri"], "/page");
    assert_eq!(record["status"], 200);
    assert_eq!(record["queries"].as_array().unwrap().len(), 2);
    assert_eq!(record["queries"][0]["sql"], "select 1");
    assert_eq!(record["queries"][0]["duplicate"], true);
    assert_eq!(record["queries"][0]["slow"], true);
}

#[laravel::test(app = create)]
async fn a_json_response_keeps_its_body_and_names_its_record_in_a_header(app: Application) {
    let response = app.get("/data").await;

    response.assert_ok().assert_json(json!({ "ok": true }));
    let id = response.header("x-debugbar-id").unwrap().to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert_eq!(record["measures"][0]["label"], "slow part");
    assert_eq!(record["queries"][0]["duplicate"], false);
}

#[laravel::test(app = create)]
async fn the_history_lists_the_newest_request_first_and_skips_its_own_requests(app: Application) {
    app.get("/page").await;
    app.get("/data").await;
    app.get("/_debugbar/requests/1").await;

    let summaries = app.get("/_debugbar/requests").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 2);
    assert_eq!(summaries[0]["uri"], "/data");
    assert_eq!(summaries[1]["queries"], 2);
}

#[laravel::test(app = create)]
async fn an_unknown_request_is_not_found(app: Application) {
    app.get("/_debugbar/requests/999").await.assert_not_found();
}

#[laravel::test]
async fn a_disabled_bar_leaves_responses_alone_and_serves_no_history() {
    let app = configure().with_envs([("DEBUGBAR_ENABLED", "false")]).create();

    app.get("/page")
        .await
        .assert_ok()
        .assert_header_missing("x-debugbar-id")
        .assert_dont_see("debugbar");
    app.get("/_debugbar/requests").await.assert_not_found();
}

#[laravel::test]
async fn the_bar_stays_off_in_the_testing_environment_unless_enabled() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "true")])
        .with_providers(|providers| {
            providers.add(DebugbarServiceProvider);
        })
        .create();

    app.get("/_debugbar/requests").await.assert_not_found();
}

#[laravel::test(app = create)]
async fn only_queries_with_visible_equal_bindings_count_as_duplicates(app: Application) {
    let id = app.get("/bound").await.header("x-debugbar-id").unwrap().to_owned();
    let queries = app.get(format!("/_debugbar/requests/{id}")).await.json()["queries"].clone();

    assert_eq!(queries[0]["bindings"], json!(["<i32>"]));
    assert_eq!(queries[0]["bindings_hidden"], true);
    assert_eq!(queries[0]["duplicate"], false);
    assert_eq!(queries[1]["duplicate"], false);
    assert_eq!(queries[2]["bindings"], json!(["3"]));
    assert_eq!(queries[2]["duplicate"], true);
    assert_eq!(queries[3]["duplicate"], true);
}

#[laravel::test(app = create)]
async fn an_inertia_page_records_its_component_props_and_masked_headers(app: Application) {
    let id = app
        .get("/inertia")
        .header("authorization", "Bearer secret")
        .header("x-trace", "abc")
        .await
        .header("x-debugbar-id")
        .unwrap()
        .to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert_eq!(record["inertia_component"], "Users/Show");
    assert_eq!(record["inertia_props"], json!({ "user": { "name": "Taylor" } }));
    assert!(
        record["request_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["authorization", "••••••"]))
    );
    assert!(
        record["request_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-trace", "abc"]))
    );
    assert!(
        record["response_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-team", "blue"]))
    );
}

#[laravel::test]
async fn headers_and_props_are_left_out_when_their_settings_are_off() {
    let app = configure()
        .with_envs([
            ("DEBUGBAR_COLLECT_HEADERS", "false"),
            ("DEBUGBAR_COLLECT_INERTIA_PROPS", "false"),
        ])
        .create();

    let id = app.get("/inertia").await.header("x-debugbar-id").unwrap().to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert_eq!(record["inertia_component"], "Users/Show");
    assert_eq!(record["inertia_props"], Value::Null);
    assert_eq!(record["request_headers"], json!([]));
    assert_eq!(record["response_headers"], json!([]));
}

#[laravel::test]
async fn extra_header_names_can_be_masked() {
    let app = configure().with_envs([("DEBUGBAR_MASKED", "x-trace, x-team")]).create();

    let id = app
        .get("/inertia")
        .header("x-trace", "abc")
        .await
        .header("x-debugbar-id")
        .unwrap()
        .to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert!(
        record["request_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-trace", "••••••"]))
    );
    assert!(
        record["response_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-team", "••••••"]))
    );
}

#[laravel::test(app = create)]
async fn a_select_can_be_explained_and_other_statements_cannot(app: Application) {
    let id = app.get("/insert").await.header("x-debugbar-id").unwrap().to_owned();
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    assert_eq!(record["queries"][0]["explainable"], false);
    assert_eq!(record["queries"][1]["explainable"], true);

    app.get(format!("/_debugbar/requests/{id}/queries/0/explain"))
        .await
        .assert_status(422);
    let plan = app
        .get(format!("/_debugbar/requests/{id}/queries/1/explain"))
        .await
        .assert_ok()
        .json();
    assert!(plan["plan"].as_array().is_some());
    app.get(format!("/_debugbar/requests/{id}/queries/9/explain"))
        .await
        .assert_not_found();
}

#[laravel::test]
async fn explain_can_be_turned_off() {
    let app = configure().with_envs([("DEBUGBAR_EXPLAIN", "false")]).create();

    let id = app.get("/insert").await.header("x-debugbar-id").unwrap().to_owned();

    app.get(format!("/_debugbar/requests/{id}/queries/1/explain"))
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn the_history_filters_by_method_uri_and_kind_and_pages(app: Application) {
    app.get("/page").await;
    app.get("/data").await;
    app.get("/bound").await;

    let only_data = app.get("/_debugbar/requests?uri=/da*").await.json();
    assert_eq!(only_data.as_array().unwrap().len(), 1);
    assert_eq!(only_data[0]["uri"], "/data");
    assert_eq!(only_data[0]["kind"], "request");
    assert_eq!(only_data[0]["ip"], "127.0.0.1");

    let second_page = app.get("/_debugbar/requests?limit=1&offset=1").await.json();
    assert_eq!(second_page.as_array().unwrap().len(), 1);
    assert_eq!(second_page[0]["uri"], "/data");

    assert_eq!(app.get("/_debugbar/requests?method=POST").await.json(), json!([]));
    assert_eq!(app.get("/_debugbar/requests?kind=job").await.json(), json!([]));
}

#[laravel::test(app = create)]
async fn the_history_can_be_cleared(app: Application) {
    app.get("/page").await;

    app.delete("/_debugbar/requests").await.assert_status(204);

    assert_eq!(app.get("/_debugbar/requests").await.json(), json!([]));
}

#[laravel::test(app = create)]
async fn a_public_address_cannot_read_the_history_or_a_record(app: Application) {
    let id = app.get("/page").await.header("x-debugbar-id").unwrap().to_owned();

    app.get("/_debugbar/requests")
        .with_ip([8, 8, 8, 8])
        .await
        .assert_forbidden();
    app.get(format!("/_debugbar/requests/{id}"))
        .with_ip([8, 8, 8, 8])
        .await
        .assert_forbidden();
    app.get(format!("/_debugbar/requests/{id}"))
        .with_ip([192, 168, 1, 5])
        .await
        .assert_ok();
}

#[laravel::test]
async fn open_storage_lets_any_address_in_and_closed_storage_hides_the_history() {
    let open = configure().with_envs([("DEBUGBAR_OPEN_STORAGE", "true")]).create();
    open.get("/_debugbar/requests").with_ip([8, 8, 8, 8]).await.assert_ok();

    let closed = configure().with_envs([("DEBUGBAR_OPEN_STORAGE", "false")]).create();
    let id = closed.get("/page").await.header("x-debugbar-id").unwrap().to_owned();
    closed.get("/_debugbar/requests").await.assert_forbidden();
    closed.get(format!("/_debugbar/requests/{id}")).await.assert_ok();
}

#[laravel::test(app = create)]
async fn the_cli_lists_shows_and_clears_stored_records(app: Application) {
    app.get("/page").await;
    app.get("/bound").await;

    app.command("debugbar:find")
        .await
        .assert_successful()
        .assert_output_contains("/bound")
        .assert_output_contains("/page");
    app.command("debugbar:find --uri /pa*")
        .await
        .assert_successful()
        .assert_output_missing("/bound");
    app.command("debugbar:get latest")
        .await
        .assert_successful()
        .assert_output_contains("/bound");
    app.command("debugbar:queries latest")
        .await
        .assert_successful()
        .assert_error_output_contains("4 queries")
        .assert_output_contains("select ? + 1");
    app.command("debugbar:get 42").await.assert_exit_code(1);
    app.get("/data").await;
    app.command("debugbar:queries latest")
        .await
        .assert_error_output_contains("1 queries in")
        .assert_error_output_missing("-0.00");
    app.command("debugbar:clear").await.assert_successful();
    app.command("debugbar:find")
        .await
        .assert_error_output_contains("no stored records");
}

#[laravel::test(app = create)]
async fn the_cli_lists_only_records_with_duplicate_queries_when_asked_for_issues(app: Application) {
    app.get("/page").await;
    app.get("/data").await;

    app.command("debugbar:find --issues")
        .await
        .assert_successful()
        .assert_output_contains("/page")
        .assert_output_missing("/data");
}

#[laravel::test]
async fn file_storage_keeps_records_for_another_process() {
    let directory = std::env::temp_dir().join(format!("debugbar-file-{}", std::process::id()));
    let path = directory.display().to_string();
    let web = configure()
        .with_envs([("DEBUGBAR_STORAGE", "file"), ("DEBUGBAR_STORAGE_PATH", path.as_str())])
        .create();
    let id = web.get("/page").await.header("x-debugbar-id").unwrap().to_owned();

    let cli = configure()
        .with_envs([("DEBUGBAR_STORAGE", "file"), ("DEBUGBAR_STORAGE_PATH", path.as_str())])
        .create();
    cli.command(&format!("debugbar:get {id} --json"))
        .await
        .assert_successful()
        .assert_output_contains("\"uri\": \"/page\"");

    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_soft_limit_drops_details_and_the_hard_limit_drops_queries() {
    let app = configure()
        .with_envs([("DEBUGBAR_QUERY_SOFT_LIMIT", "2"), ("DEBUGBAR_QUERY_HARD_LIMIT", "3")])
        .create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"].as_array().unwrap().len(), 3);
    assert_eq!(record["queries_excluded"], 1);
    assert_eq!(record["queries"][1]["bindings"], json!(["<i32>"]));
    assert_eq!(record["queries"][2]["bindings"], json!([]));
    assert_eq!(record["queries"][2]["bindings_hidden"], true);
    let messages: Vec<&str> = record["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["message"].as_str().unwrap())
        .collect();
    assert!(messages.iter().any(|message| message.contains("soft limit of 2")));
    assert!(messages.iter().any(|message| message.contains("hard limit of 3")));
}

#[laravel::test]
async fn queries_from_excluded_paths_are_counted_but_not_listed() {
    let app = configure()
        .with_envs([("DEBUGBAR_QUERY_EXCLUDE_PATHS", "tests/common")])
        .create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"], json!([]));
    assert_eq!(record["queries_excluded"], 4);
}

#[laravel::test]
async fn excluded_queries_do_not_add_the_soft_limit_message() {
    let app = configure()
        .with_envs([
            ("DEBUGBAR_QUERY_SOFT_LIMIT", "0"),
            ("DEBUGBAR_QUERY_EXCLUDE_PATHS", "tests/common"),
        ])
        .create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries_excluded"], 4);
    assert_eq!(record["messages"], json!([]));
}

#[laravel::test]
async fn the_soft_limit_message_appears_once_when_a_kept_query_passes_it() {
    let app = configure().with_envs([("DEBUGBAR_QUERY_SOFT_LIMIT", "1")]).create();

    let record = record_of(&app, "/bound").await;

    let messages = record["messages"].as_array().unwrap();
    let soft = messages
        .iter()
        .filter(|message| message["message"].as_str().unwrap().contains("soft limit of 1"))
        .count();
    assert_eq!(soft, 1);
}

#[laravel::test]
async fn only_slow_queries_can_be_kept() {
    let app = configure()
        .with_envs([
            ("DEBUGBAR_ONLY_SLOW_QUERIES", "true"),
            ("DEBUGBAR_SLOW_QUERY_MS", "100000"),
        ])
        .create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"], json!([]));
    assert_eq!(record["queries_excluded"], 4);
}

#[laravel::test]
async fn a_select_without_bindings_can_be_run_again_when_allowed() {
    let app = configure().with_envs([("DEBUGBAR_SHOW_QUERY_RESULT", "true")]).create();

    let data = app.get("/data").await.header("x-debugbar-id").unwrap().to_owned();
    let bound = app.get("/bound").await.header("x-debugbar-id").unwrap().to_owned();

    let result = app
        .get(format!("/_debugbar/requests/{data}/queries/0/result"))
        .await
        .assert_ok()
        .json();
    assert_eq!(result["rows"], json!([[1]]));
    assert_eq!(result["columns"].as_array().unwrap().len(), 1);
    app.get(format!("/_debugbar/requests/{bound}/queries/0/result"))
        .await
        .assert_status(422);
}

#[laravel::test]
async fn queries_cannot_be_run_again_when_turned_off() {
    let app = configure()
        .with_envs([("DEBUGBAR_SHOW_QUERY_RESULT", "false")])
        .create();

    let id = app.get("/data").await.header("x-debugbar-id").unwrap().to_owned();

    app.get(format!("/_debugbar/requests/{id}/queries/0/result"))
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn the_cli_explains_each_select(app: Application) {
    app.get("/data").await;

    app.command("debugbar:queries latest --explain")
        .await
        .assert_successful()
        .assert_output_contains("Plan for query #0:");
}

#[laravel::test(app = create)]
async fn a_request_records_its_handler_and_where_its_route_is_registered(app: Application) {
    let registered = include_str!("common/mod.rs")
        .lines()
        .position(|line| line.contains(r#"route.get("/data", data);"#))
        .unwrap()
        + 1;

    let record = record_of(&app, "/data").await;

    assert_eq!(record["route"], "/data");
    assert!(
        record["handler"].as_str().unwrap().ends_with("common::data"),
        "{}",
        record["handler"]
    );
    assert_eq!(record["handler_location"], format!("tests/common/mod.rs:{registered}"));
}

#[laravel::test(app = create)]
async fn a_request_records_the_middleware_of_its_route(app: Application) {
    let record = record_of(&app, "/data").await;

    let middleware: Vec<&str> = record["middleware"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert!(
        middleware.iter().any(|name| name.ends_with("CollectSession")),
        "{middleware:?}"
    );
}

#[laravel::test(app = create)]
async fn a_streamed_response_is_recorded_once_its_body_ends(app: Application) {
    let response = app.get("/stream").await;
    assert_eq!(response.text(), "chunk 0;chunk 1;");
    let id = response.header("x-debugbar-id").unwrap().to_owned();

    let record = app.get(format!("/_debugbar/requests/{id}")).await.assert_ok().json();

    assert!(
        record["duration_ms"].as_f64().unwrap() >= 120.0,
        "{}",
        record["duration_ms"]
    );
}

#[laravel::test]
async fn database_storage_keeps_the_newest_records_in_a_migrated_table() {
    let file = std::env::temp_dir().join(format!("debugbar-database-storage-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let url = format!("sqlite://{}?mode=rwc", file.display());
    let app = configure()
        .with_envs([("DEBUGBAR_STORAGE", "database"), ("DEBUGBAR_HISTORY", "2")])
        .with_config(move |config, _| {
            config
                .section_mut::<laravel::config::database::Database>()
                .add_connection("sqlite", laravel::config::database::ConnectionConfig::new(url.as_str()));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/stored", stored);
            });
        })
        .create();
    app.command("migrate --force").await.assert_successful();

    let first = record_of(&app, "/page").await;
    let second = record_of(&app, "/data").await;
    let third = record_of(&app, "/bound").await;
    let summaries = app.get("/_debugbar/requests").await.assert_ok().json();

    assert_eq!(third["uri"], "/bound");
    assert_eq!(summaries[0]["id"], third["id"]);
    app.get("/stored")
        .await
        .assert_ok()
        .assert_see(&format!("[{}, {}]", second["id"], third["id"]));
    assert!(first["id"].as_u64().unwrap() < second["id"].as_u64().unwrap());

    let streamed = app.get("/stream").await.header("x-debugbar-id").unwrap().to_owned();
    let mut found = false;
    for _ in 0..50 {
        if app.get(format!("/_debugbar/requests/{streamed}")).await.status() == 200 {
            found = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(found, "the streamed record was never stored");
    let _ = std::fs::remove_file(&file);
}

async fn stored() -> laravel::Result<String> {
    let ids = laravel::db::query!("SELECT id FROM debugbar_records ORDER BY id")
        .select_as::<i64>()
        .await?;

    Ok(format!("{ids:?}"))
}

#[laravel::test]
async fn the_records_table_is_migrated_only_for_database_storage() {
    let with = configure().with_envs([("DEBUGBAR_STORAGE", "database")]).create();
    let without = create();

    with.command("migrate:status")
        .await
        .assert_successful()
        .assert_output_contains("create_debugbar_records_table");
    without
        .command("migrate:status")
        .await
        .assert_successful()
        .assert_output_missing("create_debugbar_records_table");
}
