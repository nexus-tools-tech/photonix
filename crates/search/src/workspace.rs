use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use photonix_workspace::{walk_workspace_roots, IgnoreMatcher, Workspace};

use crate::buffer::find_all_line_matches;
use crate::options::{SearchMode, SearchOptions, WorkspaceFileScope};
use crate::session::{FileMatchGroup, MatchSource, SearchProgress, SearchSession};

pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
pub const DEFAULT_MAX_MATCHES: usize = 10_000;
const DISK_SEARCH_CHUNK_BYTES: usize = 256 * 1024;
/// Skip individual lines larger than this during streaming scan (avoid OOM).
const MAX_STREAM_LINE_BYTES: usize = 256 * 1024;

pub fn parse_glob_list(raw: &str) -> Vec<String> {
    raw.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn path_matches_globs(relative: &str, include: &[String], exclude: &[String]) -> bool {
    let included = if include.is_empty() {
        true
    } else {
        include.iter().any(|pat| glob_match(pat, relative))
    };
    if !included {
        return false;
    }
    !exclude.iter().any(|pat| glob_match(pat, relative))
}

fn glob_match(pat: &str, path: &str) -> bool {
    let pat = pat.trim();
    if pat == "*" {
        return true;
    }
    if let Some(rest) = pat.strip_prefix("*.") {
        return path.ends_with(&format!(".{rest}")) || path == rest;
    }
    if pat.ends_with("/**") {
        let prefix = pat.trim_end_matches("/**");
        return path.starts_with(prefix) || path == prefix;
    }
    path == pat || path.ends_with(pat)
}

/// Display path relative to the containing workspace root (supports `extra_roots`).
pub fn workspace_relative_path(workspace: &Workspace, path: &Path) -> String {
    for root in workspace.all_roots() {
        if let Ok(rel) = path.strip_prefix(root) {
            let root_label = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string());
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if rel_str.is_empty() {
                return root_label;
            }
            return format!("{root_label}/{rel_str}");
        }
    }
    path.display().to_string()
}

pub fn collect_workspace_files(
    workspace: &Workspace,
    scope: &WorkspaceFileScope,
    ignore: &IgnoreMatcher,
) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = workspace.all_roots().map(Path::to_path_buf).collect();
    let root_refs: Vec<&Path> = roots.iter().map(|p| p.as_path()).collect();
    let mut files = walk_workspace_roots(&root_refs, ignore);
    if let Some(dir) = &scope.directory {
        files.retain(|p| p.starts_with(dir));
    }
    if !scope.recurse_subdirs {
        if let Some(dir) = &scope.directory {
            files.retain(|p| {
                p.parent()
                    .map(|parent| parent == dir.as_path())
                    .unwrap_or(false)
            });
        }
    }
    let include = if scope.include_globs.is_empty() {
        vec!["*".into()]
    } else {
        scope.include_globs.clone()
    };
    files.retain(|p| {
        workspace.contains(p) && {
            let rel = workspace_relative_path(workspace, p);
            path_matches_globs(&rel, &include, &scope.exclude_globs)
        }
    });
    files
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileSearchOutcome {
    Matches,
    Empty,
    SkippedFile,
}

struct StreamScanStats {
    long_lines_skipped: usize,
}

/// Chunked literal scan for on-disk files larger than [`MAX_FILE_BYTES`].
fn search_large_file_literal_on_disk(
    path: &Path,
    opts: &SearchOptions,
    max_matches: usize,
    stats: &mut StreamScanStats,
) -> Option<Vec<crate::session::LineMatch>> {
    let mut file = File::open(path).ok()?;
    let mut carry = Vec::new();
    let mut read_buf = vec![0u8; DISK_SEARCH_CHUNK_BYTES];
    let mut matches = Vec::new();
    let mut line_no = 0usize;
    let mut truncated = false;

    loop {
        let n = file.read(&mut read_buf).ok()?;
        if n == 0 {
            break;
        }
        carry.extend_from_slice(&read_buf[..n]);
        while let Some(pos) = carry.iter().position(|&b| b == b'\n') {
            let line_bytes = carry.drain(..=pos).collect::<Vec<_>>();
            let line_bytes = &line_bytes[..line_bytes.len().saturating_sub(1)];
            if line_bytes.len() > MAX_STREAM_LINE_BYTES {
                stats.long_lines_skipped += 1;
                line_no += 1;
                continue;
            }
            let line_text = String::from_utf8_lossy(line_bytes);
            push_line_matches(
                &line_text,
                line_no,
                opts,
                &mut matches,
                max_matches,
                &mut truncated,
            );
            if truncated {
                break;
            }
            line_no += 1;
        }
        if truncated {
            break;
        }
    }
    if !truncated && !carry.is_empty() {
        if carry.len() > MAX_STREAM_LINE_BYTES {
            stats.long_lines_skipped += 1;
        } else {
            let line_text = String::from_utf8_lossy(&carry);
            push_line_matches(
                &line_text,
                line_no,
                opts,
                &mut matches,
                max_matches,
                &mut truncated,
            );
        }
    }
    if matches.is_empty() {
        None
    } else {
        Some(matches)
    }
}

fn push_line_matches(
    line_text: &str,
    line_no: usize,
    opts: &SearchOptions,
    out: &mut Vec<crate::session::LineMatch>,
    max_matches: usize,
    truncated: &mut bool,
) {
    let line_matches = find_all_line_matches(line_text, opts, None);
    for mut m in line_matches {
        m.line = line_no;
        out.push(m);
        if out.len() >= max_matches {
            *truncated = true;
            return;
        }
    }
}

fn search_file_on_disk(
    path: &Path,
    opts: &SearchOptions,
    max_matches: usize,
    stats: &mut StreamScanStats,
) -> (FileSearchOutcome, Option<Vec<crate::session::LineMatch>>) {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return (FileSearchOutcome::SkippedFile, None),
    };
    if meta.len() > MAX_FILE_BYTES {
        if opts.mode == SearchMode::Regex {
            return (FileSearchOutcome::SkippedFile, None);
        }
        let matches = search_large_file_literal_on_disk(path, opts, max_matches, stats);
        return (
            if matches.is_some() {
                FileSearchOutcome::Matches
            } else {
                FileSearchOutcome::Empty
            },
            matches,
        );
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return (FileSearchOutcome::SkippedFile, None),
    };
    let matches = find_all_line_matches(&text, opts, None);
    if matches.is_empty() {
        (FileSearchOutcome::Empty, None)
    } else {
        (FileSearchOutcome::Matches, Some(matches))
    }
}

fn load_file_matches(
    path: &Path,
    open_overrides: &HashMap<PathBuf, String>,
    opts: &SearchOptions,
    max_matches: usize,
    stats: &mut StreamScanStats,
) -> (FileSearchOutcome, Option<Vec<crate::session::LineMatch>>) {
    if let Some(text) = open_overrides.get(path) {
        let matches = find_all_line_matches(text, opts, None);
        return if matches.is_empty() {
            (FileSearchOutcome::Empty, None)
        } else {
            (FileSearchOutcome::Matches, Some(matches))
        };
    }
    search_file_on_disk(path, opts, max_matches, stats)
}

fn push_file_matches(
    session: &mut SearchSession,
    workspace: &Workspace,
    path: PathBuf,
    matches: Vec<crate::session::LineMatch>,
    max_matches: usize,
) -> bool {
    if matches.is_empty() {
        return false;
    }
    let display_name = workspace_relative_path(workspace, &path);
    session.groups.push(FileMatchGroup {
        source: MatchSource::Disk(path),
        display_name,
        matches,
    });
    session.summary.match_count = session.groups.iter().map(|g| g.matches.len()).sum();
    if session.summary.match_count >= max_matches {
        session.summary.truncated = true;
        return true;
    }
    false
}

pub fn search_workspace_files(
    workspace: &Workspace,
    opts: &SearchOptions,
    scope: &WorkspaceFileScope,
    session_id: u64,
    cancel: &AtomicBool,
    max_matches: usize,
) -> SearchSession {
    search_workspace_files_with_overrides(
        workspace,
        opts,
        scope,
        session_id,
        cancel,
        max_matches,
        &HashMap::new(),
        None,
    )
}

/// Search workspace files; `open_overrides` supplies in-memory text for dirty open documents.
#[allow(clippy::too_many_arguments)]
pub fn search_workspace_files_with_overrides(
    workspace: &Workspace,
    opts: &SearchOptions,
    scope: &WorkspaceFileScope,
    session_id: u64,
    cancel: &AtomicBool,
    max_matches: usize,
    open_overrides: &HashMap<PathBuf, String>,
    mut progress: Option<&mut SearchProgress>,
) -> SearchSession {
    let started = std::time::Instant::now();
    let ignore = workspace.load_ignore();
    let files = collect_workspace_files(workspace, scope, &ignore);
    let mut session = SearchSession::new(session_id, opts.query.clone(), opts.mode);
    let mut stats = StreamScanStats {
        long_lines_skipped: 0,
    };

    'files: for path in files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        session.summary.files_searched += 1;
        if let Some(p) = progress.as_deref_mut() {
            p.files_searched = session.summary.files_searched;
            p.matches_found = session.summary.match_count;
            p.current_file = Some(path.clone());
        }
        let (outcome, matches) =
            load_file_matches(&path, open_overrides, opts, max_matches, &mut stats);
        match outcome {
            FileSearchOutcome::SkippedFile => {
                session.summary.files_skipped += 1;
            }
            FileSearchOutcome::Empty => {}
            FileSearchOutcome::Matches => {
                if let Some(matches) = matches {
                    if push_file_matches(&mut session, workspace, path, matches, max_matches) {
                        break 'files;
                    }
                }
            }
        }
    }
    session.summary.long_lines_skipped = stats.long_lines_skipped;
    session.recompute_summary();
    tracing::info!(
        target: "search",
        op = "search.workspace",
        phase = "ok",
        files_scanned = session.summary.files_searched,
        files_skipped = session.summary.files_skipped,
        matches = session.summary.match_count,
        elapsed_ms = started.elapsed().as_millis(),
        "workspace search complete"
    );
    session
}

/// Search a single file on disk (or from `open_overrides` for dirty buffers).
pub fn search_single_workspace_file(
    workspace: &Workspace,
    path: &Path,
    opts: &SearchOptions,
    open_overrides: &HashMap<PathBuf, String>,
) -> Option<FileMatchGroup> {
    let mut stats = StreamScanStats {
        long_lines_skipped: 0,
    };
    let (outcome, matches) =
        load_file_matches(path, open_overrides, opts, DEFAULT_MAX_MATCHES, &mut stats);
    if outcome == FileSearchOutcome::SkippedFile || matches.is_none() {
        return None;
    }
    let matches = matches?;
    Some(FileMatchGroup {
        source: MatchSource::Disk(path.to_path_buf()),
        display_name: workspace_relative_path(workspace, path),
        matches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn glob_match_patterns() {
        assert!(glob_match("*.rs", "src/main.rs"));
        assert!(!glob_match("*.rs", "readme.md"));
        assert!(glob_match("*", "anything.txt"));
    }

    #[test]
    fn parse_glob_list_splits() {
        assert_eq!(parse_glob_list("*.rs;*.md"), vec!["*.rs", "*.md"]);
    }

    #[test]
    fn large_file_literal_stream_finds_match() {
        let needle = "UNIQUE_NEEDLE_XYZ";
        let mut file = NamedTempFile::new().unwrap();
        let body = format!("{}\n{needle}\n", "a".repeat(5 * 1024 * 1024));
        file.write_all(body.as_bytes()).unwrap();
        file.flush().unwrap();
        let opts = SearchOptions {
            query: needle.into(),
            replacement: None,
            mode: SearchMode::Normal,
            case_sensitive: false,
            whole_word: false,
            backward: false,
            wrap_around: false,
            in_selection: false,
            regex_dot_matches_newline: false,
        };
        let mut stats = StreamScanStats {
            long_lines_skipped: 0,
        };
        let matches =
            search_large_file_literal_on_disk(file.path(), &opts, 10, &mut stats).unwrap();
        assert_eq!(matches.len(), 1);
        assert!(matches[0].line_text.contains(needle));
    }

    #[test]
    fn large_file_regex_is_skipped() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(&vec![b'a'; (MAX_FILE_BYTES + 1) as usize])
            .unwrap();
        file.flush().unwrap();
        let opts = SearchOptions {
            query: "a+".into(),
            replacement: None,
            mode: SearchMode::Regex,
            case_sensitive: false,
            whole_word: false,
            backward: false,
            wrap_around: false,
            in_selection: false,
            regex_dot_matches_newline: false,
        };
        let mut stats = StreamScanStats {
            long_lines_skipped: 0,
        };
        let (outcome, _) = search_file_on_disk(file.path(), &opts, 10, &mut stats);
        assert_eq!(outcome, FileSearchOutcome::SkippedFile);
    }
}
