use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use compresstimator::Compresstimator;
use crossbeam_channel::{Receiver, Sender};
use filetime::FileTime;
use fs2::FileExt;
use winapi::um::winnt::{FILE_READ_DATA, FILE_WRITE_ATTRIBUTES};

use crate::compact::{self, Compression};
use crate::folder::FileInfo;

/// What a worker should do with each file.
#[derive(Debug, Clone, Copy)]
pub enum Operation {
    /// Compress files whose estimated ratio is below `ratio_threshold`.
    /// A threshold of 1.0 or more skips the estimate entirely.
    Compress {
        compression: Compression,
        ratio_threshold: f32,
    },
    Decompress,
}

#[derive(Debug)]
pub struct Job {
    pub path: PathBuf,
    pub info: FileInfo,
}

#[derive(Debug)]
pub struct JobResult {
    pub path: PathBuf,
    pub info: FileInfo,
    pub result: io::Result<bool>,
}

fn handle_file(file: &Path, op: Operation) -> io::Result<bool> {
    let meta = std::fs::metadata(&file)?;
    let handle = std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES | FILE_READ_DATA)
        .open(&file)?;

    handle.try_lock_exclusive()?;

    let ret = match op {
        Operation::Compress {
            compression,
            ratio_threshold,
        } => {
            if ratio_threshold >= 1.0 {
                compact::compress_file_handle(&handle, compression)
            } else {
                let est = Compresstimator::with_block_size(8192);
                match est.compresstimate(&handle, meta.len()) {
                    Ok(ratio) if ratio < ratio_threshold => {
                        compact::compress_file_handle(&handle, compression)
                    }
                    Ok(_) => Ok(false),
                    Err(e) => Err(e),
                }
            }
        }
        Operation::Decompress => compact::uncompress_file_handle(&handle).map(|_| true),
    };

    let _ = filetime::set_file_handle_times(
        &handle,
        Some(FileTime::from_last_access_time(&meta)),
        Some(FileTime::from_last_modification_time(&meta)),
    );

    handle.unlock()?;

    ret
}

/// A fixed pool of threads pulling jobs from a shared queue. Dropping the job
/// sender makes the workers exit once the queue is drained.
pub struct WorkerPool {
    workers: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    pub fn spawn(
        threads: usize,
        op: Operation,
        jobs: Receiver<Job>,
        results: Sender<JobResult>,
    ) -> Self {
        let workers = (0..threads.max(1))
            .map(|n| {
                let jobs = jobs.clone();
                let results = results.clone();
                thread::Builder::new()
                    .name(format!("compactor-worker-{}", n))
                    .spawn(move || {
                        for Job { path, info } in jobs.iter() {
                            let result = std::panic::catch_unwind(|| handle_file(&path, op))
                                .unwrap_or_else(|_| {
                                    Err(io::Error::new(io::ErrorKind::Other, "worker panicked"))
                                });
                            if results.send(JobResult { path, info, result }).is_err() {
                                break;
                            }
                        }
                    })
                    .expect("spawn worker thread")
            })
            .collect();

        Self { workers }
    }

    pub fn join(self) {
        for w in self.workers {
            let _ = w.join();
        }
    }
}
