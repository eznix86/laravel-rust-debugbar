use std::io;

use super::Storage;
use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

#[derive(Default)]
pub struct DatabaseStorage;

#[async_trait::async_trait]
impl Storage for DatabaseStorage {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        in_application()?;
        let id = record.id as i64;
        let summary = serde_json::to_string(&record.summary())?;
        let data = serde_json::to_string(record)?;
        laravel::db::query!("INSERT INTO debugbar_records (id, summary, record) VALUES ({id}, {summary}, {data})")
            .insert()
            .await
            .map_err(database_error)?;
        Ok(())
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        in_application()?;
        let id = id as i64;
        let data = laravel::db::query!("SELECT record FROM debugbar_records WHERE id = {id}")
            .select_one_as::<String>()
            .await
            .map_err(database_error)?;
        data.map(|data| serde_json::from_str(&data).map_err(io::Error::from))
            .transpose()
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        in_application()?;
        laravel::db::query!("SELECT summary FROM debugbar_records ORDER BY id DESC")
            .select_as::<String>()
            .await
            .map_err(database_error)?
            .iter()
            .map(|summary| serde_json::from_str(summary).map_err(io::Error::from))
            .collect()
    }

    async fn clear(&self) -> io::Result<()> {
        in_application()?;
        laravel::db::query!("DELETE FROM debugbar_records")
            .delete()
            .await
            .map_err(database_error)?;
        Ok(())
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        in_application()?;
        let skipped = keep.saturating_sub(1) as i64;
        let newest_kept =
            laravel::db::query!("SELECT id FROM debugbar_records ORDER BY id DESC LIMIT 1 OFFSET {skipped}")
                .scalar::<i64>()
                .await
                .map_err(database_error)?;
        let oldest = (oldest as i64).max(if keep == 0 { i64::MAX } else { newest_kept.unwrap_or(0) });
        laravel::db::query!("DELETE FROM debugbar_records WHERE id < {oldest}")
            .delete()
            .await
            .map_err(database_error)?;
        Ok(())
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl AnnotationStore for DatabaseStorage {
    async fn annotations(&self) -> io::Result<Vec<Annotation>> {
        in_application()?;
        laravel::db::query!("SELECT annotation FROM debugbar_annotations ORDER BY id")
            .select_as::<String>()
            .await
            .map_err(database_error)?
            .iter()
            .map(|annotation| serde_json::from_str(annotation).map_err(io::Error::from))
            .collect()
    }

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()> {
        in_application()?;
        let id = annotation.id as i64;
        let data = serde_json::to_string(annotation)?;
        let updated = laravel::db::query!("UPDATE debugbar_annotations SET annotation = {data} WHERE id = {id}")
            .update()
            .await
            .map_err(database_error)?;
        if updated == 0 {
            laravel::db::query!("INSERT INTO debugbar_annotations (id, annotation) VALUES ({id}, {data})")
                .insert()
                .await
                .map_err(database_error)?;
        }
        Ok(())
    }

    async fn delete_annotation(&self, id: u64) -> io::Result<bool> {
        in_application()?;
        let id = id as i64;
        let deleted = laravel::db::query!("DELETE FROM debugbar_annotations WHERE id = {id}")
            .delete()
            .await
            .map_err(database_error)?;
        Ok(deleted > 0)
    }
}

fn in_application() -> io::Result<()> {
    laravel::context::Context::current()
        .map(drop)
        .ok_or_else(|| io::Error::other("the database storage only works inside the application"))
}

fn database_error(error: laravel::Error) -> io::Error {
    io::Error::other(error.to_string())
}
