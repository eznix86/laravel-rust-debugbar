use std::fs;
use std::io;
use std::sync::{Mutex, PoisonError};

use super::Storage;
use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

pub struct SqliteStorage {
    connection: Mutex<rusqlite::Connection>,
}

impl SqliteStorage {
    pub fn open(path: impl AsRef<std::path::Path>) -> io::Result<Self> {
        if let Some(directory) = path.as_ref().parent() {
            fs::create_dir_all(directory)?;
        }
        let connection = rusqlite::Connection::open(path).map_err(io::Error::other)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA busy_timeout = 2000;
                 CREATE TABLE IF NOT EXISTS debugbar_records (
                     id INTEGER PRIMARY KEY,
                     summary TEXT NOT NULL,
                     record TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS debugbar_annotations (
                     id INTEGER PRIMARY KEY,
                     annotation TEXT NOT NULL
                 );",
            )
            .map_err(io::Error::other)?;

        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        self.connection.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait::async_trait]
impl Storage for SqliteStorage {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        let summary = serde_json::to_string(&record.summary())?;
        let data = serde_json::to_string(record)?;
        self.connection()
            .execute(
                "INSERT OR REPLACE INTO debugbar_records (id, summary, record) VALUES (?1, ?2, ?3)",
                rusqlite::params![record.id as i64, summary, data],
            )
            .map_err(io::Error::other)?;
        Ok(())
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT record FROM debugbar_records WHERE id = ?1")
            .map_err(io::Error::other)?;
        let mut rows = statement.query([id as i64]).map_err(io::Error::other)?;

        match rows.next().map_err(io::Error::other)? {
            Some(row) => {
                let data: String = row.get(0).map_err(io::Error::other)?;
                Ok(serde_json::from_str(&data).ok())
            }
            None => Ok(None),
        }
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT summary FROM debugbar_records ORDER BY id DESC")
            .map_err(io::Error::other)?;
        let summaries = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(io::Error::other)?
            .filter_map(Result::ok)
            .filter_map(|summary| serde_json::from_str(&summary).ok())
            .collect();

        Ok(summaries)
    }

    async fn clear(&self) -> io::Result<()> {
        self.connection()
            .execute("DELETE FROM debugbar_records", [])
            .map_err(io::Error::other)?;
        Ok(())
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        self.connection()
            .execute(
                "DELETE FROM debugbar_records WHERE id < ?2 OR id NOT IN (SELECT id FROM debugbar_records ORDER BY id DESC LIMIT ?1)",
                [keep as i64, oldest as i64],
            )
            .map_err(io::Error::other)?;
        Ok(())
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl AnnotationStore for SqliteStorage {
    async fn annotations(&self) -> io::Result<Vec<Annotation>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT annotation FROM debugbar_annotations ORDER BY id")
            .map_err(io::Error::other)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(io::Error::other)?;
        rows.map(|row| Ok(serde_json::from_str(&row.map_err(io::Error::other)?)?))
            .collect()
    }

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()> {
        self.connection()
            .execute(
                "INSERT OR REPLACE INTO debugbar_annotations (id, annotation) VALUES (?1, ?2)",
                rusqlite::params![annotation.id as i64, serde_json::to_string(annotation)?],
            )
            .map_err(io::Error::other)?;
        Ok(())
    }

    async fn delete_annotation(&self, id: u64) -> io::Result<bool> {
        let deleted = self
            .connection()
            .execute("DELETE FROM debugbar_annotations WHERE id = ?1", [id as i64])
            .map_err(io::Error::other)?;
        Ok(deleted > 0)
    }
}

#[cfg(test)]
mod tests {
    use crate::storage::Storage;
    use crate::storage::contract::{
        deletes_an_annotation_once, directory, ids, keeps_annotations_through_pruning_and_clearing,
        keeps_records_and_lists_the_newest_first, saved_up_to,
    };

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_keeps_records_and_lists_the_newest_first() {
        let path = directory().with_extension("sqlite");
        let storage = super::SqliteStorage::open(&path).unwrap();

        keeps_records_and_lists_the_newest_first(&storage).await;

        let _ = std::fs::remove_file(path);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_prunes_by_count_and_by_cutoff() {
        let path = directory().with_extension("sqlite");
        let storage = super::SqliteStorage::open(&path).unwrap();
        saved_up_to(&storage, 12).await;

        storage.prune(5, 0).await.unwrap();
        storage.prune(5, 10).await.unwrap();

        assert_eq!(ids(&storage).await, [12, 11, 10]);
        let _ = std::fs::remove_file(path);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_clears_its_records() {
        let path = directory().with_extension("sqlite");
        let storage = super::SqliteStorage::open(&path).unwrap();
        saved_up_to(&storage, 3).await;

        storage.clear().await.unwrap();

        assert!(storage.summaries().await.unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_deletes_an_annotation_once() {
        let path = directory().with_extension("sqlite");

        deletes_an_annotation_once(&super::SqliteStorage::open(&path).unwrap()).await;

        let _ = std::fs::remove_file(path);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_keeps_annotations_through_pruning_and_clearing() {
        let path = directory().with_extension("sqlite");
        keeps_annotations_through_pruning_and_clearing(&super::SqliteStorage::open(&path).unwrap()).await;
        let _ = std::fs::remove_file(path);
    }
}
