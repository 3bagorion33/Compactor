//! A list of files found to be incompressible, stored as plain paths so that
//! the user can browse, search and remove them.
//!
//! Older versions stored only 128-bit hashes of paths (`incompressible.dat`).
//! Those are still honoured for lookups, but cannot be listed; they can only be
//! cleared all at once.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use hashfilter::HashFilter;

/// Why a file was put on the incompressible list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The compressibility estimate was at or above the configured threshold.
    Estimate,
    /// Windows refused: ERROR_COMPRESSION_NOT_BENEFICIAL.
    NotBeneficial,
    /// Windows reported success, but the size on disk did not shrink.
    NoGain,
    /// Recorded by an older version, which didn't keep the reason.
    Unknown,
}

impl Reason {
    fn code(self) -> char {
        match self {
            Reason::Estimate => 'E',
            Reason::NotBeneficial => 'N',
            Reason::NoGain => 'G',
            Reason::Unknown => 'U',
        }
    }

    fn from_code(c: char) -> Option<Self> {
        match c {
            'E' => Some(Reason::Estimate),
            'N' => Some(Reason::NotBeneficial),
            'G' => Some(Reason::NoGain),
            'U' => Some(Reason::Unknown),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Reason::Estimate => "estimate",
            Reason::NotBeneficial => "not_beneficial",
            Reason::NoGain => "no_gain",
            Reason::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    reason: Reason,
}

/// Parse a line of incompressible.txt: `<code>\t<path>`, or a bare path as
/// written by 0.11.0-0.11.2.
fn parse_line(line: &str) -> (Reason, &str) {
    let mut chars = line.chars();
    if let (Some(c), Some('\t')) = (chars.next(), chars.next()) {
        if let Some(r) = Reason::from_code(c) {
            return (r, &line[2..]);
        }
    }
    (Reason::Unknown, line)
}

#[derive(Debug, Default)]
pub struct PathDb {
    backing: Option<PathBuf>,
    legacy_backing: Option<PathBuf>,
    // lowercased key -> original path as recorded, and why
    paths: BTreeMap<String, Entry>,
    legacy: HashFilter,
    legacy_count: u64,
    loaded: bool,
    dirty: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub total: usize,
    pub matched: usize,
    pub legacy: u64,
    pub items: Vec<(String, &'static str)>,
}

fn key_for(path: &str) -> String {
    path.to_lowercase()
}

impl PathDb {
    pub fn set_backing<P: AsRef<Path>, L: AsRef<Path>>(&mut self, path: P, legacy: L) {
        self.backing = Some(path.as_ref().to_owned());
        self.legacy_backing = Some(legacy.as_ref().to_owned());
        self.legacy = HashFilter::open(legacy.as_ref());
        self.paths.clear();
        self.loaded = false;
        self.dirty = false;
    }

    /// Load from disk once. Subsequent calls are no-ops.
    pub fn load(&mut self) -> io::Result<()> {
        if self.loaded {
            return Ok(());
        }
        self.loaded = true;

        if let Some(legacy) = &self.legacy_backing {
            if std::fs::metadata(legacy).map(|m| m.len() > 0).unwrap_or(false) {
                let _ = self.legacy.load();
            }
            self.legacy_count = self.legacy.len() as u64;
        }

        let path = match &self.backing {
            Some(path) => path,
            None => return Ok(()),
        };

        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(ref e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };

        for line in BufReader::new(file).lines() {
            let line = line?;
            let line = line.trim_end_matches('\r');
            if !line.is_empty() {
                let (reason, path) = parse_line(line);
                self.paths.insert(
                    key_for(path),
                    Entry {
                        path: path.to_string(),
                        reason,
                    },
                );
            }
        }

        Ok(())
    }

    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }

        let path = match &self.backing {
            Some(path) => path.clone(),
            None => return Ok(()),
        };

        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }

        let tmp = path.with_extension("tmp");
        {
            let mut out = BufWriter::new(std::fs::File::create(&tmp)?);
            for e in self.paths.values() {
                let mut code = [0u8; 4];
                out.write_all(e.reason.code().encode_utf8(&mut code).as_bytes())?;
                out.write_all(b"\t")?;
                out.write_all(e.path.as_bytes())?;
                out.write_all(b"\n")?;
            }
            out.into_inner()?.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        self.dirty = false;
        Ok(())
    }

    pub fn insert<P: AsRef<Path>>(&mut self, path: P, reason: Reason) -> bool {
        let s = path.as_ref().to_string_lossy().into_owned();
        let inserted = self
            .paths
            .insert(key_for(&s), Entry { path: s, reason })
            .is_none();
        self.dirty = true;
        if inserted {
            self.dirty = true;
        }
        inserted
    }

    pub fn contains<P: AsRef<Path>>(&self, path: P) -> bool {
        let path = path.as_ref();
        self.contains_listed(path) || self.contains_legacy(path)
    }

    pub fn contains_listed<P: AsRef<Path>>(&self, path: P) -> bool {
        self.paths
            .contains_key(&key_for(&path.as_ref().to_string_lossy()))
    }

    /// Why a listed path is on the list.
    pub fn reason_for<P: AsRef<Path>>(&self, path: P) -> Option<Reason> {
        self.paths
            .get(&key_for(&path.as_ref().to_string_lossy()))
            .map(|e| e.reason)
    }

    /// Only in the hashed list from older versions.
    pub fn contains_legacy<P: AsRef<Path>>(&self, path: P) -> bool {
        self.legacy_count > 0 && self.legacy.contains(path.as_ref())
    }

    pub fn legacy_count(&self) -> u64 {
        self.legacy_count
    }

    /// Move paths found in the legacy hashed list into the readable list.
    pub fn migrate(&mut self, paths: &[PathBuf]) -> io::Result<usize> {
        let mut moved = 0;
        for p in paths {
            if self.legacy.remove(p.as_path()) {
                moved += 1;
            }
            self.insert(p, Reason::Unknown);
        }
        if moved > 0 {
            self.legacy_count = self.legacy.len() as u64;
            self.save()?;
            self.legacy.rewrite()?;
        }
        Ok(moved)
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    fn matches(query: &[String], key: &str) -> bool {
        query.iter().all(|q| key.contains(q.as_str()))
    }

    fn split_query(query: &str) -> Vec<String> {
        query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect()
    }

    /// Case-insensitive search: every whitespace-separated word must appear in
    /// the path. Returns at most `limit` items.
    pub fn query(&self, query: &str, limit: usize) -> Query {
        let words = Self::split_query(query);
        let mut items = Vec::new();
        let mut matched = 0;

        for (key, e) in &self.paths {
            if Self::matches(&words, key) || Self::matches(&words, e.reason.name()) {
                matched += 1;
                if items.len() < limit {
                    items.push((e.path.clone(), e.reason.name()));
                }
            }
        }

        Query {
            total: self.paths.len(),
            matched,
            legacy: self.legacy_count,
            items,
        }
    }

    pub fn remove_paths(&mut self, paths: &[String]) -> usize {
        let mut removed = 0;
        let mut legacy_changed = false;
        for p in paths {
            if self.paths.remove(&key_for(p)).is_some() {
                removed += 1;
            }
            if self.legacy_count > 0 && self.legacy.remove(Path::new(p)) {
                legacy_changed = true;
            }
        }
        if legacy_changed {
            self.legacy_count = self.legacy.len() as u64;
            let _ = self.legacy.rewrite();
        }
        if removed > 0 {
            self.dirty = true;
        }
        removed
    }

    pub fn remove_matching(&mut self, query: &str) -> usize {
        let words = Self::split_query(query);
        let before = self.paths.len();
        self.paths
            .retain(|key, e| !(Self::matches(&words, key) || Self::matches(&words, e.reason.name())));
        let removed = before - self.paths.len();
        if removed > 0 {
            self.dirty = true;
        }
        removed
    }

    /// Snapshot of all recorded paths, for checking existence without holding
    /// a lock on the database.
    pub fn all_paths(&self) -> Vec<String> {
        self.paths.values().map(|e| e.path.clone()).collect()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.paths.clear();
        self.dirty = true;
        self.legacy = HashFilter::default();
        self.legacy_count = 0;
        if let Some(legacy) = &self.legacy_backing {
            match std::fs::remove_file(legacy) {
                Ok(()) => (),
                Err(ref e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
            self.legacy = HashFilter::open(legacy);
        }
        self.save()
    }
}

#[test]
fn pathdb_roundtrip() {
    let dir = tempdir::TempDir::new("pathdb-test").unwrap();
    let mut db = PathDb::default();
    db.set_backing(dir.path().join("list.txt"), dir.path().join("legacy.dat"));
    db.load().unwrap();
    assert!(db.insert("C:\\Games\\Foo\\data.pak", Reason::Estimate));
    assert!(!db.insert("c:\\games\\foo\\DATA.pak", Reason::Estimate));
    db.insert("C:\\Games\\Bar\\other.bin", Reason::NotBeneficial);
    db.save().unwrap();

    let mut db2 = PathDb::default();
    db2.set_backing(dir.path().join("list.txt"), dir.path().join("legacy.dat"));
    db2.load().unwrap();
    assert_eq!(db2.len(), 2);
    assert!(db2.contains("C:\\GAMES\\foo\\data.pak"));
    assert_eq!(db2.query("foo PAK", 10).matched, 1);
    assert_eq!(db2.reason_for("c:\\games\\bar\\other.bin"), Some(Reason::NotBeneficial));
    assert_eq!(db2.query("not_beneficial", 10).matched, 1);
    assert_eq!(db2.remove_matching("games"), 2);
    assert_eq!(db2.len(), 0);
}

#[test]
fn pathdb_migrates_legacy() {
    let dir = tempdir::TempDir::new("pathdb-legacy").unwrap();
    let legacy = dir.path().join("legacy.dat");
    {
        let mut hf = HashFilter::open(&legacy);
        hf.insert(PathBuf::from("C:\\a\\one.bin"));
        hf.insert(PathBuf::from("C:\\a\\two.bin"));
        hf.save().unwrap();
    }

    let mut db = PathDb::default();
    db.set_backing(dir.path().join("list.txt"), &legacy);
    db.load().unwrap();
    assert_eq!(db.legacy_count(), 2);
    assert!(db.contains_legacy(Path::new("C:\\a\\one.bin")));
    assert_eq!(db.migrate(&[PathBuf::from("C:\\a\\one.bin")]).unwrap(), 1);
    assert_eq!(db.legacy_count(), 1);
    assert!(db.contains_listed("C:\\a\\one.bin"));

    let mut db2 = PathDb::default();
    db2.set_backing(dir.path().join("list.txt"), &legacy);
    db2.load().unwrap();
    assert_eq!(db2.legacy_count(), 1);
    assert_eq!(db2.len(), 1);
    assert!(!db2.contains_legacy(Path::new("C:\\a\\one.bin")));
    assert!(db2.contains_legacy(Path::new("C:\\a\\two.bin")));
}

#[test]
fn pathdb_reads_old_format() {
    assert_eq!(parse_line("C:\\x\\y.bin"), (Reason::Unknown, "C:\\x\\y.bin"));
    assert_eq!(parse_line("E\tC:\\x\\y.bin"), (Reason::Estimate, "C:\\x\\y.bin"));
}
