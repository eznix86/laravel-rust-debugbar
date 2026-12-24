use std::io;
use std::sync::{Mutex, PoisonError};

use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

mod database;
mod file;
mod memory;
#[cfg(feature = "redis-storage")]
mod redis;
#[cfg(feature = "sqlite-storage")]
mod sqlite;

#[cfg(test)]
mod contract;

pub use database::DatabaseStorage;
pub use file::FileStorage;
pub use memory::MemoryStorage;
#[cfg(feature = "redis-storage")]
pub use redis::RedisStorage;
#[cfg(feature = "sqlite-storage")]
pub use sqlite::SqliteStorage;

#[async_trait::async_trait]
pub trait Storage: Send + Sync {
    async fn save(&self, record: &RequestRecord) -> io::Result<()>;

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>>;

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>>;

    async fn clear(&self) -> io::Result<()>;

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()>;

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        None
    }
}

static CUSTOM: std::sync::OnceLock<std::sync::Arc<dyn Storage>> = std::sync::OnceLock::new();

pub fn use_storage(storage: impl Storage + 'static) -> bool {
    CUSTOM.set(std::sync::Arc::new(storage)).is_ok()
}

pub fn custom() -> Option<std::sync::Arc<dyn Storage>> {
    CUSTOM.get().cloned()
}

#[async_trait::async_trait]
impl<T: Storage + ?Sized> Storage for Box<T> {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        (**self).save(record).await
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        (**self).find(id).await
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        (**self).summaries().await
    }

    async fn clear(&self) -> io::Result<()> {
        (**self).clear().await
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        (**self).prune(keep, oldest).await
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        (**self).annotation_store()
    }
}

#[async_trait::async_trait]
impl<T: Storage + ?Sized> Storage for std::sync::Arc<T> {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        (**self).save(record).await
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        (**self).find(id).await
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        (**self).summaries().await
    }

    async fn clear(&self) -> io::Result<()> {
        (**self).clear().await
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        (**self).prune(keep, oldest).await
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        (**self).annotation_store()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn upsert(annotations: &mut Vec<Annotation>, annotation: &Annotation) {
    match annotations.iter_mut().find(|kept| kept.id == annotation.id) {
        Some(kept) => *kept = annotation.clone(),
        None => annotations.push(annotation.clone()),
    }
    annotations.sort_by_key(|annotation| annotation.id);
}

fn remove(annotations: &mut Vec<Annotation>, id: u64) -> bool {
    let before = annotations.len();
    annotations.retain(|annotation| annotation.id != id);
    annotations.len() != before
}
