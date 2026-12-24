#[allow(dead_code)]
mod common;

use common::*;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::{DebugbarServiceProvider, FileStorage, RecordKind, RequestRecord, Storage};

fn messages_of(record: &Value) -> Vec<&str> {
    record["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["message"].as_str().unwrap())
        .collect()
}

async fn command_json(app: &Application, command: &str) -> Value {
    let output = app.command(command).await;

    serde_json::from_str(output.output()).unwrap()
}

async fn visit(app: &Application, paths: &[&str]) {
    for path in paths {
        app.get(*path).await;
    }
}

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
    let record = record_of(&app, "/page").await;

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
    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test(app = create)]
async fn a_measured_part_of_a_request_is_recorded_with_its_label(app: Application) {
    let record = record_of(&app, "/data").await;

    assert_eq!(record["measures"][0]["label"], "slow part");
}

#[laravel::test(app = create)]
async fn a_single_query_is_not_a_duplicate(app: Application) {
    let record = record_of(&app, "/data").await;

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
async fn a_disabled_bar_leaves_responses_alone() {
    let app = configure_with([("DEBUGBAR_ENABLED", "false")]).create();

    let response = app.get("/page").await;

    response
        .assert_ok()
        .assert_header_missing("x-debugbar-id")
        .assert_dont_see("debugbar");
}

#[laravel::test]
async fn a_disabled_bar_serves_no_history() {
    let app = configure_with([("DEBUGBAR_ENABLED", "false")]).create();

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
    let record = record_of(&app, "/bound").await;
    let queries = &record["queries"];

    assert_eq!(queries[0]["bindings"], json!(["<i32>"]));
    assert_eq!(queries[0]["bindings_hidden"], true);
    assert_eq!(queries[0]["duplicate"], false);
    assert_eq!(queries[1]["duplicate"], false);
    assert_eq!(queries[2]["bindings"], json!(["3"]));
    assert_eq!(queries[2]["duplicate"], true);
    assert_eq!(queries[3]["duplicate"], true);
}

#[laravel::test(app = create)]
async fn an_inertia_page_records_its_component_and_props(app: Application) {
    let record = record_of(&app, "/inertia").await;

    assert_eq!(record["inertia_component"], "Users/Show");
    assert_eq!(record["inertia_props"], json!({ "user": { "name": "Taylor" } }));
}

#[laravel::test]
async fn a_secret_request_header_is_masked_and_the_others_are_kept_when_secrets_are_hidden() {
    let app = configure_with([("DEBUGBAR_HIDE_SECRETS", "true")]).create();
    let response = app
        .get("/inertia")
        .header("authorization", "Bearer secret")
        .header("x-trace", "abc")
        .await;

    let record = record_from(&app, &response).await;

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
}

#[laravel::test(app = create)]
async fn a_secret_request_header_is_shown_by_default(app: Application) {
    let response = app.get("/inertia").header("authorization", "Bearer secret").await;

    let record = record_from(&app, &response).await;

    assert!(
        record["request_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["authorization", "Bearer secret"]))
    );
}

#[laravel::test(app = create)]
async fn response_headers_are_recorded(app: Application) {
    let record = record_of(&app, "/inertia").await;

    assert!(
        record["response_headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-team", "blue"]))
    );
}

#[laravel::test]
async fn headers_and_props_are_left_out_when_their_settings_are_off() {
    let app = configure_with([
        ("DEBUGBAR_COLLECT_HEADERS", "false"),
        ("DEBUGBAR_COLLECT_INERTIA_PROPS", "false"),
    ])
    .create();

    let record = record_of(&app, "/inertia").await;

    assert_eq!(record["inertia_component"], "Users/Show");
    assert_eq!(record["inertia_props"], Value::Null);
    assert_eq!(record["request_headers"], json!([]));
    assert_eq!(record["response_headers"], json!([]));
}

#[laravel::test]
async fn extra_header_names_can_be_masked() {
    let app = configure_with([("DEBUGBAR_MASKED", "x-trace, x-team")]).create();
    let response = app.get("/inertia").header("x-trace", "abc").await;

    let record = record_from(&app, &response).await;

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
async fn a_select_can_be_explained(app: Application) {
    let id = record_id(&app, "/insert").await;
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    let plan = app
        .get(format!("/_debugbar/requests/{id}/queries/1/explain"))
        .await
        .assert_ok()
        .json();

    assert_eq!(record["queries"][1]["explainable"], true);
    assert!(plan["plan"].as_array().is_some_and(|lines| !lines.is_empty()));
}

#[laravel::test(app = create)]
async fn a_statement_other_than_a_select_cannot_be_explained(app: Application) {
    let id = record_id(&app, "/insert").await;
    let record = app.get(format!("/_debugbar/requests/{id}")).await.json();

    let response = app.get(format!("/_debugbar/requests/{id}/queries/0/explain")).await;

    assert_eq!(record["queries"][0]["explainable"], false);
    response.assert_status(422);
}

#[laravel::test(app = create)]
async fn an_unknown_query_index_cannot_be_explained(app: Application) {
    let id = record_id(&app, "/insert").await;

    let response = app.get(format!("/_debugbar/requests/{id}/queries/9/explain")).await;

    response.assert_not_found();
}

#[laravel::test]
async fn explain_can_be_turned_off() {
    let app = configure_with([("DEBUGBAR_EXPLAIN", "false")]).create();
    let id = record_id(&app, "/insert").await;

    let response = app.get(format!("/_debugbar/requests/{id}/queries/1/explain")).await;

    response.assert_status(422);
}

#[laravel::test(app = create)]
async fn the_history_filters_by_uri(app: Application) {
    visit(&app, &["/page", "/data", "/bound"]).await;

    let summaries = app.get("/_debugbar/requests?uri=/da*").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 1);
    assert_eq!(summaries[0]["uri"], "/data");
    assert_eq!(summaries[0]["kind"], "request");
    assert_eq!(summaries[0]["ip"], "127.0.0.1");
}

#[laravel::test(app = create)]
async fn the_history_pages_with_a_limit_and_an_offset(app: Application) {
    visit(&app, &["/page", "/data", "/bound"]).await;

    let summaries = app.get("/_debugbar/requests?limit=1&offset=1").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 1);
    assert_eq!(summaries[0]["uri"], "/data");
}

#[laravel::test(app = create)]
async fn the_history_filters_by_method(app: Application) {
    visit(&app, &["/page", "/data", "/bound"]).await;

    let summaries = app.get("/_debugbar/requests?method=POST").await.json();

    assert_eq!(summaries, json!([]));
}

#[laravel::test(app = create)]
async fn the_history_filters_by_kind(app: Application) {
    visit(&app, &["/page", "/data", "/bound"]).await;

    let summaries = app.get("/_debugbar/requests?kind=job").await.json();

    assert_eq!(summaries, json!([]));
}

#[laravel::test(app = create)]
async fn the_history_can_be_cleared(app: Application) {
    app.get("/page").await;

    app.delete("/_debugbar/requests").await.assert_status(204);

    assert_eq!(app.get("/_debugbar/requests").await.json(), json!([]));
}

#[laravel::test(app = create)]
async fn a_public_address_cannot_read_the_history(app: Application) {
    app.get("/page").await;

    let response = app.get("/_debugbar/requests").with_ip([8, 8, 8, 8]).await;

    response.assert_forbidden();
}

#[laravel::test(app = create)]
async fn a_public_address_cannot_read_a_record(app: Application) {
    let id = record_id(&app, "/page").await;

    let response = app.get(format!("/_debugbar/requests/{id}")).with_ip([8, 8, 8, 8]).await;

    response.assert_forbidden();
}

#[laravel::test(app = create)]
async fn a_private_network_address_can_read_a_record(app: Application) {
    let id = record_id(&app, "/page").await;

    let response = app
        .get(format!("/_debugbar/requests/{id}"))
        .with_ip([192, 168, 1, 5])
        .await;

    response.assert_ok();
}

#[laravel::test]
async fn open_storage_lets_any_address_read_the_history() {
    let app = configure_with([("DEBUGBAR_OPEN_STORAGE", "true")]).create();

    let response = app.get("/_debugbar/requests").with_ip([8, 8, 8, 8]).await;

    response.assert_ok();
}

#[laravel::test]
async fn closed_storage_hides_the_history_but_not_a_record() {
    let app = configure_with([("DEBUGBAR_OPEN_STORAGE", "false")]).create();
    let id = record_id(&app, "/page").await;

    let history = app.get("/_debugbar/requests").await;
    let record = app.get(format!("/_debugbar/requests/{id}")).await;

    history.assert_forbidden();
    record.assert_ok();
}

#[laravel::test(app = create)]
async fn the_find_command_lists_every_stored_record(app: Application) {
    visit(&app, &["/page", "/bound"]).await;

    app.command("debugbar:find")
        .await
        .assert_successful()
        .assert_output_contains("/bound")
        .assert_output_contains("/page");
}

#[laravel::test(app = create)]
async fn the_find_command_keeps_the_records_matching_the_uri(app: Application) {
    visit(&app, &["/page", "/bound"]).await;

    app.command("debugbar:find --uri /pa*")
        .await
        .assert_successful()
        .assert_output_contains("/page")
        .assert_output_missing("/bound");
}

#[laravel::test(app = create)]
async fn the_get_command_shows_the_latest_record(app: Application) {
    visit(&app, &["/page", "/bound"]).await;

    app.command("debugbar:get latest")
        .await
        .assert_successful()
        .assert_output_contains("/bound");
}

#[laravel::test(app = create)]
async fn the_get_command_fails_for_an_unknown_record(app: Application) {
    app.command("debugbar:get 42").await.assert_exit_code(1);
}

#[laravel::test(app = create)]
async fn the_queries_command_lists_the_queries_of_a_record(app: Application) {
    visit(&app, &["/page", "/bound"]).await;

    app.command("debugbar:queries latest")
        .await
        .assert_successful()
        .assert_error_output_contains("4 queries")
        .assert_output_contains("select ? + 1");
}

#[laravel::test(app = create)]
async fn the_queries_command_counts_a_single_query(app: Application) {
    visit(&app, &["/data"]).await;

    app.command("debugbar:queries latest")
        .await
        .assert_error_output_contains("1 queries in");
}

#[laravel::test(app = create)]
async fn the_queries_command_totals_a_record_without_queries_as_zero(app: Application) {
    visit(&app, &["/inertia"]).await;

    app.command("debugbar:queries latest")
        .await
        .assert_error_output_contains("0 queries in 0.00 ms");
}

#[laravel::test(app = create)]
async fn the_clear_command_empties_the_history(app: Application) {
    visit(&app, &["/page"]).await;

    app.command("debugbar:clear").await.assert_successful();

    app.command("debugbar:find")
        .await
        .assert_error_output_contains("no stored records");
}

#[laravel::test(app = create)]
async fn the_queries_command_lists_the_repeated_query_shapes(app: Application) {
    visit(&app, &["/page"]).await;

    app.command("debugbar:queries latest")
        .await
        .assert_successful()
        .assert_error_output_contains("1 repeated shapes")
        .assert_error_output_contains("Repeated query shapes, which may be N+1 queries:")
        .assert_output_contains("Count")
        .assert_output_contains("Total");
}

#[laravel::test(app = create)]
async fn the_queries_command_reports_repeated_shapes_and_duplicates_as_json(app: Application) {
    visit(&app, &["/page"]).await;

    let report = command_json(&app, "debugbar:queries latest --json").await;

    assert_eq!(report["repeated"].as_array().unwrap().len(), 1);
    assert_eq!(report["repeated"][0]["sql"], "select 1");
    assert_eq!(report["repeated"][0]["count"], 2);
    assert_eq!(report["duplicates"], 2);
    assert_eq!(report["excluded"], 0);
    assert_eq!(report["queries"].as_array().unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn the_queries_command_plans_nothing_unless_asked(app: Application) {
    visit(&app, &["/insert"]).await;

    let report = command_json(&app, "debugbar:queries latest --json").await;

    assert_eq!(report["plans"], json!({}));
}

#[laravel::test(app = create)]
async fn the_queries_command_plans_each_select_by_its_index(app: Application) {
    visit(&app, &["/insert"]).await;

    let report = command_json(&app, "debugbar:queries latest --explain --json").await;

    assert_eq!(report["plans"].as_object().unwrap().keys().collect::<Vec<_>>(), ["1"]);
    assert!(!report["plans"]["1"].as_array().unwrap().is_empty());
}

#[laravel::test]
async fn the_queries_command_counts_the_excluded_queries() {
    let app = configure_with([("DEBUGBAR_QUERY_EXCLUDE_PATHS", "tests/common")]).create();
    visit(&app, &["/bound"]).await;

    app.command("debugbar:queries latest")
        .await
        .assert_successful()
        .assert_error_output_contains("0 queries in 0.00 ms, 4 excluded");
}

fn one_record_of_each_kind(name: &str) -> (Application, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("debugbar-kinds-{name}-{}", std::process::id()));
    let storage = FileStorage::new(&directory);
    let records = [
        RequestRecord::new(1, RecordKind::Request, "GET", "/a-request"),
        RequestRecord::new(2, RecordKind::Command, "CLI", "orders:sync"),
        RequestRecord::new(3, RecordKind::Job, "JOB", "app::SendInvoice"),
    ];
    for record in &records {
        futures_util::FutureExt::now_or_never(storage.save(record))
            .unwrap()
            .unwrap();
    }
    let path = directory.display().to_string();
    let app = configure_with([("DEBUGBAR_STORAGE", "file"), ("DEBUGBAR_STORAGE_PATH", path.as_str())]).create();

    (app, directory)
}

#[laravel::test]
async fn the_find_command_lists_only_requests_for_the_request_kind() {
    let (app, directory) = one_record_of_each_kind("find-request");

    app.command("debugbar:find --kind request")
        .await
        .assert_successful()
        .assert_output_contains("/a-request")
        .assert_output_missing("orders:sync")
        .assert_output_missing("app::SendInvoice");

    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_find_command_lists_only_commands_for_the_command_kind() {
    let (app, directory) = one_record_of_each_kind("find-command");

    app.command("debugbar:find --kind command")
        .await
        .assert_successful()
        .assert_output_contains("orders:sync")
        .assert_output_missing("/a-request")
        .assert_output_missing("app::SendInvoice");

    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_find_command_lists_only_jobs_for_the_job_kind() {
    let (app, directory) = one_record_of_each_kind("find-job");

    app.command("debugbar:find --kind job")
        .await
        .assert_successful()
        .assert_output_contains("app::SendInvoice")
        .assert_output_missing("/a-request")
        .assert_output_missing("orders:sync");

    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_history_lists_only_requests_for_the_request_kind() {
    let (app, directory) = one_record_of_each_kind("history-request");

    let summaries = app.get("/_debugbar/requests?kind=request").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 1);
    assert_eq!(summaries[0]["uri"], "/a-request");
    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_history_lists_only_commands_for_the_command_kind() {
    let (app, directory) = one_record_of_each_kind("history-command");

    let summaries = app.get("/_debugbar/requests?kind=command").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 1);
    assert_eq!(summaries[0]["uri"], "orders:sync");
    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_history_lists_only_jobs_for_the_job_kind() {
    let (app, directory) = one_record_of_each_kind("history-job");

    let summaries = app.get("/_debugbar/requests?kind=job").await.json();

    assert_eq!(summaries.as_array().unwrap().len(), 1);
    assert_eq!(summaries[0]["uri"], "app::SendInvoice");
    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn file_storage_keeps_records_for_another_process() {
    let directory = std::env::temp_dir().join(format!("debugbar-file-{}", std::process::id()));
    let path = directory.display().to_string();
    let web = configure_with([("DEBUGBAR_STORAGE", "file"), ("DEBUGBAR_STORAGE_PATH", path.as_str())]).create();
    let id = record_id(&web, "/page").await;
    let cli = configure_with([("DEBUGBAR_STORAGE", "file"), ("DEBUGBAR_STORAGE_PATH", path.as_str())]).create();

    cli.command(&format!("debugbar:get {id} --json"))
        .await
        .assert_successful()
        .assert_output_contains("\"uri\": \"/page\"");

    std::fs::remove_dir_all(directory).unwrap();
}

#[laravel::test]
async fn the_hard_limit_drops_the_queries_past_it_and_says_so() {
    let app = configure_with([("DEBUGBAR_QUERY_SOFT_LIMIT", "2"), ("DEBUGBAR_QUERY_HARD_LIMIT", "3")]).create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"].as_array().unwrap().len(), 3);
    assert_eq!(record["queries_excluded"], 1);
    assert!(
        messages_of(&record)
            .iter()
            .any(|message| message.contains("hard limit of 3"))
    );
}

#[laravel::test]
async fn queries_past_the_soft_limit_lose_their_bindings_and_the_record_says_so() {
    let app = configure_with([("DEBUGBAR_QUERY_SOFT_LIMIT", "2"), ("DEBUGBAR_QUERY_HARD_LIMIT", "3")]).create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"][1]["bindings"], json!(["<i32>"]));
    assert_eq!(record["queries"][2]["bindings"], json!([]));
    assert_eq!(record["queries"][2]["bindings_hidden"], true);
    assert!(
        messages_of(&record)
            .iter()
            .any(|message| message.contains("soft limit of 2"))
    );
}

#[laravel::test]
async fn the_hard_limit_message_appears_once_however_many_queries_pass_it() {
    let app = configure_with([("DEBUGBAR_QUERY_HARD_LIMIT", "1")]).create();

    let record = record_of(&app, "/bound").await;

    let hard = messages_of(&record)
        .iter()
        .filter(|message| message.contains("hard limit of 1"))
        .count();
    assert_eq!(hard, 1);
    assert_eq!(record["queries_excluded"], 3);
}

#[laravel::test]
async fn queries_before_the_soft_limit_keep_their_backtrace_and_origin() {
    let app = configure_with([("DEBUGBAR_QUERY_SOFT_LIMIT", "2"), ("DEBUGBAR_QUERY_HARD_LIMIT", "3")]).create();

    let record = record_of(&app, "/bound").await;

    assert!(!record["queries"][1]["backtrace"].as_array().unwrap().is_empty());
    assert!(record["queries"][1]["origin"].is_string());
}

#[laravel::test]
async fn queries_past_the_soft_limit_lose_their_backtrace_and_origin() {
    let app = configure_with([("DEBUGBAR_QUERY_SOFT_LIMIT", "2"), ("DEBUGBAR_QUERY_HARD_LIMIT", "3")]).create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"][2]["backtrace"], json!([]));
    assert_eq!(record["queries"][2]["origin"], Value::Null);
}

#[laravel::test]
async fn queries_from_excluded_paths_are_counted_but_not_listed() {
    let app = configure_with([("DEBUGBAR_QUERY_EXCLUDE_PATHS", "tests/common")]).create();

    let record = record_of(&app, "/bound").await;

    assert_eq!(record["queries"], json!([]));
    assert_eq!(record["queries_excluded"], 4);
}

#[laravel::test]
async fn excluded_queries_do_not_add_the_soft_limit_message() {
    let app = configure_with([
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
    let app = configure_with([("DEBUGBAR_QUERY_SOFT_LIMIT", "1")]).create();

    let record = record_of(&app, "/bound").await;

    let soft = messages_of(&record)
        .iter()
        .filter(|message| message.contains("soft limit of 1"))
        .count();
    assert_eq!(soft, 1);
}

#[laravel::test]
async fn only_slow_queries_can_be_kept() {
    let app = configure_with([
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
    let app = configure_with([("DEBUGBAR_SHOW_QUERY_RESULT", "true")]).create();
    let id = record_id(&app, "/data").await;

    let result = app
        .get(format!("/_debugbar/requests/{id}/queries/0/result"))
        .await
        .assert_ok()
        .json();

    assert_eq!(result["rows"], json!([[1]]));
    assert_eq!(result["columns"].as_array().unwrap().len(), 1);
}

#[laravel::test]
async fn a_select_with_bindings_cannot_be_run_again() {
    let app = configure_with([("DEBUGBAR_SHOW_QUERY_RESULT", "true")]).create();
    let id = record_id(&app, "/bound").await;

    let response = app.get(format!("/_debugbar/requests/{id}/queries/0/result")).await;

    response.assert_status(422);
}

#[laravel::test]
async fn queries_cannot_be_run_again_when_turned_off() {
    let app = configure_with([("DEBUGBAR_SHOW_QUERY_RESULT", "false")]).create();
    let id = record_id(&app, "/data").await;

    let response = app.get(format!("/_debugbar/requests/{id}/queries/0/result")).await;

    response.assert_status(422);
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

    let middleware = strings(&record, "middleware");

    assert!(
        middleware.iter().any(|name| name.ends_with("CollectSession")),
        "{middleware:?}"
    );
}

#[laravel::test(app = create)]
async fn a_streamed_response_keeps_its_whole_body(app: Application) {
    let response = app.get("/stream").await;

    assert_eq!(response.text(), "chunk 0;chunk 1;");
}

#[laravel::test(app = create)]
async fn a_streamed_response_is_recorded_once_its_body_ends(app: Application) {
    let response = app.get("/stream").await;
    let _body = response.text();

    let record = record_from(&app, &response).await;

    assert!(
        record["duration_ms"].as_f64().unwrap() >= 120.0,
        "{}",
        record["duration_ms"]
    );
}

#[laravel::test]
async fn database_storage_keeps_the_newest_records_in_a_migrated_table() {
    let file = sqlite_file("database-storage");
    let app = sqlite_app(&file)
        .with_envs([("DEBUGBAR_HISTORY", "2")])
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

    assert_eq!(summaries[0]["id"], third["id"]);
    assert_eq!(summaries.as_array().unwrap().len(), 2);
    app.get("/stored")
        .await
        .assert_ok()
        .assert_see(&format!("[{}, {}]", second["id"], third["id"]));
    assert!(first["id"].as_u64().unwrap() < second["id"].as_u64().unwrap());
    let _ = std::fs::remove_file(&file);
}

#[laravel::test]
async fn database_storage_stores_a_streamed_record_once_its_body_ends() {
    let file = sqlite_file("database-streamed");
    let app = sqlite_app(&file).create();
    app.command("migrate --force").await.assert_successful();
    let streamed = record_id(&app, "/stream").await;

    let mut status = 0_u16;
    for _ in 0..50 {
        status = app
            .get(format!("/_debugbar/requests/{streamed}"))
            .await
            .status()
            .as_u16();
        if status == 200 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    assert_eq!(status, 200, "the streamed record was never stored");
    let _ = std::fs::remove_file(&file);
}

async fn stored() -> laravel::Result<String> {
    let ids = laravel::db::query!("SELECT id FROM debugbar_records ORDER BY id")
        .select_as::<i64>()
        .await?;

    Ok(format!("{ids:?}"))
}

#[laravel::test]
async fn the_records_table_is_migrated_for_database_storage() {
    let app = configure_with([("DEBUGBAR_STORAGE", "database")]).create();

    app.command("migrate:status")
        .await
        .assert_successful()
        .assert_output_contains("create_debugbar_records_table");
}

#[laravel::test(app = create)]
async fn the_records_table_is_not_migrated_for_other_storages(app: Application) {
    app.command("migrate:status")
        .await
        .assert_successful()
        .assert_output_missing("create_debugbar_records_table");
}

#[cfg(feature = "sqlite-storage")]
#[laravel::test]
async fn an_sqlite_storage_that_cannot_open_keeps_the_records_in_memory() {
    let app = configure_with([
        ("DEBUGBAR_STORAGE", "sqlite"),
        (
            "DEBUGBAR_STORAGE_PATH",
            "/nonexistent-debugbar-directory/debugbar.sqlite",
        ),
    ])
    .create();
    let id = record_id(&app, "/page").await;

    let response = app.get(format!("/_debugbar/requests/{id}")).await;

    response.assert_ok();
}

#[cfg(feature = "sqlite-storage")]
#[laravel::test]
async fn an_sqlite_storage_keeps_the_records_in_its_file() {
    let file = sqlite_file("sqlite-storage");
    let path = file.display().to_string();
    let app = configure_with([("DEBUGBAR_STORAGE", "sqlite"), ("DEBUGBAR_STORAGE_PATH", path.as_str())]).create();
    let id = record_id(&app, "/page").await;

    let reopened = configure_with([("DEBUGBAR_STORAGE", "sqlite"), ("DEBUGBAR_STORAGE_PATH", path.as_str())]).create();

    reopened.get(format!("/_debugbar/requests/{id}")).await.assert_ok();
    let _ = std::fs::remove_file(&file);
}
