#[allow(dead_code)]
mod common;

use common::*;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::MessagesLayer;
use tracing_subscriber::layer::SubscriberExt as _;

const PARTS: [&str; 16] = [
    "queries",
    "messages",
    "timeline",
    "headers",
    "cookies",
    "session",
    "body",
    "environment",
    "memory",
    "route",
    "inertia",
    "cache",
    "mail",
    "notification",
    "broadcast",
    "exceptions",
];

fn present(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}

fn has_activity(record: &Value, kind: &str) -> bool {
    record["activity"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["kind"] == kind)
}

fn parts_with_data(record: &Value) -> Vec<&'static str> {
    let any = |fields: &[&str]| fields.iter().any(|field| present(&record[*field]));
    let found = [
        ("queries", any(&["queries"])),
        ("messages", any(&["messages"])),
        ("timeline", any(&["measures", "phases"])),
        ("headers", any(&["request_headers", "response_headers"])),
        ("cookies", any(&["cookies"])),
        ("session", any(&["session"])),
        ("body", any(&["request_body"])),
        ("environment", any(&["environment"])),
        ("memory", any(&["memory_peak_bytes", "memory_request_peak_bytes"])),
        ("route", any(&["route", "handler", "handler_location", "middleware"])),
        (
            "inertia",
            any(&["inertia_component", "inertia_props", "inertia_page_file"]),
        ),
        ("cache", has_activity(record, "cache")),
        ("mail", has_activity(record, "mail")),
        ("notification", has_activity(record, "notification")),
        ("broadcast", has_activity(record, "broadcast")),
        ("exceptions", has_activity(record, "exceptions")),
    ];

    found.into_iter().filter(|(_, on)| *on).map(|(name, _)| name).collect()
}

async fn parts_left_when_off(collectors: &str) -> Vec<&'static str> {
    let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::default()));
    let app = configure_with([
        ("SMS_FROM", "+15555550100"),
        ("DEBUGBAR_DISABLED_COLLECTORS", collectors),
    ])
    .create();
    let response = app
        .post("/everything")
        .header("cookie", "theme=dark")
        .form([("email", "taylor@laravel.com")])
        .await;
    let record = record_from(&app, &response).await;

    parts_with_data(&record)
}

fn all_but(part: &str) -> Vec<&str> {
    PARTS.into_iter().filter(|name| *name != part).collect()
}

#[laravel::test]
async fn every_part_of_a_record_has_data_when_no_collector_is_disabled() {
    let parts = parts_left_when_off("").await;

    assert_eq!(parts, PARTS);
}

#[laravel::test]
async fn disabling_the_queries_collector_empties_the_queries_and_counts_them_as_excluded() {
    let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::default()));
    let app = configure_with([("DEBUGBAR_DISABLED_COLLECTORS", "queries")]).create();

    let record = record_of(&app, "/page").await;

    assert_eq!(record["queries"], json!([]));
    assert_eq!(record["queries_excluded"], 2);
}

#[laravel::test]
async fn the_collector_names_are_trimmed_and_case_insensitive() {
    let parts = parts_left_when_off(" Queries , MESSAGES").await;

    let expected: Vec<_> = PARTS
        .into_iter()
        .filter(|part| !["queries", "messages"].contains(part))
        .collect();
    assert_eq!(parts, expected);
}

#[laravel::test]
async fn disabling_queries_leaves_the_other_parts() {
    let parts = parts_left_when_off("queries").await;

    assert_eq!(parts, all_but("queries"));
}

#[laravel::test]
async fn disabling_messages_leaves_the_other_parts() {
    let parts = parts_left_when_off("messages").await;

    assert_eq!(parts, all_but("messages"));
}

#[laravel::test]
async fn disabling_timeline_leaves_the_other_parts() {
    let parts = parts_left_when_off("timeline").await;

    assert_eq!(parts, all_but("timeline"));
}

#[laravel::test]
async fn disabling_headers_leaves_the_other_parts() {
    let parts = parts_left_when_off("headers").await;

    assert_eq!(parts, all_but("headers"));
}

#[laravel::test]
async fn disabling_cookies_leaves_the_other_parts() {
    let parts = parts_left_when_off("cookies").await;

    assert_eq!(parts, all_but("cookies"));
}

#[laravel::test]
async fn disabling_session_leaves_the_other_parts() {
    let parts = parts_left_when_off("session").await;

    assert_eq!(parts, all_but("session"));
}

#[laravel::test]
async fn disabling_body_leaves_the_other_parts() {
    let parts = parts_left_when_off("body").await;

    assert_eq!(parts, all_but("body"));
}

#[laravel::test]
async fn disabling_environment_leaves_the_other_parts() {
    let parts = parts_left_when_off("environment").await;

    assert_eq!(parts, all_but("environment"));
}

#[laravel::test]
async fn disabling_memory_leaves_the_other_parts() {
    let parts = parts_left_when_off("memory").await;

    assert_eq!(parts, all_but("memory"));
}

#[laravel::test]
async fn disabling_route_leaves_the_other_parts() {
    let parts = parts_left_when_off("route").await;

    assert_eq!(parts, all_but("route"));
}

#[laravel::test]
async fn disabling_inertia_leaves_the_other_parts() {
    let parts = parts_left_when_off("inertia").await;

    assert_eq!(parts, all_but("inertia"));
}

#[laravel::test]
async fn disabling_cache_leaves_the_other_parts() {
    let parts = parts_left_when_off("cache").await;

    assert_eq!(parts, all_but("cache"));
}

#[laravel::test]
async fn disabling_mail_leaves_the_other_parts() {
    let parts = parts_left_when_off("mail").await;

    assert_eq!(parts, all_but("mail"));
}

#[laravel::test]
async fn disabling_notification_leaves_the_other_parts() {
    let parts = parts_left_when_off("notification").await;

    assert_eq!(parts, all_but("notification"));
}

#[laravel::test]
async fn disabling_broadcast_leaves_the_other_parts() {
    let parts = parts_left_when_off("broadcast").await;

    assert_eq!(parts, all_but("broadcast"));
}

#[laravel::test]
async fn disabling_exceptions_leaves_the_other_parts() {
    let parts = parts_left_when_off("exceptions").await;

    assert_eq!(parts, all_but("exceptions"));
}
