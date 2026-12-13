//! Parallel directory walker: several threads read directories at once and
//! stream the files they find, with their metadata and size on disk.

use std::fs::Metadata;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use filesize::PathExt;
use globset::GlobSet;

use crate::log;

pub enum WalkItem {
    File {
        path: PathBuf,
        metadata: Metadata,
        physical: u64,
    },
    /// Every directory has been read.
    Done,
}

pub struct ParallelWalk {
    rx: Receiver<WalkItem>,
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    dirs_tx: Sender<PathBuf>,
    dirs_rx: Receiver<PathBuf>,
    out: Sender<WalkItem>,
    pending: AtomicUsize,
    stop: Arc<AtomicBool>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
    excludes: GlobSet,
}

impl ParallelWalk {
    /// `paused` is polled by the workers; while it returns true they wait.
    pub fn new(
        root: PathBuf,
        threads: usize,
        excludes: GlobSet,
        paused: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        let (dirs_tx, dirs_rx) = unbounded::<PathBuf>();
        let (out, rx) = unbounded::<WalkItem>();
        let stop = Arc::new(AtomicBool::new(false));

        if excludes.is_match(&root) {
            let _ = out.send(WalkItem::Done);
            return Self {
                rx,
                stop,
                workers: vec![],
            };
        }

        let shared = Arc::new(Shared {
            dirs_tx,
            dirs_rx,
            out,
            pending: AtomicUsize::new(1),
            stop: stop.clone(),
            paused,
            excludes,
        });
        let _ = shared.dirs_tx.send(root);

        let workers = (0..threads.max(1))
            .map(|n| {
                let shared = shared.clone();
                thread::Builder::new()
                    .name(format!("compactor-scan-{}", n))
                    .spawn(move || worker(&shared))
                    .expect("spawn scan thread")
            })
            .collect();

        Self { rx, stop, workers }
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<WalkItem, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }
}

impl Drop for ParallelWalk {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

fn worker(sh: &Shared) {
    loop {
        if sh.stop.load(Ordering::SeqCst) {
            return;
        }
        if (sh.paused)() {
            thread::sleep(Duration::from_millis(50));
            continue;
        }

        match sh.dirs_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(dir) => {
                read_dir(sh, dir);
                if sh.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
                    let _ = sh.out.send(WalkItem::Done);
                }
            }
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn read_dir(sh: &Shared, dir: PathBuf) {
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => {
            log::warning("scan", &dir, format!("Cannot read folder: {}", e));
            return;
        }
    };

    for entry in entries {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }

        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                log::warning("scan", &dir, format!("Cannot read folder entry: {}", e));
                continue;
            }
        };

        let path = entry.path();
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(e) => {
                log::warning("scan", &path, format!("Cannot read file type: {}", e));
                continue;
            }
        };

        // Symlinks and junctions are not followed, as before.
        if ft.is_dir() {
            if !sh.excludes.is_match(&path) {
                sh.pending.fetch_add(1, Ordering::SeqCst);
                let _ = sh.dirs_tx.send(path);
            }
        } else if ft.is_file() {
            let metadata = match entry.metadata() {
                Ok(md) => md,
                Err(e) => {
                    log::warning("scan", &path, format!("Cannot read file information: {}", e));
                    continue;
                }
            };
            let physical = match path.size_on_disk() {
                Ok(s) => s,
                Err(e) => {
                    log::warning("scan", &path, format!("Cannot get size on disk: {}", e));
                    continue;
                }
            };
            if sh
                .out
                .send(WalkItem::File {
                    path,
                    metadata,
                    physical,
                })
                .is_err()
            {
                return;
            }
        }
    }
}
