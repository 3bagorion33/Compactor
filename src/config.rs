use std::io;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde_derive::{Deserialize, Serialize};

use crate::compact::Compression;

#[derive(Debug, Default)]
pub struct ConfigFile {
    backing: Option<PathBuf>,
    config: Config,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub decimal: bool,
    pub compression: Compression,
    pub excludes: Vec<String>,
    /// If non-empty, only files matching one of these patterns are compressed.
    pub includes: Vec<String>,
    /// Number of files compressed in parallel. 0 means one per logical CPU.
    pub threads: usize,
    /// Files whose estimated compressed/original size ratio is at or above
    /// this are skipped as incompressible. 1.0 or more disables the estimate.
    pub ratio_threshold: f32,
    /// Files of this many bytes or fewer are skipped.
    pub min_size: u64,
    /// Files larger than this many bytes are skipped. 0 means no limit.
    pub max_size: u64,
    pub compress_readonly: bool,
    pub compress_system: bool,
    pub compress_temporary: bool,
    /// Replace legacy NTFS (LZNT1) compression with WOF compression.
    pub recompress_lznt1: bool,
    /// The folder chosen last time, opened again at start.
    pub last_folder: Option<String>,
}

pub const DEFAULT_RATIO_THRESHOLD: f32 = 0.95;
pub const DEFAULT_MIN_SIZE: u64 = 4096;

impl Default for Config {
    fn default() -> Self {
        Self {
            decimal: false,
            compression: Compression::default(),
            includes: vec![],
            threads: 0,
            ratio_threshold: DEFAULT_RATIO_THRESHOLD,
            min_size: DEFAULT_MIN_SIZE,
            max_size: 0,
            compress_readonly: false,
            compress_system: false,
            compress_temporary: false,
            recompress_lznt1: false,
            last_folder: None,
            excludes: vec![
                "*:\\Windows*",
                "*:\\System Volume Information*",
                "*:\\$*",
                "*.7z",
                "*.aac",
                "*.avi",
                "*.ba",
                "*.{bik,bk2,bnk,pc_binkvid}",
                "*.br",
                "*.bz2",
                "*.cab",
                "*.dl_",
                "*.docx",
                "*.flac",
                "*.flv",
                "*.gif",
                "*.gz",
                "*.jpeg",
                "*.jpg",
                "*.log",
                "*.lz4",
                "*.lzma",
                "*.lzx",
                "*.m[24]v",
                "*.m4a",
                "*.mkv",
                "*.mp[234]",
                "*.mpeg",
                "*.mpg",
                "*.ogg",
                "*.onepkg",
                "*.png",
                "*.pptx",
                "*.rar",
                "*.upk",
                "*.vob",
                "*.vs[st]x",
                "*.wem",
                "*.webm",
                "*.wm[afv]",
                "*.xap",
                "*.xnb",
                "*.xlsx",
                "*.xz",
                "*.zst",
                "*.zstd",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }
}

impl ConfigFile {
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self {
            backing: Some(path.as_ref().to_owned()),
            config: std::fs::read(path)
                .and_then(|data| {
                    serde_json::from_slice::<Config>(&data)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
                })
                .unwrap_or_default()
                .sanitised(),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        match &self.backing {
            Some(path) => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }

                let data = serde_json::to_string_pretty(&self.config).expect("Serialize");
                std::fs::write(path, &data)
            }
            None => Ok(()),
        }
    }

    pub fn current(&self) -> Config {
        self.config.clone()
    }

    pub fn replace(&mut self, c: Config) {
        self.config = c.sanitised();
    }
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, String> {
    let mut globs = GlobSetBuilder::new();
    for glob in patterns {
        globs.add(Glob::new(glob).map_err(|e| format!("{}: {}", glob, e))?);
    }
    globs.build().map_err(|e| e.to_string())
}

pub fn cpu_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

impl Config {
    pub fn globset(&self) -> Result<GlobSet, String> {
        build_globset(&self.excludes)
    }

    /// `None` means every file is eligible.
    pub fn include_globset(&self) -> Result<Option<GlobSet>, String> {
        if self.includes.is_empty() {
            Ok(None)
        } else {
            build_globset(&self.includes).map(Some)
        }
    }

    pub fn worker_threads(&self) -> usize {
        if self.threads == 0 {
            cpu_count()
        } else {
            self.threads
        }
        .max(1)
        .min(64)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.globset()?;
        self.include_globset()?;
        Ok(())
    }

    pub fn sanitised(mut self) -> Self {
        let clean = |v: Vec<String>| -> Vec<String> {
            v.into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        self.excludes = clean(self.excludes);
        self.includes = clean(self.includes);
        if !self.ratio_threshold.is_finite() || self.ratio_threshold <= 0.0 {
            self.ratio_threshold = DEFAULT_RATIO_THRESHOLD;
        }
        self.ratio_threshold = self.ratio_threshold.min(1.0);
        self.threads = self.threads.min(64);
        self
    }
}

#[test]
fn test_config() {
    let s = Config::default();

    assert!(s.globset().is_ok());
    let gs = s.globset().unwrap();

    assert!(gs.is_match("C:\\foo\\bar\\hmm.rar"));
    assert!(gs.is_match("C:\\Windows\\System32\\floop\\bla.txt"));
    assert!(gs.is_match("C:\\x.lz4"));
    assert!(s.include_globset().unwrap().is_none());
}

#[test]
fn test_old_config_loads() {
    let c: Config =
        serde_json::from_str(r#"{"decimal":true,"compression":"Lzx","excludes":["*.foo"]}"#)
            .unwrap();
    assert!(c.decimal);
    assert_eq!(c.ratio_threshold, DEFAULT_RATIO_THRESHOLD);
    assert_eq!(c.min_size, DEFAULT_MIN_SIZE);
    assert_eq!(c.excludes, vec!["*.foo".to_string()]);
}
