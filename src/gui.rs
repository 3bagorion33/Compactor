use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crossbeam_channel::{bounded, Receiver};
use dirs_sys::known_folder;
use serde_derive::{Deserialize, Serialize};
use web_view::*;
use winapi::um::knownfolders;

use crate::backend::Backend;
use crate::config::Config;
use crate::folder::FolderSummary;
use crate::persistence::{self, config, pathdb};

// messages received from the GUI
#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type")]
pub enum GuiRequest {
    OpenUrl {
        url: String,
    },
    SaveConfig {
        decimal: bool,
        compression: String,
        excludes: String,
        #[serde(default)]
        includes: String,
        #[serde(default)]
        threads: usize,
        #[serde(default = "default_ratio")]
        ratio_threshold: f32,
        #[serde(default = "default_min_size")]
        min_size: u64,
        #[serde(default)]
        max_size: u64,
        #[serde(default)]
        compress_readonly: bool,
        #[serde(default)]
        compress_system: bool,
        #[serde(default)]
        compress_temporary: bool,
        #[serde(default)]
        recompress_lznt1: bool,
    },
    ResetConfig,
    ExclusionsQuery {
        query: String,
    },
    ExclusionsRemove {
        paths: Vec<String>,
        query: String,
    },
    ExclusionsRemoveMatching {
        query: String,
    },
    ExclusionsPrune {
        query: String,
    },
    ExclusionsClear {
        query: String,
    },
    LogQuery {
        level: String,
        #[serde(default)]
        group: Option<String>,
        query: String,
    },
    LogClear,
    LogOpenFile,
    HistoryList,
    HistoryRollback {
        id: String,
    },
    HistoryDelete {
        id: String,
    },
    ChooseFolder,
    Compress,
    Decompress,
    Pause,
    Resume,
    Analyse,
    Stop,
    Quit,
}

// messages to send to the GUI
#[derive(Serialize)]
#[serde(tag = "type")]
pub enum GuiResponse {
    Version {
        date: String,
        version: String,
    },
    Config {
        decimal: bool,
        compression: String,
        excludes: String,
        includes: String,
        threads: usize,
        cpus: usize,
        ratio_threshold: f32,
        min_size: u64,
        max_size: u64,
        compress_readonly: bool,
        compress_system: bool,
        compress_temporary: bool,
        recompress_lznt1: bool,
    },
    Exclusions {
        total: usize,
        matched: usize,
        legacy: u64,
        items: Vec<(String, &'static str)>,
        limit: usize,
        message: Option<String>,
    },
    Log {
        log: crate::log::Query,
        limit: usize,
    },
    History {
        sessions: Vec<crate::history::Session>,
    },
    Folder {
        path: PathBuf,
    },
    Status {
        status: String,
        pct: Option<f32>,
    },
    FolderSummary {
        info: FolderSummary,
    },
    Paused,
    Resumed,
    Scanned,
    Stopped,
    Compacting,
}

pub struct GuiWrapper<T>(Handle<T>);

impl<T> GuiWrapper<T> {
    pub fn new(handle: Handle<T>) -> Self {
        let gui = Self(handle);
        gui.version();
        gui.config();
        gui
    }

    pub fn send(&self, msg: &GuiResponse) {
        let js = format!(
            "Response.dispatch(JSON.parse({}))",
            serde_json::to_string(msg)
                .and_then(|s| serde_json::to_string(&s))
                .expect("serialize")
        );
        self.0.dispatch(move |wv| wv.eval(&js)).ok(); // let errors bubble through via messages
    }

    pub fn version(&self) {
        let version = GuiResponse::Version {
            date: env!("VERGEN_BUILD_DATE").to_string(),
            version: format!("{}-{}", env!("CARGO_PKG_VERSION"), env!("VERGEN_SHA_SHORT")),
        };
        self.send(&version);
    }

    pub fn config(&self) {
        let s = config().read().unwrap().current();
        self.send(&config_response(&s));
    }

    pub fn summary(&self, info: FolderSummary) {
        self.send(&GuiResponse::FolderSummary { info });
    }

    pub fn status<S: AsRef<str>>(&self, msg: S, val: Option<f32>) {
        self.send(&GuiResponse::Status {
            status: msg.as_ref().to_owned(),
            pct: val,
        });
    }

    pub fn folder<P: AsRef<Path>>(&self, path: P) {
        self.send(&GuiResponse::Folder {
            path: path.as_ref().to_path_buf(),
        });
    }

    pub fn paused(&self) {
        self.send(&GuiResponse::Paused);
    }

    pub fn resumed(&self) {
        self.send(&GuiResponse::Resumed);
    }

    pub fn scanned(&self) {
        self.send(&GuiResponse::Scanned);
    }

    pub fn stopped(&self) {
        self.send(&GuiResponse::Stopped);
    }

    pub fn compacting(&self) {
        self.send(&GuiResponse::Compacting);
    }

    pub fn choose_folder(&self) -> Receiver<Option<PathBuf>> {
        let (tx, rx) = bounded::<Option<PathBuf>>(1);
        let _ = self.0.dispatch(move |_| {
            let last = config()
                .read()
                .unwrap()
                .current()
                .last_folder
                .filter(|p| Path::new(p).is_dir());
            let folder = last.unwrap_or_else(|| {
                known_folder(&knownfolders::FOLDERID_ProgramFiles)
                    .and_then(|path| path.to_str().map(str::to_string))
                    .unwrap_or_default()
            });
            let params = wfd::DialogParams {
                options: wfd::FOS_PICKFOLDERS,
                title: "Select a directory",
                default_folder: &folder,
                ..Default::default()
            };
            let _ = tx.send(
                wfd::open_dialog(params).map(|res| res.selected_file_path).ok()
            );
            Ok(())
        });

        rx
    }
}

pub fn spawn_gui() {
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();
    ctrlc::set_handler(move || {
        r.store(false, Ordering::SeqCst);
    })
    .expect("Error setting Ctrl-C handler");

    let html = format!(
        include_str!("ui/index.html"),
        style = include_str!("ui/style.css"),
        script = format!(
            "{}\n{}",
            include_str!("ui/cash.min.js"),
            include_str!("ui/app.js")
        )
    );

    let (from_gui, from_gui_rx) = bounded::<GuiRequest>(128);

    let mut webview = web_view::builder()
        .title("Compactor")
        .content(Content::Html(html))
        .size(860, 700)
        .resizable(true)
        .debug(true)
        .user_data(())
        .invoke_handler(move |mut webview, arg| {
            match serde_json::from_str::<GuiRequest>(arg) {
                Ok(GuiRequest::OpenUrl { url }) => {
                    let _ = open::that(url);
                }
                Ok(GuiRequest::SaveConfig {
                    decimal,
                    compression,
                    excludes,
                    includes,
                    threads,
                    ratio_threshold,
                    min_size,
                    max_size,
                    compress_readonly,
                    compress_system,
                    compress_temporary,
                    recompress_lznt1,
                }) => {
                    let lines = |s: &str| -> Vec<String> {
                        s.split('\n').map(|l| l.trim().to_owned()).collect()
                    };
                    let s = Config {
                        decimal,
                        compression: compression.parse().unwrap_or_default(),
                        excludes: lines(&excludes),
                        includes: lines(&includes),
                        threads,
                        ratio_threshold,
                        min_size,
                        max_size,
                        compress_readonly,
                        compress_system,
                        compress_temporary,
                        recompress_lznt1,
                        last_folder: config().read().unwrap().current().last_folder,
                    }
                    .sanitised();

                    if let Err(msg) = s.validate() {
                        tinyfiledialogs::message_box_ok(
                            "Settings Error",
                            &msg,
                            tinyfiledialogs::MessageBoxIcon::Error,
                        );
                    } else {
                        store_config(&mut webview, s);
                    }
                }
                Ok(GuiRequest::ResetConfig) => {
                    let last_folder = config().read().unwrap().current().last_folder;
                    store_config(
                        &mut webview,
                        Config {
                            last_folder,
                            ..Config::default()
                        },
                    );
                }
                Ok(GuiRequest::LogQuery { level, group, query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        let log = crate::log::query(&level, group.as_deref(), &query, LOG_LIMIT);
                        GuiWrapper(handle).send(&GuiResponse::Log {
                            log,
                            limit: LOG_LIMIT,
                        });
                    });
                }
                Ok(GuiRequest::HistoryList) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        GuiWrapper(handle).send(&GuiResponse::History {
                            sessions: crate::history::list(),
                        });
                    });
                }
                Ok(GuiRequest::HistoryDelete { id }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        if confirm("Delete this history entry? The files stay as they are; you just won't be able to roll this session back.") {
                            crate::history::delete(&id);
                        }
                        GuiWrapper(handle).send(&GuiResponse::History {
                            sessions: crate::history::list(),
                        });
                    });
                }
                Ok(GuiRequest::LogClear) => {
                    crate::log::clear();
                    message_dispatch(
                        &mut webview,
                        &GuiResponse::Log {
                            log: crate::log::query("all", None, "", LOG_LIMIT),
                            limit: LOG_LIMIT,
                        },
                    );
                }
                Ok(GuiRequest::LogOpenFile) => {
                    if let Some(path) = crate::log::file_path() {
                        let _ = open::that(path);
                    }
                }
                Ok(GuiRequest::ExclusionsQuery { query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || exclusions_reply(handle, &query, None));
                }
                Ok(GuiRequest::ExclusionsRemove { paths, query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        let removed = {
                            let mut db = pathdb().write().unwrap();
                            let n = db.remove_paths(&paths);
                            let _ = db.save();
                            n
                        };
                        crate::log::info("exclusions", "", format!("Removed {} selected entries from the incompressible list", removed));
                        exclusions_reply(handle, &query, Some(format!("Removed {} entries", removed)));
                    });
                }
                Ok(GuiRequest::ExclusionsRemoveMatching { query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        let matched = pathdb().read().unwrap().query(&query, 0).matched;
                        if matched == 0 {
                            return exclusions_reply(handle, &query, Some("Nothing matches".into()));
                        }
                        let what = if query.trim().is_empty() {
                            "all".to_string()
                        } else {
                            format!("all matching \"{}\"", query.trim())
                        };
                        if !confirm(&format!("Remove {} {} entries from the incompressible list?", what, matched)) {
                            return exclusions_reply(handle, &query, None);
                        }
                        let removed = {
                            let mut db = pathdb().write().unwrap();
                            let n = db.remove_matching(&query);
                            let _ = db.save();
                            n
                        };
                        crate::log::info("exclusions", "", format!("Removed {} entries matching \"{}\" from the incompressible list", removed, query.trim()));
                        exclusions_reply(handle, &query, Some(format!("Removed {} entries", removed)));
                    });
                }
                Ok(GuiRequest::ExclusionsPrune { query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        let all = pathdb().read().unwrap().all_paths();
                        GuiWrapper(handle.clone()).send(&GuiResponse::Status {
                            status: format!("Checking {} paths...", all.len()),
                            pct: None,
                        });
                        let missing: Vec<String> = all
                            .into_iter()
                            .filter(|p| !Path::new(p).exists())
                            .collect();
                        let removed = {
                            let mut db = pathdb().write().unwrap();
                            let n = db.remove_paths(&missing);
                            let _ = db.save();
                            n
                        };
                        exclusions_reply(
                            handle,
                            &query,
                            Some({
                                let m = format!("Removed {} entries for files that no longer exist", removed);
                                crate::log::info("exclusions", "", &m);
                                m
                            }),
                        );
                    });
                }
                Ok(GuiRequest::ExclusionsClear { query }) => {
                    let handle = webview.handle();
                    std::thread::spawn(move || {
                        if !confirm("Clear the whole incompressible list? Files on it will be tried again on the next compaction.") {
                            return exclusions_reply(handle, &query, None);
                        }
                        let res = pathdb().write().unwrap().clear();
                        let msg = match res {
                            Ok(()) => {
                                crate::log::info("exclusions", "", "Incompressible list cleared");
                                "Cleared".to_string()
                            }
                            Err(e) => {
                                crate::log::error("exclusions", "", format!("Error clearing incompressible list: {}", e));
                                format!("Error clearing list: {}", e)
                            }
                        };
                        exclusions_reply(handle, &query, Some(msg));
                    });
                }
                Ok(msg) => {
                    from_gui.send(msg).expect("GUI message queue");
                }
                Err(err) => {
                    eprintln!("Unhandled message {:?}: {:?}", arg, err);
                }
            }

            Ok(())
        })
        .build()
        .expect("WebView");

    persistence::init();

    let gui = GuiWrapper::new(webview.handle());
    let mut backend = Backend::new(gui, from_gui_rx);
    let bg = std::thread::spawn(move || {
        backend.run();
    });

    while running.load(Ordering::SeqCst) {
        match webview.step() {
            Some(Ok(_)) => (),
            Some(e) => {
                eprintln!("Error: {:?}", e);
            }
            None => {
                break;
            }
        }
    }

    webview.into_inner();

    bg.join().expect("background thread");
}

fn default_ratio() -> f32 {
    crate::config::DEFAULT_RATIO_THRESHOLD
}

fn default_min_size() -> u64 {
    crate::config::DEFAULT_MIN_SIZE
}

fn config_response(s: &Config) -> GuiResponse {
    GuiResponse::Config {
        decimal: s.decimal,
        compression: s.compression.to_string(),
        excludes: s.excludes.join("\n"),
        includes: s.includes.join("\n"),
        threads: s.threads,
        cpus: crate::config::cpu_count(),
        ratio_threshold: s.ratio_threshold,
        min_size: s.min_size,
        max_size: s.max_size,
        compress_readonly: s.compress_readonly,
        compress_system: s.compress_system,
        compress_temporary: s.compress_temporary,
        recompress_lznt1: s.recompress_lznt1,
    }
}

fn store_config<T>(webview: &mut web_view::WebView<'_, T>, s: Config) {
    message_dispatch(webview, &config_response(&s));
    let c = config();
    let mut c = c.write().unwrap();
    c.replace(s);
    if let Err(e) = c.save() {
        tinyfiledialogs::message_box_ok(
            "Settings Error",
            &format!("Error saving settings: {:?}", e),
            tinyfiledialogs::MessageBoxIcon::Error,
        );
    }
}

const EXCLUSIONS_LIMIT: usize = 500;
const LOG_LIMIT: usize = 500;

fn exclusions_reply<T>(handle: Handle<T>, query: &str, message: Option<String>) {
    let q = pathdb().read().unwrap().query(query, EXCLUSIONS_LIMIT);
    GuiWrapper(handle).send(&GuiResponse::Exclusions {
        total: q.total,
        matched: q.matched,
        legacy: q.legacy,
        items: q.items,
        limit: EXCLUSIONS_LIMIT,
        message,
    });
}

fn confirm(msg: &str) -> bool {
    tinyfiledialogs::message_box_yes_no(
        "Compactor",
        msg,
        tinyfiledialogs::MessageBoxIcon::Question,
        tinyfiledialogs::YesNo::No,
    ) == tinyfiledialogs::YesNo::Yes
}

fn message_dispatch<T>(wv: &mut web_view::WebView<'_, T>, msg: &GuiResponse) {
    let js = format!(
        "Response.dispatch({})",
        serde_json::to_string(msg).expect("serialize")
    );

    wv.eval(&js).ok();
}
