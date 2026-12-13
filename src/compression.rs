use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use compresstimator::Compresstimator;
use crossbeam_channel::{Receiver, Sender};
use filetime::FileTime;
use fs2::FileExt;
use winapi::um::winnt::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_READ_DATA, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA,
};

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
    pub result: io::Result<Outcome>,
}

#[derive(Debug, Clone, Copy)]
pub enum Outcome {
    /// Windows accepted the compression request.
    Compressed,
    /// Skipped: the estimated ratio was at or above the threshold.
    Estimate(f32),
    /// Windows refused with ERROR_COMPRESSION_NOT_BENEFICIAL.
    NotBeneficial,
    Decompressed,
}

/// Attributes of cloud placeholders (OneDrive etc.) whose data is not on the
/// local disk. Opening or reading such a file would download it.
pub const CLOUD_ONLY_ATTRIBUTES: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

/// Error payload for files skipped because they are online-only.
#[derive(Debug)]
pub struct CloudOnly;

impl std::fmt::Display for CloudOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "file is online-only, not downloading it")
    }
}

impl std::error::Error for CloudOnly {}

pub fn is_cloud_only(err: &io::Error) -> bool {
    err.get_ref().map_or(false, |e| e.is::<CloudOnly>())
}

fn handle_file(file: &Path, op: Operation) -> io::Result<Outcome> {
    let meta = std::fs::metadata(&file)?;
    let attrs = meta.file_attributes();

    // Never touch the data of online-only files: that would download them.
    if attrs & CLOUD_ONLY_ATTRIBUTES != 0 {
        return Err(io::Error::new(io::ErrorKind::Other, CloudOnly));
    }
    let readonly = attrs & FILE_ATTRIBUTE_READONLY != 0;
    let lznt1 = attrs & FILE_ATTRIBUTE_COMPRESSED != 0;

    // Read-only files: drop the attribute for the duration, then restore it.
    if readonly {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms)?;
    }

    let ret = handle_open_file(file, &meta, lznt1, op);

    if readonly {
        let mut perms = std::fs::metadata(&file)
            .map(|m| m.permissions())
            .unwrap_or_else(|_| meta.permissions());
        perms.set_readonly(true);
        let restored = std::fs::set_permissions(&file, perms);
        if ret.is_ok() {
            restored?;
        }
    }

    ret
}

fn handle_open_file(
    file: &Path,
    meta: &std::fs::Metadata,
    lznt1: bool,
    op: Operation,
) -> io::Result<Outcome> {
    let mut access = FILE_WRITE_ATTRIBUTES | FILE_READ_DATA;
    if lznt1 {
        access |= FILE_WRITE_DATA;
    }
    let handle = std::fs::OpenOptions::new()
        .access_mode(access)
        .open(&file)?;

    handle.try_lock_exclusive()?;

    let ret = (|| match op {
        Operation::Compress {
            compression,
            ratio_threshold,
        } => {
            if lznt1 {
                // WOF compression can't be applied on top of NTFS compression.
                compact::ntfs_uncompress_file_handle(&handle)?;
            }
            let wof = |handle: &std::fs::File| {
                compact::compress_file_handle(handle, compression).map(|ok| {
                    if ok {
                        Outcome::Compressed
                    } else {
                        Outcome::NotBeneficial
                    }
                })
            };
            if ratio_threshold >= 1.0 {
                wof(&handle)
            } else {
                let est = Compresstimator::with_block_size(8192);
                match est.compresstimate(&handle, meta.len()) {
                    Ok(ratio) if ratio < ratio_threshold => wof(&handle),
                    Ok(ratio) => Ok(Outcome::Estimate(ratio)),
                    Err(e) => Err(e),
                }
            }
        }
        Operation::Decompress => {
            if lznt1 {
                compact::ntfs_uncompress_file_handle(&handle).map(|_| Outcome::Decompressed)
            } else {
                compact::uncompress_file_handle(&handle).map(|_| Outcome::Decompressed)
            }
        }
    })();

    let _ = filetime::set_file_handle_times(
        &handle,
        Some(FileTime::from_last_access_time(meta)),
        Some(FileTime::from_last_modification_time(meta)),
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
