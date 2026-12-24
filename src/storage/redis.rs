use std::io;
use std::sync::{Mutex, PoisonError};

use super::Storage;
use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

pub struct RedisStorage {
    client: redis::Client,
    database: Option<u32>,
    prefix: String,
    connection: Mutex<Option<redis::Connection>>,
}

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
    use crate::storage::Storage;
    use crate::storage::contract::{directory, ids, keeps_records_and_lists_the_newest_first, saved_up_to};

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
}
