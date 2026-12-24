use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::{Storage, lock, remove, upsert};
use crate::annotations::{Annotation, AnnotationStore};
use crate::history::{RequestRecord, RequestSummary};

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

#[cfg(test)]
mod tests {
    use super::FileStorage;
    use crate::storage::Storage;
    use crate::storage::contract::{
        annotation, deletes_an_annotation_once, directory, ids, keeps_annotations_through_pruning_and_clearing,
        keeps_records_and_lists_the_newest_first, prunes_records_older_than_the_cutoff_whatever_the_count, record,
    };

    #[tokio::test]
    async fn file_storage_keeps_records_and_lists_the_newest_first() {
        let directory = directory();
        keeps_records_and_lists_the_newest_first(&FileStorage::new(&directory)).await;
        assert!(FileStorage::new(&directory).find(2).await.unwrap().is_some());
        FileStorage::new(&directory).clear().await.unwrap();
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

    #[tokio::test]
    async fn file_storage_deletes_an_annotation_once() {
        let directory = directory();

        deletes_an_annotation_once(&FileStorage::new(&directory)).await;

        let _ = std::fs::remove_dir_all(directory);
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

    #[tokio::test]
    async fn file_storage_prunes_records_older_than_the_cutoff_whatever_the_count() {
        let storage = FileStorage::new(directory());

        prunes_records_older_than_the_cutoff_whatever_the_count(&storage).await;

        storage.clear().await.unwrap();
    }
}
