//! History of compression sessions, so that each one can be rolled back.
//!
//! Each session is two files in the history folder: `<id>.json` with the
//! summary, and `<id>.files` listing every file it compressed (written as it
//! goes, so even an interrupted session can be rolled back).

use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lazy_static::lazy_static;
use serde_derive::{Deserialize, Serialize};

lazy_static! {
    static ref DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
}

pub fn init<P: AsRef<Path>>(dir: P) {
    *DIR.lock().unwrap() = Some(dir.as_ref().to_path_buf());
}

fn dir() -> Option<PathBuf> {
    DIR.lock().unwrap().clone()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    pub id: String,
    pub started: String,
    pub finished: Option<String>,
    pub folder: String,
    pub compression: String,
    pub files: usize,
    /// Bytes saved on disk by this session.
    pub saved: u64,
    /// Set once the session has been rolled back: when and what happened.
    pub rolled_back: Option<String>,
}

fn timestamp() -> String {
    let (date, time) = crate::log::now();
    format!("{} {}", date, time)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn meta_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{}.json", id))
}

fn files_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{}.files", id))
}

fn write_meta(dir: &Path, s: &Session) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(s).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    let tmp = dir.join(format!("{}.json.tmp", s.id));
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, meta_path(dir, &s.id))
}

pub struct Recorder {
    dir: PathBuf,
    session: Session,
    files: BufWriter<File>,
}

impl Recorder {
    pub fn start<P: AsRef<Path>>(folder: P, compression: String) -> Option<Self> {
        let dir = dir()?;
        std::fs::create_dir_all(&dir).ok()?;

        let started = timestamp();
        let base: String = started
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        let mut id = base.clone();
        let mut n = 1;
        while meta_path(&dir, &id).exists() {
            n += 1;
            id = format!("{}-{}", base, n);
        }

        let files = BufWriter::new(File::create(files_path(&dir, &id)).ok()?);
        let session = Session {
            id,
            started,
            folder: folder.as_ref().display().to_string(),
            compression,
            ..Session::default()
        };
        write_meta(&dir, &session).ok()?;

        Some(Self {
            dir,
            session,
            files,
        })
    }

    pub fn record<P: AsRef<Path>>(&mut self, path: P, saved: u64) {
        self.session.files += 1;
        self.session.saved += saved;
        let _ = self
            .files
            .write_all(path.as_ref().to_string_lossy().as_bytes());
        let _ = self.files.write_all(b"\n");
        // Flush now and then so an interrupted session can still be undone.
        if self.session.files % 256 == 0 {
            let _ = self.files.flush();
            let _ = write_meta(&self.dir, &self.session);
        }
    }

    pub fn finish(mut self) {
        let _ = self.files.flush();
        drop(self.files);
        if self.session.files == 0 {
            let _ = std::fs::remove_file(meta_path(&self.dir, &self.session.id));
            let _ = std::fs::remove_file(files_path(&self.dir, &self.session.id));
            return;
        }
        self.session.finished = Some(timestamp());
        let _ = write_meta(&self.dir, &self.session);
    }
}

/// All sessions, newest first.
pub fn list() -> Vec<Session> {
    let dir = match dir() {
        Some(dir) => dir,
        None => return vec![],
    };
    let mut out: Vec<Session> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().map_or(false, |e| e == "json"))
                .filter_map(|p| std::fs::read(p).ok())
                .filter_map(|d| serde_json::from_slice::<Session>(&d).ok())
                .filter(|s| valid_id(&s.id))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

pub fn get(id: &str) -> Option<Session> {
    if !valid_id(id) {
        return None;
    }
    let data = std::fs::read(meta_path(&dir()?, id)).ok()?;
    serde_json::from_slice(&data).ok()
}

pub fn files(id: &str) -> Vec<PathBuf> {
    let dir = match dir() {
        Some(dir) if valid_id(id) => dir,
        _ => return vec![],
    };
    File::open(files_path(&dir, id))
        .map(|f| {
            BufReader::new(f)
                .lines()
                .filter_map(|l| l.ok())
                .map(|l| l.trim_end_matches('\r').to_string())
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

pub fn mark_rolled_back(id: &str, what: &str) {
    if let (Some(dir), Some(mut s)) = (dir(), get(id)) {
        s.rolled_back = Some(format!("{}: {}", timestamp(), what));
        let _ = write_meta(&dir, &s);
    }
}

pub fn delete(id: &str) {
    if let Some(dir) = dir().filter(|_| valid_id(id)) {
        let _ = std::fs::remove_file(meta_path(&dir, id));
        let _ = std::fs::remove_file(files_path(&dir, id));
    }
}
