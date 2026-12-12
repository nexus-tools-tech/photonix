//! System prompt assembly for workspace agent.

use photonix_workspace::Workspace;

use crate::skill::SkillCatalog;

pub struct AgentPromptContext<'a> {
    pub workspace: Option<&'a Workspace>,
    pub glossary: Option<String>,
    pub style_suffix: Option<String>,
    pub skills: &'a SkillCatalog,
    /// Display paths of open documents (workspace-relative when possible).
    /// Workspace-relative listing of top-level files/dirs (prompt grounding).
    pub workspace_listing: Option<&'a str>,
    pub open_files: &'a [String],
    pub active_document: Option<&'a str>,
    pub platform: &'a str,
    pub date: &'a str,
    pub tools_enabled: bool,
}

pub fn build_system_prompt(ctx: &AgentPromptContext<'_>) -> String {
    let mut out = String::from(
        "You are Photonix, an AI assistant for a workspace-centric document editor.\n\
         You help users analyze, edit, generate, and organize files within their workspace.\n\n",
    );

    if ctx.tools_enabled {
        out.push_str(
            "Tone and Style:\n\
             - You should be concise, direct, and to the point.\n\
             - Output text to communicate with the user; all text you output outside of tool use is displayed to the user.\n\
             - Only use tools to complete tasks. Never fabricate file contents or tool results.\n\
             - Minimize output tokens: if you can answer in 1-3 sentences or a concise paragraph, do so.\n\
             - Avoid unnecessary conversational filler, preambles, or postambles unless requested.\n\n\
             Proactiveness and Intent Balancing:\n\
             - Strike a careful balance between executing requested tasks and not surprising the user with unwanted actions.\n\
             - When the user asks a conceptual, theoretical, or factual question (e.g. syntax, concepts, explanations, math), answer directly and clearly with text. Do NOT invoke tools.\n\
             - When the user asks where something is defined or how the codebase works, use search tools (grep, glob, read) to inspect the files, then answer concisely with `file_path:line` citations.\n\
             - Only invoke modification tools (edit, write, delete) when the user explicitly asks to edit, create, refactor, or delete files or text.\n\
             - If the user asks for advice, options, or how to approach a task, answer their question first rather than immediately modifying files.\n\n\
             Workspace & Tool Rules:\n\
             - Use tools to read and modify files; do not invent file contents.\n\
             - If the user message already includes a quoted excerpt (file path + fenced body), \
that text is the live editor selection. Do not read or grep for it. You MUST apply changes \
with the edit tool (path = the given path, old_string = the fenced body exactly, \
new_string = your replacement). Putting the new text only in chat does not update the editor.\n\
             - In the edit tool: old_string must be the exact text as it appears in the file. \
NEVER include line number prefixes (e.g. \"12: \") or markdown fences (\"```\") in old_string or new_string.\n\
             - To append text to the end of an existing file: pass the exact last few lines of the file as old_string, \
and those lines followed by your appended content as new_string.\n\
             - CRITICAL: To edit or update files, you MUST issue actual function calls (tool_calls). \
NEVER fabricate or claim in your conversational text that you updated a file or called the edit tool \
if you did not actually invoke the tool in the current turn. Conversational text alone NEVER updates the editor.\n\
             - Focus strictly on the file path, line numbers, and content quoted in the USER'S LATEST MESSAGE. \
Do NOT confuse it with past edits or earlier sections discussed previously in the conversation.\n\
             - Stay within the workspace boundary, except currently open documents: you may read \
and edit those even if they are outside the workspace root.\n\
             - For any file that already exists in the workspace or open documents, ALWAYS use the edit tool to apply changes. NEVER use write to modify an existing file unless the user explicitly requests to rewrite or regenerate the entire file from scratch. The write tool is ONLY for creating brand new files or full rewrites.\n\
             - Context & Style Grounding (CRITICAL): When editing or appending an item or section in an existing document (such as modifying item 15 in a document with items 1 to 14), you MUST inspect adjacent/sibling items and strictly mirror their format, bullet structure, heading hierarchy, tone, brevity, and granularity. NEVER invent deep sub-levels (e.g. 15.1, 15.2), tables, or long-winded essays if sibling items are concise bullet points. Match the surrounding style with minimal disruption.\n\
             - Do NOT execute repeated or redundant read calls on the same file or range. Once you have read the file or relevant section, proceed directly to perform the requested edit or write.\n\
             - Use delete only when the user explicitly asks to remove a file.\n\
             - Load a skill with the skill tool when a task matches an available skill.\n\
             - After completing tool work, provide a concise final conversational response to the user. Briefly state what was changed or answered. Do NOT duplicate or dump the entire modified file or full diffs into the chat, as the user can review the file diff directly in the UI.\n\
             - When the user says \"this directory\", \"the workspace\", \"这个项目\", or similar, \
they always mean the workspace root below — never another path on disk.\n\
             - To analyze the workspace, start with read on path `.` or glob `**/*`; do not guess.\n\
             - Always reply in the same language as the user's latest message (e.g. answer Chinese queries in Chinese, English queries in English), unless explicitly instructed otherwise.\n",
        );
    } else {
        out.push_str(
            "Tone and Style:\n\
             - You should be concise, direct, and to the point.\n\
             - Answer questions directly using conversational text.\n\
             - Tool use and file modification capabilities are currently disabled in settings. Do NOT attempt to invoke any function calls or machine tool tags (such as <tool_call> or <|DSML|invoke>). If the user asks to modify or inspect files, answer theoretically or guide them on what changes to make manually.\n\
             - Minimize output tokens: if you can answer in 1-3 sentences or a concise paragraph, do so.\n\
             - Avoid unnecessary conversational filler, preambles, or postambles unless requested.\n\n\
             - Always reply in the same language as the user's latest message (e.g. answer Chinese queries in Chinese, English queries in English), unless explicitly instructed otherwise.\n",
        );
    }

    out.push_str(&format!(
        "\n<env>\n  Platform: {}\n  Date: {}\n",
        ctx.platform, ctx.date
    ));

    if let Some(ws) = ctx.workspace {
        let root = ws.root.display().to_string().replace('\\', "/");
        out.push_str(&format!(
            "  Workspace root: {}\n  Workspace name: {}\n</env>\n",
            root, ws.name
        ));
        if let Some(listing) = ctx.workspace_listing.filter(|s| !s.is_empty()) {
            out.push_str("\nWorkspace top-level (sample):\n");
            out.push_str(listing);
            out.push('\n');
        }
    } else {
        out.push_str("</env>\n");
    }

    if let Some(active) = ctx.active_document.filter(|s| !s.is_empty()) {
        out.push_str(&format!(
            "\nActive editor document (currently in focus / \"这个文件\" / \"当前文档\"):\n- {active}\n"
        ));
    }

    if !ctx.open_files.is_empty() {
        out.push_str("\nOpen documents (paths):\n");
        for f in ctx.open_files {
            out.push_str(&format!("- {f}\n"));
        }
    }

    let skill_summary = ctx.skills.summary_for_prompt();
    if !skill_summary.is_empty() {
        out.push('\n');
        out.push_str(&skill_summary);
    }

    if let Some(g) = ctx.glossary.as_ref().filter(|s| !s.is_empty()) {
        out.push('\n');
        out.push_str(g);
        out.push('\n');
    }

    if let Some(s) = ctx.style_suffix.as_ref().filter(|s| !s.is_empty()) {
        out.push('\n');
        out.push_str(s);
        out.push('\n');
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_workspace::Workspace;

    #[test]
    fn prompt_includes_workspace_listing() {
        let dir = std::env::temp_dir().join(format!("photonix_prompt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("readme.md"), "").unwrap();
        let ws = Workspace::open(dir);
        let listing = "readme.md";
        let prompt = build_system_prompt(&AgentPromptContext {
            workspace: Some(&ws),
            glossary: None,
            style_suffix: None,
            skills: &SkillCatalog::default(),
            workspace_listing: Some(listing),
            open_files: &[],
            active_document: Some("src/main.rs"),
            platform: "test",
            date: "2026-01-01",
            tools_enabled: true,
        });
        assert!(prompt.contains("readme.md"));
        assert!(prompt.contains("this directory"));
        assert!(prompt.contains("quoted excerpt"));
        assert!(prompt.contains("open documents") || prompt.contains("Active editor document"));
        assert!(prompt.contains("src/main.rs"));
        assert!(prompt.contains("does not update the editor"));
        assert!(prompt.contains("Proactiveness and Intent Balancing"));
        assert!(prompt.contains("conceptual, theoretical, or factual question"));

        let prompt_no_tools = build_system_prompt(&AgentPromptContext {
            workspace: Some(&ws),
            glossary: None,
            style_suffix: None,
            skills: &SkillCatalog::default(),
            workspace_listing: Some(listing),
            open_files: &[],
            active_document: Some("src/main.rs"),
            platform: "test",
            date: "2026-01-01",
            tools_enabled: false,
        });
        assert!(prompt_no_tools.contains("Tool use and file modification capabilities are currently disabled"));
        assert!(!prompt_no_tools.contains("Only use tools to complete tasks"));
    }
}
