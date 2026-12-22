#[allow(dead_code)]
mod common;

use common::*;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::MessagesLayer;
use tracing_subscriber::layer::SubscriberExt as _;

fn app() -> Application {
    configure().with_envs([("SMS_FROM", "+15555550100")]).create()
}

fn entry<'a>(record: &'a Value, list: &str, message: &str) -> Option<&'a Value> {
    record[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["message"] == message)
}

#[laravel::test(app = app)]
async fn mail_sms_and_log_broadcasts_sent_through_the_framework_are_recorded_as_their_concept(app: Application) {
    let _logging = tracing::subscriber::set_default(tracing_subscriber::registry().with(MessagesLayer::default()));

    let record = record_of(&app, "/notify").await;

    let mail = entry(&record, "activity", "Mail sent").unwrap();
    assert_eq!(mail["kind"], "mail");
    assert!(mail["duration_ms"].is_f64(), "{mail}");

    let sms = entry(&record, "activity", "SMS sent").unwrap();
    assert_eq!(sms["kind"], "notification");
    assert!(sms["duration_ms"].is_f64(), "{sms}");
    assert!(sms["fields"].as_array().unwrap().contains(&json!(["sender", "log"])));
    assert!(entry(&record, "messages", "SMS logged").is_some());
    assert!(entry(&record, "activity", "SMS logged").is_none());

    let broadcast = entry(&record, "activity", "Broadcasting event").unwrap();
    assert_eq!(broadcast["kind"], "broadcast");
    assert_eq!(broadcast["duration_ms"], Value::Null);
    assert!(
        broadcast["fields"]
            .as_array()
            .unwrap()
            .contains(&json!(["event", "OrderShipped"]))
    );
}
