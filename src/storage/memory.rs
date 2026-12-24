use std::collections::VecDeque;
use std::io;
use std::sync::{Mutex, PoisonError};

use super::{Storage, lock, remove, upsert};
use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

#[derive(Default)]
pub struct MemoryStorage {
    records: Mutex<VecDeque<RequestRecord>>,
    annotations: Mutex<Vec<Annotation>>,
}

#[async_trait::async_trait]
impl Storage for MemoryStorage {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        self.records().push_back(record.clone());
        Ok(())
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        Ok(self.records().iter().find(|record| record.id == id).cloned())
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        Ok(self.records().iter().rev().map(RequestRecord::summary).collect())
    }

    async fn clear(&self) -> io::Result<()> {
        self.records().clear();
        Ok(())
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        let mut records = self.records();
        while records.len() > keep || records.front().is_some_and(|record| record.id < oldest) {
            records.pop_front();
        }
        Ok(())
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl AnnotationStore for MemoryStorage {
    async fn annotations(&self) -> io::Result<Vec<Annotation>> {
        Ok(lock(&self.annotations).clone())
    }

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()> {
        upsert(&mut lock(&self.annotations), annotation);
        Ok(())
    }

    async fn delete_annotation(&self, id: u64) -> io::Result<bool> {
        Ok(remove(&mut lock(&self.annotations), id))
    }
}

impl MemoryStorage {
    fn records(&self) -> std::sync::MutexGuard<'_, VecDeque<RequestRecord>> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::MemoryStorage;
    use crate::storage::contract::{
        deletes_an_annotation_once, keeps_annotations_through_pruning_and_clearing,
        keeps_records_and_lists_the_newest_first, prunes_records_older_than_the_cutoff_whatever_the_count,
    };

    #[tokio::test]
    async fn memory_storage_keeps_records_and_lists_the_newest_first() {
        keeps_records_and_lists_the_newest_first(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn memory_storage_deletes_an_annotation_once() {
        deletes_an_annotation_once(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn memory_storage_keeps_annotations_through_pruning_and_clearing() {
        keeps_annotations_through_pruning_and_clearing(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn memory_storage_prunes_records_older_than_the_cutoff_whatever_the_count() {
        prunes_records_older_than_the_cutoff_whatever_the_count(&MemoryStorage::default()).await;
    }
}
