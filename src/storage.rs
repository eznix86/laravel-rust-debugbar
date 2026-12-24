use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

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

impl MemoryStorage {
    fn records(&self) -> std::sync::MutexGuard<'_, VecDeque<RequestRecord>> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct FileStorage {
    directory: PathBuf,
    writing: Mutex<()>,
}

impl FileStorage {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            writing: Mutex::default(),
        }
    }

    fn index(&self) -> PathBuf {
        self.directory.join("index.jsonl")
    }

    fn record(&self, id: u64) -> PathBuf {
        self.directory.join(format!("{id}.json"))
    }

    fn annotations_file(&self) -> PathBuf {
        self.directory.join(ANNOTATIONS_FILE)
    }

    fn read_annotations(&self) -> io::Result<Vec<Annotation>> {
        match fs::read(self.annotations_file()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} is not valid JSON: {error}", self.annotations_file().display()),
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn change_annotations<T>(&self, change: impl FnOnce(&mut Vec<Annotation>) -> T) -> io::Result<T> {
        let _writing = lock(&self.writing);
        fs::create_dir_all(&self.directory)?;
        let other_processes = fs::File::create(self.directory.join("annotations.lock"))?;
        other_processes.lock()?;
        let mut annotations = self.read_annotations()?;
        let changed = change(&mut annotations);
        let temporary = self
            .directory
            .join(format!("{ANNOTATIONS_FILE}.{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec(&annotations)?)?;
        fs::rename(&temporary, self.annotations_file()).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })?;
        Ok(changed)
    }

    fn lock_index(&self) -> io::Result<fs::File> {
        fs::create_dir_all(&self.directory)?;
        let other_processes = fs::File::create(self.directory.join(INDEX_LOCK_FILE))?;
        other_processes.lock()?;
        Ok(other_processes)
    }

    fn oldest_first(&self) -> io::Result<Vec<RequestSummary>> {
        let file = match fs::File::open(self.index()) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };

        Ok(BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str(&line).ok())
            .collect())
    }
}

#[async_trait::async_trait]
impl Storage for FileStorage {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let _other_processes = self.lock_index()?;
        fs::write(self.record(record.id), serde_json::to_vec(record)?)?;

        let mut line = serde_json::to_vec(&record.summary())?;
        line.push(b'\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.index())?
            .write_all(&line)
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        match fs::read(self.record(id)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        let mut summaries = self.oldest_first()?;
        summaries.reverse();
        Ok(summaries)
    }

    async fn clear(&self) -> io::Result<()> {
        let _writing = lock(&self.writing);
        let _other_processes = self.lock_index()?;
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("annotations.") || entry.file_name() == INDEX_LOCK_FILE {
                continue;
            }
            match entry.file_type()?.is_dir() {
                true => fs::remove_dir_all(entry.path())?,
                false => fs::remove_file(entry.path())?,
            }
        }
        Ok(())
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let _other_processes = self.lock_index()?;
        let summaries = self.oldest_first()?;
        let expired = summaries.iter().take_while(|summary| summary.id < oldest).count();
        if expired == 0 && summaries.len() <= keep + keep / 5 {
            return Ok(());
        }

        let (removed, kept) = summaries.split_at(expired.max(summaries.len().saturating_sub(keep)));
        for summary in removed {
            let _ = fs::remove_file(self.record(summary.id));
        }

        let mut index = Vec::new();
        for summary in kept {
            index.extend(serde_json::to_vec(summary)?);
            index.push(b'\n');
        }
        let temporary = self.directory.join("index.jsonl.tmp");
        fs::write(&temporary, index)?;
        fs::rename(temporary, self.index())
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        Some(self)
    }
}

const ANNOTATIONS_FILE: &str = "annotations.json";
const INDEX_LOCK_FILE: &str = "index.lock";

#[async_trait::async_trait]
impl AnnotationStore for FileStorage {
    async fn annotations(&self) -> io::Result<Vec<Annotation>> {
        let mut annotations = self.read_annotations()?;
        annotations.sort_by_key(|annotation| annotation.id);
        Ok(annotations)
    }

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()> {
        self.change_annotations(|annotations| upsert(annotations, annotation))
    }

    async fn delete_annotation(&self, id: u64) -> io::Result<bool> {
        self.change_annotations(|annotations| remove(annotations, id))
    }
}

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

#[cfg(feature = "sqlite-storage")]
pub struct SqliteStorage {
    connection: Mutex<rusqlite::Connection>,
}

#[cfg(feature = "sqlite-storage")]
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

#[cfg(feature = "sqlite-storage")]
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

#[cfg(feature = "sqlite-storage")]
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

#[cfg(feature = "redis-storage")]
pub struct RedisStorage {
    client: redis::Client,
    database: Option<u32>,
    prefix: String,
    connection: Mutex<Option<redis::Connection>>,
}

#[cfg(feature = "redis-storage")]
impl RedisStorage {
    pub fn open(url: &str, database: Option<u32>, prefix: impl Into<String>) -> io::Result<Self> {
        Ok(Self {
            client: redis::Client::open(url).map_err(io::Error::other)?,
            database,
            prefix: prefix.into(),
            connection: Mutex::default(),
        })
    }

    fn key(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    fn record_key(&self, id: u64) -> String {
        self.key(&format!("record:{id}"))
    }

    fn run<T>(&self, command: impl FnOnce(&mut redis::Connection) -> redis::RedisResult<T>) -> io::Result<T> {
        let mut slot = self.connection.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            let mut connection = self
                .client
                .get_connection_with_timeout(std::time::Duration::from_secs(1))
                .map_err(io::Error::other)?;
            connection
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .map_err(io::Error::other)?;
            if let Some(database) = self.database {
                redis::cmd("SELECT")
                    .arg(database)
                    .exec(&mut connection)
                    .map_err(io::Error::other)?;
            }
            *slot = Some(connection);
        }

        let result = command(slot.as_mut().expect("connected above"));
        if result.as_ref().is_err_and(|error| error.is_unrecoverable_error()) {
            *slot = None;
        }
        result.map_err(io::Error::other)
    }

    fn forget(&self, connection: &mut redis::Connection, ids: &[u64]) -> redis::RedisResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let records: Vec<String> = ids.iter().map(|id| self.record_key(*id)).collect();
        redis::pipe()
            .atomic()
            .del(records)
            .hdel(self.key("summaries"), ids)
            .zrem(self.key("index"), ids)
            .exec(connection)
    }
}

#[cfg(feature = "redis-storage")]
#[async_trait::async_trait]
impl Storage for RedisStorage {
    async fn save(&self, record: &RequestRecord) -> io::Result<()> {
        let data = serde_json::to_string(record)?;
        let summary = serde_json::to_string(&record.summary())?;

        self.run(|connection| {
            redis::pipe()
                .atomic()
                .set(self.record_key(record.id), data)
                .hset(self.key("summaries"), record.id, summary)
                .zadd(self.key("index"), record.id, record.id as f64)
                .exec(connection)
        })
    }

    async fn find(&self, id: u64) -> io::Result<Option<RequestRecord>> {
        let data: Option<String> =
            self.run(|connection| redis::cmd("GET").arg(self.record_key(id)).query(connection))?;

        Ok(data.and_then(|data| serde_json::from_str(&data).ok()))
    }

    async fn summaries(&self) -> io::Result<Vec<RequestSummary>> {
        let summaries: Vec<Option<String>> = self.run(|connection| {
            let ids: Vec<u64> = redis::cmd("ZREVRANGE")
                .arg(self.key("index"))
                .arg(0)
                .arg(-1)
                .query(connection)?;
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            redis::cmd("HMGET")
                .arg(self.key("summaries"))
                .arg(ids)
                .query(connection)
        })?;

        Ok(summaries
            .into_iter()
            .flatten()
            .filter_map(|summary| serde_json::from_str(&summary).ok())
            .collect())
    }

    async fn clear(&self) -> io::Result<()> {
        self.run(|connection| {
            let ids: Vec<u64> = redis::cmd("ZRANGE")
                .arg(self.key("index"))
                .arg(0)
                .arg(-1)
                .query(connection)?;
            self.forget(connection, &ids)
        })
    }

    async fn prune(&self, keep: usize, oldest: u64) -> io::Result<()> {
        self.run(|connection| {
            let mut ids: Vec<u64> = redis::cmd("ZRANGEBYSCORE")
                .arg(self.key("index"))
                .arg("-inf")
                .arg(format!("({oldest}"))
                .query(connection)?;
            let overflow: Vec<u64> = redis::cmd("ZRANGE")
                .arg(self.key("index"))
                .arg(0)
                .arg(-(keep as i64) - 1)
                .query(connection)?;
            ids.extend(overflow);
            ids.sort_unstable();
            ids.dedup();
            self.forget(connection, &ids)
        })
    }

    fn annotation_store(&self) -> Option<&dyn AnnotationStore> {
        Some(self)
    }
}

#[cfg(feature = "redis-storage")]
#[async_trait::async_trait]
impl AnnotationStore for RedisStorage {
    async fn annotations(&self) -> io::Result<Vec<Annotation>> {
        let stored: Vec<String> =
            self.run(|connection| redis::cmd("HVALS").arg(self.key("annotations")).query(connection))?;
        let mut annotations = stored
            .iter()
            .map(|annotation| serde_json::from_str(annotation).map_err(io::Error::from))
            .collect::<io::Result<Vec<Annotation>>>()?;
        annotations.sort_by_key(|annotation| annotation.id);
        Ok(annotations)
    }

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()> {
        let data = serde_json::to_string(annotation)?;
        self.run(|connection| {
            redis::cmd("HSET")
                .arg(self.key("annotations"))
                .arg(annotation.id)
                .arg(data)
                .exec(connection)
        })
    }

    async fn delete_annotation(&self, id: u64) -> io::Result<bool> {
        let deleted: u64 = self.run(|connection| {
            redis::cmd("HDEL")
                .arg(self.key("annotations"))
                .arg(id)
                .query(connection)
        })?;
        Ok(deleted > 0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{FileStorage, MemoryStorage, Storage};
    use crate::history::{RecordKind, RequestRecord};

    fn directory() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "debugbar-storage-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn record(id: u64) -> RequestRecord {
        RequestRecord::new(id, RecordKind::Request, "GET", format!("/pages/{id}"))
    }

    async fn ids(storage: &dyn Storage) -> Vec<u64> {
        storage
            .summaries()
            .await
            .unwrap()
            .iter()
            .map(|summary| summary.id)
            .collect()
    }

    async fn keeps_records_and_lists_the_newest_first(storage: &dyn Storage) {
        storage.save(&record(1)).await.unwrap();
        storage.save(&record(2)).await.unwrap();

        assert_eq!(ids(storage).await, [2, 1]);
        assert_eq!(storage.find(1).await.unwrap().unwrap().uri, "/pages/1");
        assert!(storage.find(3).await.unwrap().is_none());
    }

    async fn saved_up_to(storage: &dyn Storage, last: u64) {
        for id in 1..=last {
            storage.save(&record(id)).await.unwrap();
        }
    }

    #[tokio::test]
    async fn memory_storage_keeps_records_and_lists_the_newest_first() {
        keeps_records_and_lists_the_newest_first(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn file_storage_keeps_records_and_lists_the_newest_first() {
        let directory = directory();
        keeps_records_and_lists_the_newest_first(&FileStorage::new(&directory)).await;
        assert!(FileStorage::new(&directory).find(2).await.unwrap().is_some());
        FileStorage::new(&directory).clear().await.unwrap();
    }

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

    #[tokio::test]
    async fn file_storage_prunes_the_oldest_records_and_their_files() {
        let storage = FileStorage::new(directory());
        for id in 1..=13 {
            storage.save(&record(id)).await.unwrap();
            storage.prune(10, 0).await.unwrap();
        }

        let ids = ids(&storage).await;
        assert!(ids.len() <= 12 && ids.len() >= 10);
        assert_eq!(ids[0], 13);
        assert!(storage.find(1).await.unwrap().is_none());
        storage.clear().await.unwrap();
        assert!(storage.summaries().await.unwrap().is_empty());
    }

    #[cfg(feature = "redis-storage")]
    fn redis_storage() -> super::RedisStorage {
        let url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
        let prefix = format!("debugbar-test-{}-{}:", std::process::id(), directory().display());

        super::RedisStorage::open(&url, Some(15), prefix).unwrap()
    }

    #[cfg(feature = "redis-storage")]
    #[tokio::test]
    #[ignore = "needs a Redis server at REDIS_URL"]
    async fn redis_storage_keeps_records_and_lists_the_newest_first() {
        let storage = redis_storage();

        keeps_records_and_lists_the_newest_first(&storage).await;

        storage.clear().await.unwrap();
    }

    #[cfg(feature = "redis-storage")]
    #[tokio::test]
    #[ignore = "needs a Redis server at REDIS_URL"]
    async fn redis_storage_prunes_by_count_and_by_cutoff() {
        let storage = redis_storage();
        saved_up_to(&storage, 12).await;

        storage.prune(5, 0).await.unwrap();
        storage.prune(5, 10).await.unwrap();

        assert_eq!(ids(&storage).await, [12, 11, 10]);
        assert!(storage.find(9).await.unwrap().is_none());
        storage.clear().await.unwrap();
    }

    #[cfg(feature = "redis-storage")]
    #[tokio::test]
    #[ignore = "needs a Redis server at REDIS_URL"]
    async fn redis_storage_clears_its_records() {
        let storage = redis_storage();
        saved_up_to(&storage, 3).await;

        storage.clear().await.unwrap();

        assert!(storage.summaries().await.unwrap().is_empty());
    }

    fn annotation(id: u64, note: &str) -> crate::annotations::Annotation {
        serde_json::from_value(serde_json::json!({
            "id": id, "status": "pending", "created_ms": 0, "resolved_ms": null, "note": note,
            "url": "", "path": "/", "selector": "main", "element": { "tag": "main", "text": "", "id": null, "classes": [] },
            "request_id": null, "request": null, "view_file": null, "page_file": null, "component": null,
        }))
        .unwrap()
    }

    async fn keeps_annotations_through_pruning_and_clearing(storage: &dyn Storage) {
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

    async fn deletes_an_annotation_once(storage: &dyn Storage) {
        let store = storage.annotation_store().unwrap();
        store.save_annotation(&annotation(1, "first")).await.unwrap();
        store.save_annotation(&annotation(2, "second")).await.unwrap();

        let first_time = store.delete_annotation(1).await.unwrap();
        let second_time = store.delete_annotation(1).await.unwrap();

        assert!(first_time);
        assert!(!second_time);
        assert_eq!(store.annotations().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn memory_storage_deletes_an_annotation_once() {
        deletes_an_annotation_once(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn file_storage_deletes_an_annotation_once() {
        let directory = directory();

        deletes_an_annotation_once(&FileStorage::new(&directory)).await;

        let _ = std::fs::remove_dir_all(directory);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_deletes_an_annotation_once() {
        let path = directory().with_extension("sqlite");

        deletes_an_annotation_once(&super::SqliteStorage::open(&path).unwrap()).await;

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn records_saved_while_another_storage_prunes_stay_in_the_list() {
        let directory = directory();
        let saving = FileStorage::new(&directory);
        let pruning = FileStorage::new(&directory);

        let saved = tokio::spawn(async move {
            for id in 1..=300 {
                saving.save(&record(id)).await.unwrap();
            }
            saving
        });
        let pruned = tokio::spawn(async move {
            for _ in 0..300 {
                pruning.prune(50, 0).await.unwrap();
            }
            pruning
        });
        let storage = saved.await.unwrap();
        pruned.await.unwrap();

        storage.prune(50, 0).await.unwrap();

        let ids = ids(&storage).await;
        let _ = std::fs::remove_dir_all(directory);
        let oldest = 300 - ids.len() as u64 + 1;
        assert_eq!(ids, (oldest..=300).rev().collect::<Vec<_>>());
        assert!((50..=60).contains(&ids.len()), "{}", ids.len());
    }

    #[tokio::test]
    async fn memory_storage_keeps_annotations_through_pruning_and_clearing() {
        keeps_annotations_through_pruning_and_clearing(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn file_storage_keeps_annotations_through_pruning_and_clearing() {
        let directory = directory();

        keeps_annotations_through_pruning_and_clearing(&FileStorage::new(&directory)).await;

        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn file_storage_leaves_only_its_annotation_and_lock_files_after_clearing() {
        let directory = directory();
        keeps_annotations_through_pruning_and_clearing(&FileStorage::new(&directory)).await;

        let mut leftovers: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        leftovers.sort();

        assert_eq!(leftovers, ["annotations.json", "annotations.lock", "index.lock"]);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[cfg(feature = "sqlite-storage")]
    #[tokio::test]
    async fn sqlite_storage_keeps_annotations_through_pruning_and_clearing() {
        let path = directory().with_extension("sqlite");
        keeps_annotations_through_pruning_and_clearing(&super::SqliteStorage::open(&path).unwrap()).await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn two_processes_saving_annotations_lose_none() {
        let directory = directory();
        let writers: Vec<_> = (1..=40)
            .map(|id| {
                let directory = directory.clone();
                std::thread::spawn(move || {
                    let storage = FileStorage::new(directory);
                    futures_util::FutureExt::now_or_never(
                        storage
                            .annotation_store()
                            .unwrap()
                            .save_annotation(&annotation(id, "note")),
                    )
                    .unwrap()
                    .unwrap();
                })
            })
            .collect();
        writers.into_iter().for_each(|writer| writer.join().unwrap());

        let storage = FileStorage::new(&directory);
        let saved = futures_util::FutureExt::now_or_never(storage.annotation_store().unwrap().annotations())
            .unwrap()
            .unwrap();
        assert_eq!(saved.len(), 40);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn a_damaged_annotations_file_is_never_overwritten() {
        let directory = directory();
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("annotations.json");
        let damaged = r#"[{"id": 1, "note": "half written"#;
        std::fs::write(&file, damaged).unwrap();
        let storage = FileStorage::new(&directory);
        let store = storage.annotation_store().unwrap();

        assert!(store.annotations().await.is_err());
        assert!(store.save_annotation(&annotation(2, "new")).await.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
        let _ = std::fs::remove_dir_all(directory);
    }

    async fn prunes_records_older_than_the_cutoff_whatever_the_count(storage: &dyn Storage) {
        saved_up_to(storage, 4).await;

        storage.prune(50, 3).await.unwrap();

        assert_eq!(ids(storage).await, [4, 3]);
        assert!(storage.find(1).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn memory_storage_prunes_records_older_than_the_cutoff_whatever_the_count() {
        prunes_records_older_than_the_cutoff_whatever_the_count(&MemoryStorage::default()).await;
    }

    #[tokio::test]
    async fn file_storage_prunes_records_older_than_the_cutoff_whatever_the_count() {
        let storage = FileStorage::new(directory());

        prunes_records_older_than_the_cutoff_whatever_the_count(&storage).await;

        storage.clear().await.unwrap();
    }
}
