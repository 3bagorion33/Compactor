use directories::ProjectDirs;
use lazy_static::lazy_static;
use std::sync::RwLock;

use crate::config::ConfigFile;
use crate::pathdb::PathDb;

lazy_static! {
    static ref PATHDB: RwLock<PathDb> = RwLock::new(PathDb::default());
    static ref CONFIG: RwLock<ConfigFile> = RwLock::new(ConfigFile::default());
}

pub fn init() {
    if let Some(dirs) = ProjectDirs::from("", "Freaky", "Compactor") {
        {
            let mut db = pathdb().write().unwrap();
            db.set_backing(
                dirs.cache_dir().join("incompressible.txt"),
                dirs.cache_dir().join("incompressible.dat"),
            );
            let _ = db.load();
        }
        *config().write().unwrap() = ConfigFile::new(dirs.config_dir().join("config.json"));
        crate::log::init(dirs.cache_dir().join("compactor.log"));
        crate::history::init(dirs.cache_dir().join("history"));
    }
}

pub fn config() -> &'static RwLock<ConfigFile> {
    &CONFIG
}

pub fn pathdb() -> &'static RwLock<PathDb> {
    &PATHDB
}
