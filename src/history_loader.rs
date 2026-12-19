//! History list I/O and thumbnail decoding. Only the UI owns the visible list.
use crate::{
    storage::{ClipKind, Storage, StorageStats},
    ui::history_view::{HistoryView, Thumbnail, decode_thumbnail},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

enum Work {
    Usage,
    Search {
        query: String,
        kind: Option<ClipKind>,
        source: Option<String>,
        selected: Option<i64>,
    },
    Thumbnail {
        index: usize,
        id: i64,
    },
}

pub enum Update {
    Usage(StorageStats),
    Rows(anyhow::Result<Vec<HistoryView>>, Option<i64>),
    Thumbnail {
        index: usize,
        id: i64,
        image: Option<Thumbnail>,
    },
}

pub struct HistoryLoader {
    generation: Arc<AtomicUsize>,
    jobs: Sender<(usize, Work)>,
    results: Receiver<(usize, Update)>,
}

impl HistoryLoader {
    pub fn start(storage: Storage, notify: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let generation = Arc::new(AtomicUsize::new(1));
        let latest = generation.clone();
        let (jobs, requests) = mpsc::channel();
        let (responses, results) = mpsc::channel();
        thread::Builder::new()
            .name("xmouse-history".into())
            .spawn(move || {
                for (ticket, work) in requests {
                    let stale = || ticket != 0 && latest.load(Ordering::Acquire) != ticket;
                    if stale() {
                        continue;
                    }
                    let update = match work {
                        Work::Usage => match storage.stats() {
                            Ok(stats) => Update::Usage(stats),
                            Err(_) => continue,
                        },
                        Work::Search {
                            query,
                            kind,
                            source,
                            selected,
                        } => {
                            let rows = storage
                                .query_history(&query, kind, source.as_deref(), stale)
                                .map(|items| {
                                    let query: Arc<str> = query.trim().into();
                                    items
                                        .into_iter()
                                        .map(|item| HistoryView::new(item, query.clone()))
                                        .collect()
                                });
                            Update::Rows(rows, selected)
                        }
                        Work::Thumbnail { index, id } => {
                            let image = storage
                                .thumbnail(id)
                                .ok()
                                .flatten()
                                .as_deref()
                                .and_then(decode_thumbnail);
                            Update::Thumbnail { index, id, image }
                        }
                    };
                    if stale() {
                        continue;
                    }
                    if responses.send((ticket, update)).is_err() {
                        break;
                    }
                    notify();
                }
            })?;
        Ok(Self {
            generation,
            jobs,
            results,
        })
    }

    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn usage(&self) {
        // Usage belongs to the entire database, never to one filtered search.
        let _ = self.jobs.send((0, Work::Usage));
    }

    pub fn search(
        &self,
        query: &str,
        kind: Option<ClipKind>,
        source: Option<String>,
        selected: Option<i64>,
    ) {
        self.invalidate();
        self.request(Work::Search {
            query: query.to_owned(),
            kind,
            source,
            selected,
        });
    }

    pub fn thumbnail(&self, index: usize, id: i64) {
        self.request(Work::Thumbnail { index, id });
    }

    fn request(&self, work: Work) {
        let _ = self
            .jobs
            .send((self.generation.load(Ordering::Acquire), work));
    }

    pub fn next(&self) -> Option<Update> {
        let current = self.generation.load(Ordering::Acquire);
        self.results
            .try_iter()
            .find_map(|(ticket, result)| (ticket == 0 || ticket == current).then_some(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::AppConfig, storage::ClipPayload};
    use std::{
        sync::RwLock,
        time::{Duration, SystemTime},
    };

    #[test]
    fn pending_results_cannot_replace_a_new_search_or_reopen_closed_history() {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("xmouse-loader-{}-{stamp}", std::process::id()));
        let store =
            Storage::open(root.clone(), Arc::new(RwLock::new(AppConfig::default()))).unwrap();
        for text in ["hello", "中文", "新查询"] {
            store
                .store(ClipPayload::Text(text.into()), "notes.exe")
                .unwrap();
        }
        let (send, ready) = mpsc::channel();
        let loader = HistoryLoader::start(store, move || {
            let _ = send.send(());
        })
        .unwrap();
        let wait = || ready.recv_timeout(Duration::from_secs(5)).unwrap();
        loader.search("hello", None, None, None);
        wait();
        loader.search(
            "中",
            Some(ClipKind::Text),
            Some("NOTES.EXE".into()),
            Some(2),
        );
        wait();
        let Some(Update::Rows(Ok(rows), Some(2))) = loader.next() else {
            panic!("unexpected search result")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item.id, 2);
        loader.thumbnail(0, 2);
        loader.search("新", None, None, None);
        loader.invalidate();
        loader.usage();
        loop {
            wait();
            if let Some(update) = loader.next() {
                assert!(matches!(update,Update::Usage(stats) if stats.item_count==3));
                break;
            }
        }
        assert!(loader.next().is_none());
        drop(loader);
        std::fs::remove_dir_all(root).unwrap();
    }
}
