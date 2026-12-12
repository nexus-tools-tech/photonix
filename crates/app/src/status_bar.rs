//! Status bar text aggregation (three-zone layout).

use photonix_core::BufferMeta;
use photonix_i18n::{t, translate};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
pub struct StatusBarInfo {
    pub line: usize,
    pub col: usize,
    pub encoding: String,
    pub eol: String,
    pub language: String,
    pub modified: bool,
    pub center_message: String,
    pub ai_status: String,
    pub crumbs: Vec<String>,
    pub doc_len: usize,
    pub line_count: usize,
    pub curr_pos: usize,
    pub sel_chars: usize,
    pub sel_lines: usize,
    pub typing_mode: String,
}

impl Default for StatusBarInfo {
    fn default() -> Self {
        Self {
            line: 1,
            col: 1,
            encoding: "UTF-8".into(),
            eol: "Windows (CR LF)".into(),
            language: "Normal text file".into(),
            modified: false,
            center_message: String::new(),
            ai_status: String::new(),
            crumbs: Vec::new(),
            doc_len: 0,
            line_count: 1,
            curr_pos: 1,
            sel_chars: 0,
            sel_lines: 0,
            typing_mode: "INS".into(),
        }
    }
}

pub fn commafy_int(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + (len.saturating_sub(1) / 3));
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn format_status_doc_size(doc_len: usize, line_count: usize) -> String {
    let len_str = commafy_int(doc_len);
    let lines_str = commafy_int(line_count);
    translate(
        "status.length_lines",
        &[("len", &len_str), ("lines", &lines_str)],
    )
    .unwrap_or_else(|_| format!("{len_str} | {lines_str}"))
}

pub fn format_status_cur_pos(
    line: usize,
    col: usize,
    curr_pos: usize,
    sel_chars: usize,
    sel_lines: usize,
) -> String {
    let _ = curr_pos;
    let ln_str = commafy_int(line);
    let col_str = commafy_int(col);
    let pos_text = translate("status.cur_pos", &[("line", &ln_str), ("col", &col_str)])
        .unwrap_or_else(|_| format!("Ln: {ln_str}    Col: {col_str}"));
    if sel_chars > 0 {
        let chars_str = commafy_int(sel_chars);
        let lines_str = commafy_int(sel_lines);
        let sel_text = translate(
            "status.sel_count",
            &[("chars", &chars_str), ("lines", &lines_str)],
        )
        .unwrap_or_else(|_| format!("{chars_str} selected"));
        format!("{pos_text} ({sel_text})")
    } else {
        pos_text
    }
}

pub fn status_bar_eol_label(eol: photonix_core::Eol) -> &'static str {
    match eol {
        photonix_core::Eol::Lf => "LF",
        photonix_core::Eol::CrLf => "CRLF",
    }
}

pub fn status_bar_language_label(meta: &BufferMeta) -> String {
    if let Some(name) = &meta.custom_language {
        return name.clone();
    }
    match meta.language {
        photonix_core::LanguageHint::Plain => t("buffer.language.plain"),
        other => buffer_language_label(other),
    }
}

pub fn format_status_line_col(info: &StatusBarInfo) -> String {
    translate(
        "status.line_col",
        &[
            ("line", &info.line.to_string()),
            ("col", &info.col.to_string()),
        ],
    )
    .unwrap_or_default()
}

/// Idle editor status that should not occupy the status-bar center.
pub fn is_idle_editor_status(msg: &str) -> bool {
    msg.is_empty()
        || msg == t("status.ready")
        || msg == t("status.ghost_on")
        || msg == t("status.ghost_off")
}

pub fn editor_status_for_bar(status: &str, needs_ai_preview: bool) -> String {
    if needs_ai_preview {
        return status.to_string();
    }
    if is_idle_editor_status(status) {
        String::new()
    } else {
        status.to_string()
    }
}

pub fn format_status_left(info: &StatusBarInfo) -> String {
    // Cache fingerprint only — UI renders crumbs, line/col, and a dirty dot.
    let mut parts = vec![info.crumbs.join("/"), format_status_line_col(info)];
    if info.modified {
        parts.push(t("status.modified"));
    }
    parts.join("\u{1f}")
}

/// Full file path for the status bar. One segment so the bar can ellipsize
/// as a single nowrap string instead of wrapping CJK chips.
pub fn breadcrumb_segments(_roots: &[PathBuf], path: Option<&Path>) -> Vec<String> {
    let Some(path) = path else {
        return Vec::new();
    };
    vec![path.display().to_string()]
}

pub fn format_status_center(info: &StatusBarInfo) -> String {
    // Cache fingerprint only — UI renders AI + message as separate chips.
    if !info.ai_status.is_empty() {
        if info.center_message.is_empty() {
            return info.ai_status.clone();
        }
        return format!("{}\u{1f}{}", info.ai_status, info.center_message);
    }
    info.center_message.clone()
}

pub fn format_status_right(info: &StatusBarInfo, theme: &str, locale: &str) -> String {
    [
        info.encoding.clone(),
        info.eol.clone(),
        info.language.clone(),
        theme.to_string(),
        locale.to_string(),
    ]
    .join(" · ")
}

pub fn eol_label(eol: photonix_core::Eol) -> &'static str {
    match eol {
        photonix_core::Eol::Lf => "LF",
        photonix_core::Eol::CrLf => "CRLF",
    }
}

pub fn language_label(meta: &BufferMeta) -> String {
    if let Some(name) = &meta.custom_language {
        return name.clone();
    }
    buffer_language_label(meta.language)
}

pub fn buffer_language_label(lang: photonix_core::LanguageHint) -> String {
    use photonix_core::LanguageHint;
    let key = match lang {
        LanguageHint::Plain => "buffer.language.plain",
        LanguageHint::Markdown => "buffer.language.markdown",
        LanguageHint::Rust => "buffer.language.rust",
        LanguageHint::JavaScript => "buffer.language.javascript",
        LanguageHint::TypeScript => "buffer.language.typescript",
        LanguageHint::Python => "buffer.language.python",
        LanguageHint::Go => "buffer.language.go",
        LanguageHint::Json => "buffer.language.json",
        LanguageHint::Yaml => "buffer.language.yaml",
        LanguageHint::Toml => "buffer.language.toml",
        LanguageHint::Html => "buffer.language.html",
        LanguageHint::Css => "buffer.language.css",
        LanguageHint::Shell => "buffer.language.shell",
        LanguageHint::Sql => "buffer.language.sql",
        LanguageHint::Srt => "buffer.language.srt",
        LanguageHint::C => "buffer.language.c",
        LanguageHint::Cpp => "buffer.language.cpp",
        LanguageHint::Java => "buffer.language.java",
        LanguageHint::CSharp => "buffer.language.csharp",
        LanguageHint::Ruby => "buffer.language.ruby",
        LanguageHint::Php => "buffer.language.php",
        LanguageHint::Custom => "buffer.language.custom",
    };
    t(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_includes_modified() {
        let info = StatusBarInfo {
            line: 1,
            col: 1,
            encoding: "UTF-8".into(),
            eol: "LF".into(),
            language: "Plain".into(),
            modified: true,
            center_message: String::new(),
            ai_status: String::new(),
            crumbs: vec!["src".into(), "lib.rs".into()],
            ..Default::default()
        };
        assert!(format_status_left(&info).contains(&t("status.modified")));
        assert!(format_status_left(&info).contains("src/lib.rs"));
        assert!(!format_status_line_col(&info).contains(&t("status.modified")));
        assert!(!format_status_line_col(&info).contains('·'));
    }

    #[test]
    fn breadcrumb_uses_full_display_path() {
        let root = PathBuf::from("/ws");
        let path = PathBuf::from("/ws/src/app/foo.rs");
        let segs = breadcrumb_segments(&[root], Some(&path));
        assert_eq!(segs, vec![path.display().to_string()]);
    }

    #[test]
    fn breadcrumb_outside_workspace_is_still_full_path() {
        let path = PathBuf::from("/Users/Administrator/Desktop/test0001.txt");
        let segs = breadcrumb_segments(&[], Some(&path));
        assert_eq!(segs, vec![path.display().to_string()]);
        assert!(segs[0].contains("Administrator"));
        assert!(segs[0].contains("test0001.txt"));
    }

    #[test]
    fn test_commafy_int() {
        assert_eq!(commafy_int(0), "0");
        assert_eq!(commafy_int(999), "999");
        assert_eq!(commafy_int(1000), "1,000");
        assert_eq!(commafy_int(125411), "125,411");
        assert_eq!(commafy_int(2468), "2,468");
    }

    #[test]
    fn test_notepad_plus_plus_status_format() {
        let doc_size = format_status_doc_size(125411, 2468);
        assert!(doc_size.contains("125,411"));
        assert!(doc_size.contains("2,468"));

        let cur_pos_sel = format_status_cur_pos(308, 1, 308, 73, 1);
        assert!(cur_pos_sel.contains("308"));
        assert!(cur_pos_sel.contains("73"));

        let cur_pos_empty = format_status_cur_pos(1, 1, 1, 0, 0);
        assert!(cur_pos_empty.contains("1"));

        assert_eq!(status_bar_eol_label(photonix_core::Eol::CrLf), "CRLF");
        assert_eq!(status_bar_eol_label(photonix_core::Eol::Lf), "LF");
    }
}
