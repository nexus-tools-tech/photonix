//! Background prefetching for active file and session on startup.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use photonix_core::Buffer;
use crate::session_store::AppSession;

pub struct PrefetchedDoc {
    pub path: PathBuf,
    pub buffer: Buffer,
}

static PREFETCHED_SESSION: OnceLock<Mutex<Option<AppSession>>> = OnceLock::new();
static PREFETCH_TARGET: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static PREFETCH_RESULT: OnceLock<Mutex<Option<PrefetchedDoc>>> = OnceLock::new();
static PREFETCH_MD_BLOCKS: OnceLock<Mutex<Option<(PathBuf, std::sync::Arc<Vec<crate::markdown::MarkdownBlock>>)>>> = OnceLock::new();

/// Prewarm target file read and session deserialization in background at t=0.
pub fn prewarm(cli_args: &[String]) {
    crate::startup_timing::mark_process_start();

    // 1. Check CLI args for a valid file target
    let mut cli_target_path: Option<PathBuf> = None;
    for arg in cli_args {
        let trimmed = arg.trim_matches('"').trim_matches('\'').trim();
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with("photonix://") {
            continue;
        }
        let p = PathBuf::from(trimmed);
        let abs = if p.is_absolute() {
            p
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(p)
        } else {
            p
        };
        if abs.is_file() {
            cli_target_path = Some(abs);
            break;
        }
    }

    // 2. Prewarm session loading and active file prefetch on background thread
    let _ = std::thread::Builder::new()
        .name("photonix-prefetch".into())
        .spawn(move || {
            // Load and cache session first if not done
            let session = prefetch_session();
            let target = cli_target_path.or_else(|| {
                session.as_ref().and_then(|s| {
                    s.tabs.get(s.active).and_then(|t| t.path.clone()).filter(|p| p.is_file())
                })
            });

            if let Some(path) = target {
                let _ = PREFETCH_TARGET.get_or_init(|| Mutex::new(Some(path.clone())));
                prefetch_file(&path);
            }
        });
}

fn prefetch_session() -> Option<AppSession> {
    let dir = photonix_settings::user_config_dir()?;
    let path = dir.join("app_session.json");
    if !path.exists() {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let session = serde_json::from_slice::<AppSession>(&bytes).ok()?;
    let _ = PREFETCHED_SESSION.get_or_init(|| Mutex::new(None));
    if let Some(lock) = PREFETCHED_SESSION.get() {
        *lock.lock().unwrap() = Some(session.clone());
    }
    Some(session)
}

fn prefetch_file(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else { return };
    let is_md = path.extension().map_or(false, |ext| {
        ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
    });

    if meta.len() <= 2 * 1024 * 1024 {
        if let Ok(buffer) = crate::fs_io::load_file(path) {
            if is_md {
                let text = buffer.materialize_text();
                let blocks = std::sync::Arc::new(crate::markdown::parse_markdown_blocks(&text));
                let _ = PREFETCH_MD_BLOCKS.get_or_init(|| Mutex::new(None));
                if let Some(lock) = PREFETCH_MD_BLOCKS.get() {
                    *lock.lock().unwrap() = Some((path.to_path_buf(), blocks));
                }
            }
            let _ = PREFETCH_RESULT.get_or_init(|| Mutex::new(None));
            if let Some(lock) = PREFETCH_RESULT.get() {
                *lock.lock().unwrap() = Some(PrefetchedDoc {
                    path: path.to_path_buf(),
                    buffer,
                });
            }
        }
    } else {
        // For large files (>2MB), read the head 64KB for instant first-screen preview
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open(path) {
            let mut buf = vec![0u8; 64 * 1024];
            if let Ok(n) = f.read(&mut buf) {
                buf.truncate(n);
                if is_md {
                    let text = String::from_utf8_lossy(&buf);
                    let blocks = std::sync::Arc::new(crate::markdown::parse_markdown_blocks(&text));
                    let _ = PREFETCH_MD_BLOCKS.get_or_init(|| Mutex::new(None));
                    if let Some(lock) = PREFETCH_MD_BLOCKS.get() {
                        *lock.lock().unwrap() = Some((path.to_path_buf(), blocks));
                    }
                }
            }
        }
    }
}

/// Retrieve the prefetched AppSession if available.
pub fn take_prefetched_session() -> Option<AppSession> {
    if let Some(lock) = PREFETCHED_SESSION.get() {
        if let Ok(mut guard) = lock.lock() {
            return guard.take();
        }
    }
    None
}

/// Retrieve the prefetched buffer if matching path was already loaded.
pub fn take_prefetched_doc(path: &Path) -> Option<Buffer> {
    if let Some(lock) = PREFETCH_RESULT.get() {
        let mut guard = lock.lock().unwrap();
        if let Some(doc) = guard.take() {
            if doc.path == path {
                return Some(doc.buffer);
            }
            *guard = Some(doc);
        }
    }
    None
}

/// Retrieve the prefetched markdown blocks if matching path was parsed.
pub fn take_prefetched_md_blocks(path: &Path) -> Option<std::sync::Arc<Vec<crate::markdown::MarkdownBlock>>> {
    if let Some(lock) = PREFETCH_MD_BLOCKS.get() {
        let mut guard = lock.lock().unwrap();
        if let Some((p, blocks)) = guard.take() {
            if p == path {
                return Some(blocks);
            }
            *guard = Some((p, blocks));
        }
    }
    None
}
