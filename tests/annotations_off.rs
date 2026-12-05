#[allow(dead_code)]
mod common;

use std::io;

use common::configure;
use laravel::testing::prelude::*;
use laravel_rust_debugbar::{MemoryStorage, RequestRecord, RequestSummary, Storage, use_storage};

#[derive(Default)]
struct RecordsOnly(MemoryStorage);

#[async_trait::async_trait]
impl Storage for RecordsOnly {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        self.0.save(record).await
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        self.0.find(id).await
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        self.0.summaries().await
    }

    async fn clear(&self) -> io::Result<()> {
        self.0.clear().await
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        self.0.prune(keep, oldest).await
    }
}

#[laravel::test]
async fn a_storage_without_annotations_turns_them_off() {
    use_storage(RecordsOnly::default());
    let app = configure().create();

    app.get("/page").await.assert_see(r#""annotations":false"#);
    app.get("/_debugbar/annotations").await.assert_not_found();
    app.post("/_debugbar/annotations")
        .json(json!({ "note": "Make it blue", "selector": "main" }))
        .await
        .assert_not_found();
    app.command("debugbar:annotations").await.assert_failed();
}
