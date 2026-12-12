//! Workspace context helpers for chat and agent prompts.

use std::path::Path;

use photonix_i18n::current_locale;

fn display_path_for_prompt(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Top-level entries under the workspace root (for prompt grounding).
pub fn top_level_listing(root: &Path, max_entries: usize) -> String {
    let Ok(read) = std::fs::read_dir(root) else {
        return String::new();
    };
    let mut names: Vec<String> = read
        .filter_map(|e| e.ok())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                format!("{name}/")
            } else {
                name
            }
        })
        .collect();
    names.sort();
    if names.len() > max_entries {
        names.truncate(max_entries);
        names.push("… (+ more; use read/glob tools)".to_string());
    }
    names.join("\n")
}

/// User phrasing that refers to the open workspace directory (not arbitrary paths).
pub fn is_workspace_scope_request(text: &str) -> bool {
    let lower = text.to_lowercase();
    const MARKERS: &[&str] = &[
        // zh-CN
        "这个目录",
        "此目录",
        "本目录",
        "当前目录",
        "这个文件夹",
        "此文件夹",
        "工作区",
        "这个项目",
        "该目录",
        "分析目录",
        "分析这个目录",
        "分析这个文件夹",
        "分析这个项目",
        // zh-TW
        "這個目錄",
        "此目錄",
        "本目錄",
        "當前目錄",
        "這個資料夾",
        "此資料夾",
        "工作區",
        "這個專案",
        "該目錄",
        "分析目錄",
        "分析這個目錄",
        "分析這個資料夾",
        "分析這個專案",
        // en
        "analyze this directory",
        "analyze the directory",
        "analyze this folder",
        "this directory",
        "this workspace",
        "the workspace",
        "workspace root",
        "project structure",
        // es
        "este directorio",
        "esta carpeta",
        "el workspace",
        "este espacio de trabajo",
        "analiza este directorio",
        // fr
        "ce répertoire",
        "ce dossier",
        "cet espace de travail",
        "analyser ce répertoire",
        // de
        "dieses verzeichnis",
        "dieser ordner",
        "dieser arbeitsbereich",
        "dieses workspace",
        // ja
        "このディレクトリ",
        "このフォルダ",
        "ワークスペース",
        "このワークスペース",
        // ko
        "이 디렉터리",
        "이 폴더",
        "작업 영역",
        "이 작업 영역",
        // pt-BR
        "este diretório",
        "esta pasta",
        "este workspace",
        "este espaço de trabalho",
        // ru
        "эта директория",
        "эта папка",
        "это рабочее пространство",
        "этот workspace",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

/// True when the user is talking about the open document / article, not the folder.
pub fn user_refers_to_open_document(text: &str) -> bool {
    let lower = text.to_lowercase();
    const MARKERS: &[&str] = &[
        "这篇文章",
        "这篇文",
        "此文章",
        "这文档",
        "这份文档",
        "当前文档",
        "当前文件",
        "这个文件",
        "打开的文件",
        "选区",
        "这段文字",
        "全文",
        "this article",
        "this document",
        "this file",
        "the article",
        "the document",
        "current file",
        "the selection",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

/// Append explicit workspace grounding when the user refers to "this directory",
/// or active document grounding when the user refers to "this file" / "当前文档".
pub fn enrich_user_message_for_agent(
    text: &str,
    root: &Path,
    active_doc: Option<&str>,
) -> String {
    let mut enriched = text.to_string();
    if is_workspace_scope_request(text) {
        enriched = format!(
            "{enriched}\n\n\
             (Context: \"this directory\" / \"the workspace\" means the open workspace root: `{}`. \
             Use read with path `.` or list the workspace root — do not analyze other paths.)",
            display_path_for_prompt(root)
        );
    }
    if user_refers_to_open_document(text) {
        if let Some(doc) = active_doc.filter(|s| !s.is_empty()) {
            enriched = format!(
                "{enriched}\n\n\
                 (Context: \"这个文件\" / \"当前文档\" / \"this file\" refers to the active document in editor: `{}`. Read or edit this file.)",
                doc
            );
        }
    }
    enriched
}

/// Append explicit workspace grounding when the user refers to "this directory".
#[allow(dead_code)]
pub fn enrich_user_message_for_workspace(text: &str, root: &Path) -> String {
    enrich_user_message_for_agent(text, root, None)
}

/// System-prompt block for Consult chat when a workspace is open.
#[allow(dead_code)]
pub fn consult_workspace_block(root: &Path) -> String {
    let listing = top_level_listing(root, 40);
    let mut block = format!(
        "<workspace>\nRoot: {}\n\
         When the user says \"this directory\", \"the workspace\", or similar, they mean this root — not other paths.\n",
        display_path_for_prompt(root)
    );
    if !listing.is_empty() {
        block.push_str("Top-level entries:\n");
        block.push_str(&listing);
        block.push('\n');
    }
    block.push_str("</workspace>");
    block
}

/// Unified AI response language policy instruction for chat and agent prompts.
pub fn ai_response_language_policy() -> String {
    photonix_settings::with_user_settings(ai_response_language_policy_for)
}

pub fn ai_response_language_policy_for(user: &photonix_settings::UserSettings) -> String {
    let locale = current_locale();
    match user.ai.response_language.trim().to_ascii_lowercase().as_str() {
        "ui" => format!(
            "<language_policy>\n\
             - Always reply in the user's UI language: {} ({}), regardless of the language used in the prompt or document, unless explicitly requested otherwise.\n\
             </language_policy>",
            locale.native_name(),
            locale.tag()
        ),
        "zh" | "zh-cn" | "chinese" => String::from(
            "<language_policy>\n\
             - Always reply in Simplified Chinese (简体中文), regardless of the language used in the prompt or document, unless explicitly requested otherwise.\n\
             </language_policy>",
        ),
        "en" | "english" => String::from(
            "<language_policy>\n\
             - Always reply in English, regardless of the language used in the prompt or document, unless explicitly requested otherwise.\n\
             </language_policy>",
        ),
        _ => format!(
            "<language_policy>\n\
             - Rule 1 (User Query Language First): Always reply in the exact language used by the user in their latest prompt/message (e.g. if the user writes in Chinese, answer in Chinese; if in English, answer in English), regardless of the UI language, system prompt language, or attached document contents.\n\
             - Rule 2 (Explicit Instruction Highest): If the user explicitly asks to reply in a specific language (e.g. '请用英文回答' or 'reply in French'), strictly obey that request.\n\
             - Rule 3 (Ambiguous / Fallback): If the user prompt language is ambiguous or purely code/symbols, default to the user's UI language: {} ({}).\n\
             </language_policy>",
            locale.native_name(),
            locale.tag()
        ),
    }
}

/// UI locale hint for agent system prompts (reply in user's UI language unless asked otherwise).
pub fn agent_ui_locale_hint() -> String {
    ai_response_language_policy()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn detects_workspace_scope_phrases() {
        assert!(is_workspace_scope_request("请分析这个目录"));
        assert!(is_workspace_scope_request("analyze this directory"));
        assert!(is_workspace_scope_request("analiza este directorio"));
        assert!(is_workspace_scope_request("このディレクトリを分析"));
        assert!(!is_workspace_scope_request("fix typo in readme"));
        assert!(
            !is_workspace_scope_request("分析这篇文章"),
            "article analysis must stay in consult, not agent-directory mode"
        );
        assert!(!is_workspace_scope_request("hello"));
        assert!(is_workspace_scope_request("分析这个目录"));
        assert!(is_workspace_scope_request("分析这个文件夹"));
        assert!(user_refers_to_open_document("分析这篇文章"));
        assert!(!user_refers_to_open_document("hello"));
    }

    #[test]
    fn top_level_listing_includes_files() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        let listing = top_level_listing(dir.path(), 10);
        assert!(listing.contains("a.md"));
        assert!(listing.contains("src/"));
    }

    #[test]
    fn enrich_adds_workspace_root_hint() {
        let dir = tempdir().unwrap();
        let msg = enrich_user_message_for_workspace("分析这个目录", dir.path());
        let path_hint = dir.path().to_string_lossy().replace('\\', "/");
        assert!(msg.contains(&path_hint) || msg.contains(dir.path().to_string_lossy().as_ref()));
    }
}
