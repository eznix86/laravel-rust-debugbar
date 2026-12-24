use std::sync::atomic::{AtomicU64, Ordering};

use super::Storage;
use crate::history::{RecordKind, RequestRecord};

pub(super) fn directory() -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "debugbar-storage-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

pub(super) fn record(id: u64) -> RequestRecord {
    RequestRecord::new(id, RecordKind::Request, "GET", format!("/pages/{id}"))
}

pub(super) async fn ids(storage: &dyn Storage) -> Vec<u64> {
    storage
        .summaries()
        .await
        .unwrap()
        .iter()
        .map(|summary| summary.id)
        .collect()
}

pub(super) async fn keeps_records_and_lists_the_newest_first(storage: &dyn Storage) {
    storage.save(&record(1)).await.unwrap();
    storage.save(&record(2)).await.unwrap();

    assert_eq!(ids(storage).await, [2, 1]);
    assert_eq!(storage.find(1).await.unwrap().unwrap().uri, "/pages/1");
    assert!(storage.find(3).await.unwrap().is_none());
}

pub(super) async fn saved_up_to(storage: &dyn Storage, last: u64) {
    for id in 1..=last {
        storage.save(&record(id)).await.unwrap();
    }
}

pub(super) fn annotation(id: u64, note: &str) -> crate::annotations::Annotation {
    serde_json::from_value(serde_json::json!({
        "id": id, "status": "pending", "created_ms": 0, "resolved_ms": null, "note": note,
        "url": "", "path": "/", "selector": "main", "element": { "tag": "main", "text": "", "id": null, "classes": [] },
        "request_id": null, "request": null, "view_file": null, "page_file": null, "component": null,
    }))
    .unwrap()
}

pub(super) async fn keeps_annotations_through_pruning_and_clearing(storage: &dyn Storage) {
    let store = storage.annotation_store().unwrap();
    for saved in [
        annotation(2, "second"),
        annotation(1, "first"),
        annotation(2, "second, edited"),
    ] {
        store.save_annotation(&saved).await.unwrap();
    }
    storage.save(&record(1)).await.unwrap();
    storage.prune(0, u64::MAX).await.unwrap();
    storage.clear().await.unwrap();

    let notes: Vec<String> = store
        .annotations()
        .await
        .unwrap()
        .into_iter()
        .map(|kept| kept.note)
        .collect();
    assert_eq!(notes, ["first", "second, edited"]);
}

pub(super) async fn deletes_an_annotation_once(storage: &dyn Storage) {
    let store = storage.annotation_store().unwrap();
    store.save_annotation(&annotation(1, "first")).await.unwrap();
    store.save_annotation(&annotation(2, "second")).await.unwrap();

    let first_time = store.delete_annotation(1).await.unwrap();
    let second_time = store.delete_annotation(1).await.unwrap();

    assert!(first_time);
    assert!(!second_time);
    assert_eq!(store.annotations().await.unwrap().len(), 1);
}

pub(super) async fn prunes_records_older_than_the_cutoff_whatever_the_count(storage: &dyn Storage) {
    saved_up_to(storage, 4).await;

    storage.prune(50, 3).await.unwrap();

    assert_eq!(ids(storage).await, [4, 3]);
    assert!(storage.find(1).await.unwrap().is_none());
}
