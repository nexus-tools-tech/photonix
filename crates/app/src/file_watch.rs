//! Event-driven debounce for file watcher (no 50ms busy poll).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};

const DEBOUNCE_MS: u64 = 400;

#[derive(Debug, Clone)]
pub enum FileWatchEvent {
    FileChanged(PathBuf),
    WorkspaceChanged(PathBuf),
}

#[derive(Clone)]
pub struct FileWatchHandle {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    watched_file: Arc<Mutex<Option<PathBuf>>>,
    watched_workspace: Arc<Mutex<Option<PathBuf>>>,
}

impl FileWatchHandle {
    pub fn update_watch(&self, file: Option<PathBuf>, workspace: Option<PathBuf>) {
        if let Ok(mut watcher) = self.watcher.lock() {
            *self.watched_file.lock().unwrap() = file.clone();
            *self.watched_workspace.lock().unwrap() = workspace.clone();
            if let Err(err) = watcher.unwatch(Path::new(".")) {
                photonix_logging::px_debug!(
                    target: "fs",
                    op = "file.watch",
                    phase = "skip",
                    error = %err,
                    "file watch unwatch failed"
                );
            }
            if let Some(root) = workspace {
                if let Err(err) = watcher.watch(&root, RecursiveMode::Recursive) {
                    photonix_logging::px_error!(
                        target: "fs",
                        op = "file.watch",
                        phase = "fail",
                        error = %err,
                        path = %root.display(),
                        "workspace watch failed"
                    );
                } else {
                    photonix_logging::px_debug!(
                        target: "fs",
                        op = "file.watch",
                        phase = "ok",
                        path = %root.display(),
                        kind = "workspace",
                        "watch attached"
                    );
                }
            } else if let Some(ref f) = file {
                if let Some(parent) = f.parent() {
                    if let Err(err) = watcher.watch(parent, RecursiveMode::NonRecursive) {
                        photonix_logging::px_error!(
                            target: "fs",
                            op = "file.watch",
                            phase = "fail",
                            error = %err,
                            path = %parent.display(),
                            "file parent watch failed"
                        );
                    } else {
                        photonix_logging::px_debug!(
                            target: "fs",
                            op = "file.watch",
                            phase = "ok",
                            path = %parent.display(),
                            kind = "file_parent",
                            "watch attached"
                        );
                    }
                }
            }
        }
    }
}

pub fn start_file_watch() -> anyhow::Result<(FileWatchHandle, Receiver<FileWatchEvent>)> {
    let (out_tx, out_rx) = mpsc::channel();
    let (debounce_tx, debounce_rx) = mpsc::channel();
    let watched_file = Arc::new(Mutex::new(None::<PathBuf>));
    let watched_workspace = Arc::new(Mutex::new(None::<PathBuf>));

    thread::spawn(move || {
        let _guard = crate::async_util::enter_log_scope(photonix_logging::LogScope {
            workspace_id: None,
            doc_id: None,
        });
        let debounce = Duration::from_millis(DEBOUNCE_MS);
        let mut pending_path: Option<PathBuf> = None;
        let mut pending_workspace = false;
        let mut deadline: Option<Instant> = None;
        loop {
            let wait = deadline
                .map(|d| d.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_secs(3600));
            match debounce_rx.recv_timeout(wait) {
                Ok((path, is_workspace)) => {
                    pending_path = Some(path);
                    pending_workspace = is_workspace;
                    deadline = Some(Instant::now() + debounce);
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(path) = pending_path.take() {
                        let event = if pending_workspace {
                            FileWatchEvent::WorkspaceChanged(path)
                        } else {
                            FileWatchEvent::FileChanged(path)
                        };
                        let _ = out_tx.send(event);
                        pending_workspace = false;
                    }
                    deadline = None;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    let watched_file_evt = watched_file.clone();
    let watched_workspace_evt = watched_workspace.clone();
    let watcher = RecommendedWatcher::new(
        move |res: Result<Event, notify::Error>| match res {
            Err(err) => {
                photonix_logging::px_error!(
                    target: "fs",
                    op = "file.watch",
                    phase = "fail",
                    error = %err,
                    "notify event error"
                );
            }
            Ok(event) => {
                for path in event.paths {
                    let file_match = watched_file_evt
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|f| f == &path);
                    let workspace_match = watched_workspace_evt
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|root| path.starts_with(root));
                    if !file_match && !workspace_match {
                        continue;
                    }
                    let is_workspace = workspace_match && !file_match;
                    let _ = debounce_tx.send((path, is_workspace));
                }
            }
        },
        Config::default(),
    )?;

    let handle = FileWatchHandle {
        watcher: Arc::new(Mutex::new(watcher)),
        watched_file,
        watched_workspace,
    };
    Ok((handle, out_rx))
}
