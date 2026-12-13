//! In-memory event log shown on the Logs page, mirrored to a text file.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lazy_static::lazy_static;
use serde_derive::Serialize;

const MAX_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    Info,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: u64,
    pub time: String,
    pub level: Level,
    pub op: &'static str,
    pub message: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub level: Level,
    pub message: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Query {
    pub total: usize,
    pub errors: usize,
    pub warnings: usize,
    pub matched: usize,
    pub groups: Vec<Group>,
    pub items: Vec<Entry>,
    pub file: String,
}

#[derive(Default)]
struct State {
    entries: VecDeque<Entry>,
    next_id: u64,
    file_path: Option<PathBuf>,
    file: Option<File>,
}

lazy_static! {
    static ref LOG: Mutex<State> = Mutex::new(State::default());
}

/// Start mirroring the log to a file (appending).
pub fn init<P: AsRef<Path>>(path: P) {
    let path = path.as_ref().to_path_buf();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Keep the file from growing forever: start over past 10 MiB.
    if std::fs::metadata(&path).map(|m| m.len() > 10 << 20).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path).ok();
    let mut st = LOG.lock().unwrap();
    st.file_path = Some(path);
    st.file = file;
}

pub fn file_path() -> Option<PathBuf> {
    LOG.lock().unwrap().file_path.clone()
}

#[cfg(windows)]
pub fn now() -> (String, String) {
    use winapi::um::minwinbase::SYSTEMTIME;
    use winapi::um::sysinfoapi::GetLocalTime;

    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let date = format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
    let time = format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond);
    (date, time)
}

#[cfg(not(windows))]
pub fn now() -> (String, String) {
    (String::new(), String::new())
}

/// Messages are grouped by exact text, so keep them free of stray whitespace.
fn normalise(msg: String) -> String {
    msg.trim().to_string()
}

pub fn log<P: AsRef<Path>, M: Display>(level: Level, op: &'static str, path: P, msg: M) {
    let (date, time) = now();
    let message = normalise(msg.to_string());
    let path = path.as_ref().to_string_lossy().into_owned();

    let mut st = LOG.lock().unwrap();
    let id = st.next_id;
    st.next_id += 1;

    if let Some(f) = st.file.as_mut() {
        let _ = write!(
            f,
            "{} {}\t{}\t{}\t{}\t{}\r\n",
            date,
            time,
            level.name(),
            op,
            message,
            path
        );
    }

    if st.entries.len() >= MAX_ENTRIES {
        st.entries.pop_front();
    }
    st.entries.push_back(Entry {
        id,
        time,
        level,
        op,
        message,
        path,
    });
}

pub fn error<P: AsRef<Path>, M: Display>(op: &'static str, path: P, msg: M) {
    log(Level::Error, op, path, msg)
}

pub fn warning<P: AsRef<Path>, M: Display>(op: &'static str, path: P, msg: M) {
    log(Level::Warning, op, path, msg)
}

pub fn info<P: AsRef<Path>, M: Display>(op: &'static str, path: P, msg: M) {
    log(Level::Info, op, path, msg)
}

pub fn clear() {
    LOG.lock().unwrap().entries.clear();
}

/// `level`: "all", "problems" (errors and warnings), "error", "warning" or
/// "info". `group`: only entries with exactly this message. `search`: every
/// word must appear in the message or path. Items are newest first.
pub fn query(level: &str, group: Option<&str>, search: &str, limit: usize) -> Query {
    let words: Vec<String> = search
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();

    let level_ok = |l: Level| match level {
        "error" => l == Level::Error,
        "warning" => l == Level::Warning,
        "info" => l == Level::Info,
        "problems" => l != Level::Info,
        _ => true,
    };

    let st = LOG.lock().unwrap();
    let mut q = Query::default();
    let mut groups: BTreeMap<(Level, String), usize> = BTreeMap::new();

    q.total = st.entries.len();
    q.file = st
        .file_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    for e in st.entries.iter().rev() {
        match e.level {
            Level::Error => q.errors += 1,
            Level::Warning => q.warnings += 1,
            Level::Info => (),
        }

        if !level_ok(e.level) {
            continue;
        }

        if !words.is_empty() {
            let hay = format!("{}\n{}", e.message, e.path).to_lowercase();
            if !words.iter().all(|w| hay.contains(w.as_str())) {
                continue;
            }
        }

        *groups.entry((e.level, e.message.clone())).or_insert(0) += 1;

        if group.map_or(true, |g| g == e.message) {
            q.matched += 1;
            if q.items.len() < limit {
                q.items.push(e.clone());
            }
        }
    }

    let mut groups: Vec<Group> = groups
        .into_iter()
        .map(|((level, message), count)| Group {
            level,
            message,
            count,
        })
        .collect();
    groups.sort_by(|a, b| a.level.cmp(&b.level).then(b.count.cmp(&a.count)));
    q.groups = groups;
    q
}

#[test]
fn log_groups_and_filters() {
    error("compress", "C:\\a", "Access is denied. (os error 5)");
    error("compress", "C:\\b", "Access is denied. (os error 5)");
    warning("scan", "C:\\c", "Cannot read: whatever");
    info("scan", "C:\\", "Scan started");

    let q = query("problems", None, "", 10);
    assert_eq!(q.errors, 2);
    assert_eq!(q.items.len(), 3);
    assert_eq!(q.groups[0].count, 2);

    let q = query("all", Some("Access is denied. (os error 5)"), "", 10);
    assert_eq!(q.matched, 2);

    let q = query("all", None, "c:\\b", 10);
    assert_eq!(q.matched, 1);
}
