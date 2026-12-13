use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use std::sync::Arc;

use globset::GlobSet;
use serde_derive::Serialize;
use winapi::um::winnt::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
    FILE_ATTRIBUTE_TEMPORARY,
};

use crate::background::{Background, ControlToken};
use crate::compression::CLOUD_ONLY_ATTRIBUTES;
use crate::pathdb::Reason as IncompressibleReason;
use crate::persistence::pathdb;
use crate::walk::{ParallelWalk, WalkItem};

#[derive(Debug, Clone, Serialize)]
pub struct FileInfo {
    pub path: PathBuf,
    pub logical_size: u64,
    pub physical_size: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GroupInfo {
    pub files: VecDeque<FileInfo>,
    pub logical_size: u64,
    pub physical_size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderInfo {
    pub path: PathBuf,
    pub logical_size: u64,
    pub physical_size: u64,
    pub compressible: GroupInfo,
    pub compressed: GroupInfo,
    pub skipped: GroupInfo,
    pub skip_reasons: SkipReasons,
}

/// Why files ended up in the "excluded" group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Pattern,
    Empty,
    Size,
    ReadOnly,
    System,
    Temporary,
    Lznt1,
    Incompressible(IncompressibleReason),
    Cloud,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct Tally {
    pub count: usize,
    pub physical_size: u64,
}

impl Tally {
    fn add(&mut self, fi: &FileInfo) {
        self.count += 1;
        self.physical_size += fi.physical_size;
    }
}

/// Per-reason breakdown of the "excluded" group, one main-window row each.
#[derive(Debug, Clone, Serialize, Default)]
pub struct SkipReasons {
    pub pattern: Tally,
    /// Empty files and files outside the configured size limits.
    pub size: Tally,
    pub cloud: Tally,
    /// System, read-only, temporary and LZNT1-compressed files.
    pub attributes: Tally,
    pub estimate: Tally,
    pub not_beneficial: Tally,
    pub no_gain: Tally,
    pub unknown: Tally,
    pub error: Tally,
    // Details for the combined rows (counts only).
    pub empty: usize,
    pub readonly: usize,
    pub system: usize,
    pub temporary: usize,
    pub lznt1: usize,
}

impl SkipReasons {
    fn add(&mut self, reason: SkipReason, fi: &FileInfo) {
        match reason {
            SkipReason::Pattern => self.pattern.add(fi),
            SkipReason::Empty => {
                self.empty += 1;
                self.size.add(fi)
            }
            SkipReason::Size => self.size.add(fi),
            SkipReason::ReadOnly => {
                self.readonly += 1;
                self.attributes.add(fi)
            }
            SkipReason::System => {
                self.system += 1;
                self.attributes.add(fi)
            }
            SkipReason::Temporary => {
                self.temporary += 1;
                self.attributes.add(fi)
            }
            SkipReason::Lznt1 => {
                self.lznt1 += 1;
                self.attributes.add(fi)
            }
            SkipReason::Incompressible(r) => match r {
                IncompressibleReason::Estimate => self.estimate.add(fi),
                IncompressibleReason::NotBeneficial => self.not_beneficial.add(fi),
                IncompressibleReason::NoGain => self.no_gain.add(fi),
                IncompressibleReason::Unknown => self.unknown.add(fi),
            },
            SkipReason::Cloud => self.cloud.add(fi),
            SkipReason::Error => self.error.add(fi),
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct FolderSummary {
    pub logical_size: u64,
    pub physical_size: u64,
    pub compressible: GroupSummary,
    pub compressed: GroupSummary,
    pub skipped: GroupSummary,
    pub skip_reasons: SkipReasons,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GroupSummary {
    pub count: usize,
    pub logical_size: u64,
    pub physical_size: u64,
}

#[derive(Debug, Clone, Copy)]
pub enum FileKind {
    Compressed,
    Compressible,
    Skipped,
}

impl FolderInfo {
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self {
            path: path.as_ref().to_owned(),
            logical_size: 0,
            physical_size: 0,
            compressible: GroupInfo::default(),
            compressed: GroupInfo::default(),
            skipped: GroupInfo::default(),
            skip_reasons: SkipReasons::default(),
        }
    }

    pub fn summary(&self) -> FolderSummary {
        FolderSummary {
            logical_size: self.logical_size,
            physical_size: self.physical_size,
            compressible: self.compressible.summary(),
            compressed: self.compressed.summary(),
            skipped: self.skipped.summary(),
            skip_reasons: self.skip_reasons.clone(),
        }
    }

    pub fn len(&mut self, kind: FileKind) -> usize {
        match kind {
            FileKind::Compressible => self.compressible.files.len(),
            FileKind::Compressed => self.compressed.files.len(),
            FileKind::Skipped => self.skipped.files.len(),
        }
    }

    pub fn pop(&mut self, kind: FileKind) -> Option<FileInfo> {
        let ret = match kind {
            FileKind::Compressible => self.compressible.pop(),
            FileKind::Compressed => self.compressed.pop(),
            FileKind::Skipped => self.skipped.pop(),
        };

        if let Some(fi) = ret {
            self.logical_size -= fi.logical_size;
            self.physical_size -= fi.physical_size;

            Some(fi)
        } else {
            None
        }
    }

    /// Add a file to the skipped group, recording why.
    pub fn skip(&mut self, reason: SkipReason, fi: FileInfo) {
        self.skip_reasons.add(reason, &fi);
        self.push(FileKind::Skipped, fi);
    }

    pub fn push(&mut self, kind: FileKind, fi: FileInfo) {
        self.logical_size += fi.logical_size;
        self.physical_size += fi.physical_size;

        match kind {
            FileKind::Compressible => self.compressible.push(fi),
            FileKind::Compressed => self.compressed.push(fi),
            FileKind::Skipped => self.skipped.push(fi),
        };
    }
}

impl GroupInfo {
    pub fn summary(&self) -> GroupSummary {
        GroupSummary {
            count: self.files.len(),
            logical_size: self.logical_size,
            physical_size: self.physical_size,
        }
    }

    fn pop(&mut self) -> Option<FileInfo> {
        let ret = self.files.pop_front();

        if let Some(fi) = ret {
            self.logical_size -= fi.logical_size;
            self.physical_size -= fi.physical_size;

            Some(fi)
        } else {
            None
        }
    }

    fn push(&mut self, fi: FileInfo) {
        self.logical_size += fi.logical_size;
        self.physical_size += fi.physical_size;
        self.files.push_back(fi);
    }
}

/// Rules deciding which files are candidates for compression.
#[derive(Debug, Clone)]
pub struct ScanRules {
    pub excludes: GlobSet,
    pub includes: Option<GlobSet>,
    pub min_size: u64,
    pub max_size: u64,
    pub compress_readonly: bool,
    pub compress_system: bool,
    pub compress_temporary: bool,
    pub recompress_lznt1: bool,
    pub threads: usize,
}

impl ScanRules {
    pub fn from_config(c: &crate::config::Config) -> Result<Self, String> {
        Ok(Self {
            excludes: c.globset()?,
            includes: c.include_globset()?,
            min_size: c.min_size,
            max_size: c.max_size,
            compress_readonly: c.compress_readonly,
            compress_system: c.compress_system,
            compress_temporary: c.compress_temporary,
            recompress_lznt1: c.recompress_lznt1,
            threads: c.worker_threads(),
        })
    }

    fn size_ok(&self, size: u64) -> bool {
        size > self.min_size && (self.max_size == 0 || size <= self.max_size)
    }

    fn included(&self, path: &Path) -> bool {
        self.includes.as_ref().map_or(true, |inc| inc.is_match(path))
    }
}

#[derive(Debug)]
pub struct FolderScan {
    path: PathBuf,
    rules: ScanRules,
}

impl FolderScan {
    pub fn new<P: AsRef<Path>>(path: P, rules: ScanRules) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            rules,
        }
    }
}

impl Background for FolderScan {
    type Output = Result<FolderInfo, FolderInfo>;
    type Status = (PathBuf, FolderSummary);

    fn run(self, control: &ControlToken<Self::Status>) -> Self::Output {
        let FolderScan { path, rules } = self;
        let excludes = &rules.excludes;
        let mut ds = FolderInfo::new(&path);
        let _ = pathdb().write().unwrap().load();
        let incompressible = pathdb().read().unwrap();

        let mut last_status = Instant::now();

        // Directories matching the excludes are pruned; files are read by
        // several threads at once and classified here.
        let paused_token = control.clone();
        let walker = ParallelWalk::new(
            path.clone(),
            rules.threads,
            excludes.clone(),
            Arc::new(move || paused_token.is_paused() && !paused_token.is_cancelled()),
        );

        let mut legacy_hits: Vec<PathBuf> = Vec::new();
        let mut cancelled = false;
        let mut count = 0usize;

        loop {
            if control.is_cancelled() {
                cancelled = true;
                break;
            }

            let (entry_path, metadata, physical) = match walker.recv_timeout(Duration::from_millis(50)) {
                Ok(WalkItem::File {
                    path,
                    metadata,
                    physical,
                }) => (path, metadata, physical),
                Ok(WalkItem::Done) => break,
                Err(_) => continue,
            };
            count += 1;

            let shortname = entry_path
                .strip_prefix(&path)
                .unwrap_or(&entry_path)
                .to_path_buf();

            let fi = FileInfo {
                path: shortname,
                logical_size: metadata.len().max(physical),
                physical_size: physical,
            };

            if count % 64 == 0 && last_status.elapsed() >= Duration::from_millis(50) {
                last_status = Instant::now();
                control.set_status((fi.path.clone(), ds.summary()));
            }

            let attrs = metadata.file_attributes();
            let lznt1 = attrs & FILE_ATTRIBUTE_COMPRESSED != 0;
            // Online-only cloud placeholders (OneDrive etc.) have no local
            // data; they must not be opened, or they'd be downloaded.
            let cloud = attrs & CLOUD_ONLY_ATTRIBUTES != 0;
            // NTFS-compressed files also have physical < logical; with
            // recompression on, they're candidates like any other file.
            let already = !cloud
                && fi.physical_size < fi.logical_size
                && !(lznt1 && rules.recompress_lznt1);

            let reason = if cloud {
                Some(SkipReason::Cloud)
            } else if already {
                None
            } else if fi.logical_size == 0 {
                Some(SkipReason::Empty)
            } else if !rules.size_ok(fi.logical_size) {
                Some(SkipReason::Size)
            } else if attrs & FILE_ATTRIBUTE_SYSTEM != 0 && !rules.compress_system {
                Some(SkipReason::System)
            } else if attrs & FILE_ATTRIBUTE_READONLY != 0 && !rules.compress_readonly {
                Some(SkipReason::ReadOnly)
            } else if attrs & FILE_ATTRIBUTE_TEMPORARY != 0 && !rules.compress_temporary {
                Some(SkipReason::Temporary)
            } else if lznt1 && !rules.recompress_lznt1 {
                Some(SkipReason::Lznt1)
            } else if excludes.is_match(&entry_path) || !rules.included(&entry_path) {
                Some(SkipReason::Pattern)
            } else if let Some(r) = incompressible.reason_for(&entry_path) {
                Some(SkipReason::Incompressible(r))
            } else if incompressible.contains_legacy(&entry_path) {
                legacy_hits.push(entry_path.clone());
                Some(SkipReason::Incompressible(IncompressibleReason::Unknown))
            } else {
                None
            };

            match reason {
                _ if already => ds.push(FileKind::Compressed, fi),
                Some(reason) => ds.skip(reason, fi),
                None => ds.push(FileKind::Compressible, fi),
            }
        }

        drop(walker);
        drop(incompressible);
        if !legacy_hits.is_empty() {
            let _ = pathdb().write().unwrap().migrate(&legacy_hits);
        }

        if cancelled {
            return Err(ds);
        }

        Ok(ds)
    }
}

#[test]
fn it_walks() {
    use crate::background::BackgroundHandle;
    use crate::config::Config;

    let rules = ScanRules::from_config(&Config::default()).unwrap();
    let scanner = FolderScan::new("C:\\Games", rules);

    let task = BackgroundHandle::spawn(scanner);

    let deadline = Instant::now() + Duration::from_millis(2000);

    loop {
        let ret = task.wait_timeout(Duration::from_millis(100));

        if ret.is_some() {
            println!("Scanned: {:?}", ret);
            break;
        } else {
            println!("Status: {:?}", task.status());
        }

        if Instant::now() > deadline {
            task.cancel();
        }
    }
}
