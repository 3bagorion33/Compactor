use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, TryRecvError};
use filesize::PathExt;

use crate::background::BackgroundHandle;
use crate::compression::{is_cloud_only, Job, JobResult, Operation, Outcome, WorkerPool};
use crate::log;
use crate::pathdb::Reason;
use crate::folder::{FileInfo, FileKind, FolderInfo, FolderScan, ScanRules, SkipReason};
use crate::gui::{GuiRequest, GuiWrapper};
use crate::persistence::{config, pathdb};

pub struct Backend<T> {
    gui: GuiWrapper<T>,
    msg: Receiver<GuiRequest>,
    info: Option<FolderInfo>,
}

fn format_size(size: u64, decimal: bool) -> String {
    use humansize::{file_size_opts as options, FileSize};

    size.file_size(if decimal {
        options::DECIMAL
    } else {
        options::BINARY
    })
    .expect("file size")
}

fn scan_totals(info: &FolderInfo) -> String {
    let s = info.summary();
    format!(
        ": {} compressed, {} compressible, {} excluded",
        s.compressed.count, s.compressible.count, s.skipped.count
    )
}

impl<T> Backend<T> {
    pub fn new(gui: GuiWrapper<T>, msg: Receiver<GuiRequest>) -> Self {
        Self {
            gui,
            msg,
            info: None,
        }
    }

    pub fn run(&mut self) {
        loop {
            match self.msg.recv() {
                Ok(GuiRequest::ChooseFolder) => {
                    let path = self.gui.choose_folder().recv().ok().flatten();

                    if let Some(path) = path {
                        self.gui.folder(&path);
                        self.scan_loop(path);
                    }
                }
                Ok(GuiRequest::Analyse) if self.info.is_some() => {
                    let path = self.info.take().unwrap().path;
                    self.gui.folder(&path);
                    self.scan_loop(path);
                }
                Ok(GuiRequest::Compress) if self.info.is_some() => {
                    self.compress_loop();
                }
                Ok(GuiRequest::Decompress) if self.info.is_some() => {
                    self.uncompress_loop();
                }
                Ok(msg) => {
                    eprintln!("Backend: Ignored message: {:?}", msg);
                }
                Err(_) => {
                    eprintln!("Backend: exit run loop");
                    break;
                }
            }
        }
    }

    fn scan_loop(&mut self, path: PathBuf) {
        let rules = match ScanRules::from_config(&config().read().unwrap().current()) {
            Ok(rules) => rules,
            Err(e) => {
                self.gui.status(format!("Settings error: {}", e), Some(0.0));
                self.gui.stopped();
                self.info = Some(FolderInfo::new(&path));
                return;
            }
        };

        log::info("scan", &path, "Scan started");
        let scanner = FolderScan::new(path, rules);
        let task = BackgroundHandle::spawn(scanner);
        let start = Instant::now();

        self.gui.status("Scanning", None);
        loop {
            let msg = self.msg.recv_timeout(Duration::from_millis(25));

            match msg {
                Ok(GuiRequest::Pause) => {
                    task.pause();
                    self.gui.status("Paused", Some(0.5));
                    self.gui.paused();
                }
                Ok(GuiRequest::Resume) => {
                    task.resume();
                    self.gui.status("Scanning", None);
                    self.gui.resumed();
                }
                Ok(GuiRequest::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    task.cancel();
                }
                Ok(msg) => {
                    eprintln!("Ignored message: {:?}", msg);
                }
                Err(RecvTimeoutError::Timeout) => (),
            }

            match task.wait_timeout(Duration::from_millis(25)) {
                Some(Ok(info)) => {
                    log::info(
                        "scan",
                        &info.path,
                        format!("Scanned in {:.2?}{}", start.elapsed(), scan_totals(&info)),
                    );
                    self.gui
                        .status(format!("Scanned in {:.2?}", start.elapsed()), Some(1.0));
                    self.gui.summary(info.summary());
                    self.gui.scanned();
                    self.info = Some(info);
                    break;
                }
                Some(Err(info)) => {
                    log::info(
                        "scan",
                        &info.path,
                        format!("Scan stopped after {:.2?}{}", start.elapsed(), scan_totals(&info)),
                    );
                    self.gui.status(
                        format!("Scan stopped after {:.2?}", start.elapsed()),
                        Some(0.5),
                    );
                    self.gui.summary(info.summary());
                    self.gui.stopped();
                    self.info = Some(info);
                    break;
                }
                None => {
                    if let Some(status) = task.status() {
                        self.gui
                            .status(format!("Scanning: {}", status.0.display()), None);
                        self.gui.summary(status.1);
                    }
                }
            }
        }
    }

    fn compress_loop(&mut self) {
        self.process_loop(true);
    }

    fn uncompress_loop(&mut self) {
        self.process_loop(false);
    }

    /// Compress or decompress the current folder's files using a pool of
    /// worker threads.
    fn process_loop(&mut self, compress: bool) {
        let cfg = config().read().unwrap().current();
        let threads = cfg.worker_threads();
        let decimal = cfg.decimal;

        let op = if compress {
            Operation::Compress {
                compression: cfg.compression,
                ratio_threshold: cfg.ratio_threshold,
            }
        } else {
            Operation::Decompress
        };
        let source = if compress {
            FileKind::Compressible
        } else {
            FileKind::Compressed
        };
        let verb = if compress { "Compacting" } else { "Expanding" };
        let op_name = if compress { "compress" } else { "decompress" };

        let (job_tx, job_rx) = unbounded::<Job>();
        let (res_tx, res_rx) = unbounded::<JobResult>();
        let pool = WorkerPool::spawn(threads, op, job_rx, res_tx);
        let start = Instant::now();

        let mut folder = self.info.take().expect("fileinfo");
        let queued = folder.len(source);
        let total = queued.max(1);
        let old_size = folder.physical_size;
        let compressible_size = folder.summary().compressible.physical_size;

        let mut done = 0usize;
        let mut errors = 0usize;
        let mut in_flight = 0usize;
        let mut paused = false;
        let mut stopped = false;
        let mut last_name = String::new();
        let mut last_update = Instant::now() - Duration::from_secs(1);
        let mut last_write = Instant::now();
        let max_in_flight = threads * 2;

        let progress = |done: usize| done as f32 / total as f32;

        self.gui.compacting();
        self.gui
            .status(format!("{} with {} threads", verb, threads), Some(0.0));
        log::info(
            op_name,
            &folder.path,
            format!(
                "{} started: {} files, {} threads{}",
                verb,
                queued,
                threads,
                if compress {
                    format!(", {}, ratio threshold {:.2}", cfg.compression, cfg.ratio_threshold)
                } else {
                    String::new()
                }
            ),
        );

        loop {
            // Keep the workers fed.
            while !paused && !stopped && in_flight < max_in_flight {
                match folder.pop(source) {
                    Some(fi) => {
                        last_name = fi.path.display().to_string();
                        let path = folder.path.join(&fi.path);
                        if job_tx.send(Job { path, info: fi }).is_err() {
                            stopped = true;
                            break;
                        }
                        in_flight += 1;
                    }
                    None => break,
                }
            }

            if in_flight == 0 && (stopped || !paused) {
                break;
            }

            if in_flight == 0 && paused {
                // Nothing running: block until resumed or stopped.
                self.gui.status("Paused", Some(progress(done)));
                self.gui.summary(folder.summary());
                match self.msg.recv() {
                    Ok(GuiRequest::Resume) => {
                        paused = false;
                        self.gui.resumed();
                        self.gui.status(verb, Some(progress(done)));
                    }
                    Ok(GuiRequest::Stop) | Err(_) => stopped = true,
                    Ok(_) => (),
                }
                continue;
            }

            // Collect results.
            let mut batch = Vec::new();
            match res_rx.recv_timeout(Duration::from_millis(25)) {
                Ok(r) => {
                    batch.push(r);
                    while let Ok(r) = res_rx.try_recv() {
                        batch.push(r);
                    }
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => {
                    // All workers gone; nothing more will arrive.
                    in_flight = 0;
                    stopped = true;
                }
            }

            for JobResult {
                path,
                mut info,
                result,
            } in batch
            {
                in_flight = in_flight.saturating_sub(1);
                done += 1;

                let incompressible = |folder: &mut FolderInfo, info: FileInfo, reason: Reason| {
                    pathdb().write().unwrap().insert(&path, reason);
                    folder.skip(SkipReason::Incompressible(reason), info);
                };

                match result {
                    Ok(Outcome::Compressed) => {
                        info.physical_size = path.size_on_disk().unwrap_or(info.physical_size);

                        // Irritatingly Windows can return success when it fails.
                        if info.physical_size >= info.logical_size {
                            incompressible(&mut folder, info, Reason::NoGain);
                        } else {
                            folder.push(FileKind::Compressed, info);
                        }
                    }
                    Ok(Outcome::Estimate(_)) => {
                        incompressible(&mut folder, info, Reason::Estimate);
                    }
                    Ok(Outcome::NotBeneficial) => {
                        incompressible(&mut folder, info, Reason::NotBeneficial);
                    }
                    Ok(Outcome::Decompressed) => {
                        info.physical_size = info.logical_size;
                        folder.push(FileKind::Compressible, info);
                    }
                    Err(ref err) if is_cloud_only(err) => {
                        log::warning(op_name, &path, "Online-only cloud file, skipped (not downloaded)");
                        folder.skip(SkipReason::Cloud, info);
                    }
                    Err(err) => {
                        errors += 1;
                        log::error(op_name, &path, &err);
                        self.gui.status(
                            format!("Error: {}, {}", err, info.path.display()),
                            Some(progress(done)),
                        );
                        last_update = Instant::now();
                        folder.skip(SkipReason::Error, info);
                    }
                }
            }

            if compress && last_write.elapsed() > Duration::from_secs(60) {
                let _ = pathdb().write().unwrap().save();
                last_write = Instant::now();
            }

            // Handle GUI requests.
            loop {
                match self.msg.try_recv() {
                    Ok(GuiRequest::Pause) if !paused => {
                        paused = true;
                        self.gui.paused();
                        self.gui.status(
                            format!("Pausing after {} running file(s)", in_flight),
                            Some(progress(done)),
                        );
                        last_update = Instant::now();
                    }
                    Ok(GuiRequest::Resume) if paused => {
                        paused = false;
                        self.gui.resumed();
                    }
                    Ok(GuiRequest::Stop) if !stopped => {
                        stopped = true;
                        self.gui.status(
                            format!("Stopping after {} running file(s)", in_flight),
                            Some(progress(done)),
                        );
                        last_update = Instant::now();
                    }
                    Ok(_) => (),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        stopped = true;
                        break;
                    }
                }
            }

            if !paused && !stopped && last_update.elapsed() > Duration::from_millis(100) {
                self.gui.status(
                    format!(
                        "{} [{}/{}, {} threads]: {}",
                        verb, done, total, threads, last_name
                    ),
                    Some(progress(done)),
                );
                self.gui.summary(folder.summary());
                last_update = Instant::now();
            }
        }

        drop(job_tx);
        pool.join();
        // Anything left in the results channel after stopping (shouldn't be).
        while let Ok(JobResult { info, .. }) = res_rx.try_recv() {
            folder.skip(SkipReason::Error, info);
        }

        if compress {
            let _ = pathdb().write().unwrap().save();
        }

        let new_size = folder.physical_size;
        let errors = if errors > 0 {
            format!(", {} errors", errors)
        } else {
            String::new()
        };

        let msg = if compress {
            format!(
                "Compacted {} in {} files, saving {} in {:.2?}{}",
                format_size(compressible_size, decimal),
                done,
                format_size(old_size.saturating_sub(new_size), decimal),
                start.elapsed(),
                errors
            )
        } else {
            format!(
                "Expanded {} files wasting {} in {:.2?}{}",
                done,
                format_size(new_size.saturating_sub(old_size), decimal),
                start.elapsed(),
                errors
            )
        };

        log::info(op_name, &folder.path, &msg);
        self.gui.status(msg, Some(progress(done)));
        self.gui.summary(folder.summary());
        self.gui.scanned();

        self.info = Some(folder);
    }
}
