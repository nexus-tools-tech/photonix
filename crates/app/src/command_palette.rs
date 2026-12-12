//! Command palette registry and fuzzy filter.

use std::sync::OnceLock;

use crate::icons::{icon_for_action, IconName};
use parking_lot::RwLock;
use photonix_i18n::{format_shortcut, t};

#[derive(Clone)]
pub struct CommandEntry {
    pub id: &'static str,
    pub title_key: &'static str,
    pub shortcut: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRef {
    Static(usize),
    Dynamic(usize),
}

#[derive(Clone, Debug)]
pub struct DynamicCommand {
    pub id: String,
    pub title: String,
}

static REGISTRY: OnceLock<Vec<CommandEntry>> = OnceLock::new();
static DYNAMIC: OnceLock<RwLock<Vec<DynamicCommand>>> = OnceLock::new();

pub fn registry() -> &'static [CommandEntry] {
    REGISTRY.get_or_init(|| {
        let mut entries = vec![
            CommandEntry {
                id: "file.new",
                title_key: "command.file.new",
                shortcut: "Ctrl+N",
            },
            CommandEntry {
                id: "file.open",
                title_key: "command.file.open",
                shortcut: "Ctrl+O",
            },
            CommandEntry {
                id: "file.open_folder",
                title_key: "command.file.open_folder",
                shortcut: "Ctrl+Shift+O",
            },
            CommandEntry {
                id: "file.save",
                title_key: "command.file.save",
                shortcut: "Ctrl+S",
            },
            CommandEntry {
                id: "file.save_all",
                title_key: "command.file.save_all",
                shortcut: "Ctrl+Alt+S",
            },
            CommandEntry {
                id: "find.toggle",
                title_key: "command.find.toggle",
                shortcut: "Ctrl+F",
            },
            CommandEntry {
                id: "find.replace",
                title_key: "search.tab.replace",
                shortcut: "Ctrl+H",
            },
            CommandEntry {
                id: "find.project",
                title_key: "search.tab.project",
                shortcut: "",
            },
            CommandEntry {
                id: "find.mark",
                title_key: "search.tab.mark",
                shortcut: "",
            },
            CommandEntry {
                id: "goto.line",
                title_key: "command.goto_line",
                shortcut: "Ctrl+G",
            },
            CommandEntry {
                id: "line.raise_length_limit",
                title_key: "command.raise_line_limit",
                shortcut: "",
            },
            CommandEntry {
                id: "theme.toggle",
                title_key: "action.toggle_theme",
                shortcut: "Ctrl+Shift+T",
            },
            CommandEntry {
                id: "locale.toggle",
                title_key: "command.locale.pick",
                shortcut: "Ctrl+L",
            },
            CommandEntry {
                id: "ai.rewrite",
                title_key: "action.ai_rewrite",
                shortcut: "Ctrl+Shift+A",
            },
            CommandEntry {
                id: "ai.document.summarize",
                title_key: "command.ai.summarize",
                shortcut: "",
            },
            CommandEntry {
                id: "ai.document.translate",
                title_key: "command.ai.translate",
                shortcut: "",
            },
            CommandEntry {
                id: "logs.export",
                title_key: "command.logs.export",
                shortcut: "Ctrl+Shift+E",
            },
            CommandEntry {
                id: "check.updates",
                title_key: "command.check_updates",
                shortcut: "",
            },
            CommandEntry {
                id: "about",
                title_key: "menu.about",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.open",
                title_key: "command.settings.open",
                shortcut: "Ctrl+,",
            },
            CommandEntry {
                id: "focus.toggle",
                title_key: "command.focus.toggle",
                shortcut: "F11",
            },
            CommandEntry {
                id: "toggle.preview",
                title_key: "preview.toggle",
                shortcut: "Ctrl+Q V",
            },
            CommandEntry {
                id: "recent.files",
                title_key: "command.recent.files",
                shortcut: "",
            },
            CommandEntry {
                id: "split.toggle",
                title_key: "command.split.toggle",
                shortcut: "Ctrl+Q \\",
            },
            CommandEntry {
                id: "sync_scroll.toggle",
                title_key: "command.sync_scroll",
                shortcut: "",
            },
            CommandEntry {
                id: "work_mode.create",
                title_key: "create.mode",
                shortcut: "",
            },
            CommandEntry {
                id: "work_mode.craft",
                title_key: "craft.mode",
                shortcut: "",
            },
            CommandEntry {
                id: "line.duplicate",
                title_key: "command.line.duplicate",
                shortcut: "Alt+Shift+D",
            },
            CommandEntry {
                id: "line.move_up",
                title_key: "command.line.move_up",
                shortcut: "Alt+Up",
            },
            CommandEntry {
                id: "line.move_down",
                title_key: "command.line.move_down",
                shortcut: "Alt+Down",
            },
            CommandEntry {
                id: "line.merge",
                title_key: "command.line.merge",
                shortcut: "Ctrl+Shift+J",
            },
            CommandEntry {
                id: "line.split",
                title_key: "command.line.split",
                shortcut: "Alt+Enter",
            },
            CommandEntry {
                id: "column.insert",
                title_key: "command.column.insert",
                shortcut: "Ctrl+Alt+I",
            },
            CommandEntry {
                id: "tail.toggle",
                title_key: "command.tail.toggle",
                shortcut: "Ctrl+Alt+T",
            },
            CommandEntry {
                id: "bookmark.copy",
                title_key: "command.bookmark.copy",
                shortcut: "Ctrl+Shift+B",
            },
            CommandEntry {
                id: "bookmark.cut",
                title_key: "command.bookmark.cut",
                shortcut: "Ctrl+Alt+X",
            },
            CommandEntry {
                id: "bookmark.delete",
                title_key: "command.bookmark.delete",
                shortcut: "Ctrl+Alt+D",
            },
            CommandEntry {
                id: "modified.next",
                title_key: "command.modified.next",
                shortcut: "F8",
            },
            CommandEntry {
                id: "modified.prev",
                title_key: "command.modified.prev",
                shortcut: "F7",
            },
            CommandEntry {
                id: "toggle.comment",
                title_key: "command.toggle_comment",
                shortcut: "Ctrl+/",
            },
            CommandEntry {
                id: "select.between_brackets",
                title_key: "command.select_between_brackets",
                shortcut: "Ctrl+Shift+]",
            },
            CommandEntry {
                id: "file.reopen_encoding",
                title_key: "command.file.reopen_encoding",
                shortcut: "Ctrl+Shift+E",
            },
            CommandEntry {
                id: "settings.ai.tone",
                title_key: "settings.ai.tone.edit",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.ai.banned",
                title_key: "settings.ai.banned.edit",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.ai.ghost.toggle",
                title_key: "settings.ai.ghost.toggle",
                shortcut: "Ctrl+Alt+G",
            },
            CommandEntry {
                id: "ghost.trigger",
                title_key: "command.ghost.trigger",
                shortcut: "Ctrl+Space",
            },
            CommandEntry {
                id: "ghost.prompt",
                title_key: "command.ghost.prompt",
                shortcut: "Ctrl+K",
            },
            CommandEntry {
                id: "ghost.accept",
                title_key: "command.ghost.accept",
                shortcut: "Tab",
            },
            CommandEntry {
                id: "ghost.accept_word",
                title_key: "command.ghost.accept_word",
                shortcut: "Alt+]",
            },
            CommandEntry {
                id: "ghost.accept_line",
                title_key: "command.ghost.accept_line",
                shortcut: "Alt+\\",
            },
            CommandEntry {
                id: "settings.glossary",
                title_key: "settings.glossary.edit",
                shortcut: "",
            },
            CommandEntry {
                id: "mark.toggle",
                title_key: "command.mark.toggle",
                shortcut: "Ctrl+Shift+M",
            },
            CommandEntry {
                id: "view.whitespace",
                title_key: "command.view.whitespace",
                shortcut: "",
            },
            CommandEntry {
                id: "view.indent",
                title_key: "command.view.indent",
                shortcut: "",
            },
            CommandEntry {
                id: "macro.record",
                title_key: "command.macro.record",
                shortcut: "",
            },
            CommandEntry {
                id: "macro.play",
                title_key: "macro.play",
                shortcut: "",
            },
            CommandEntry {
                id: "chat.toggle",
                title_key: "chat.toggle",
                shortcut: "Ctrl+Q Ctrl+C",
            },
            CommandEntry {
                id: "chat.agent.toggle",
                title_key: "chat.agent.toggle",
                shortcut: "",
            },
            CommandEntry {
                id: "agent.cancel",
                title_key: "agent.cancel",
                shortcut: "",
            },
            CommandEntry {
                id: "export.pdf",
                title_key: "export.pdf",
                shortcut: "",
            },
            CommandEntry {
                id: "pdf.export_markdown",
                title_key: "pdf.export_markdown",
                shortcut: "Ctrl+Shift+M",
            },
            CommandEntry {
                id: "pdf.extract_text",
                title_key: "pdf.extract_text",
                shortcut: "",
            },
            CommandEntry {
                id: "export.html",
                title_key: "export.html",
                shortcut: "Ctrl+Shift+H",
            },
            CommandEntry {
                id: "grammar.install",
                title_key: "command.grammar.install",
                shortcut: "",
            },
            CommandEntry {
                id: "window.pin",
                title_key: "command.window.pin",
                shortcut: "Ctrl+Q Ctrl+P",
            },
            CommandEntry {
                id: "lsp.hover",
                title_key: "command.lsp.hover",
                shortcut: "Alt+F1",
            },
            CommandEntry {
                id: "lsp.goto_definition",
                title_key: "command.lsp.goto_definition",
                shortcut: "F12",
            },
            CommandEntry {
                id: "lsp.goto_declaration",
                title_key: "command.lsp.goto_declaration",
                shortcut: "",
            },
            CommandEntry {
                id: "lsp.goto_type_definition",
                title_key: "command.lsp.goto_type_definition",
                shortcut: "Alt+F12",
            },
            CommandEntry {
                id: "lsp.goto_implementation",
                title_key: "command.lsp.goto_implementation",
                shortcut: "Ctrl+F12",
            },
            CommandEntry {
                id: "lsp.find_references",
                title_key: "command.lsp.find_references",
                shortcut: "Shift+F12",
            },
            CommandEntry {
                id: "workspace.symbols",
                title_key: "workspace.symbols.placeholder",
                shortcut: "Ctrl+T",
            },
            CommandEntry {
                id: "nav.back",
                title_key: "command.nav.back",
                shortcut: "Alt+Left",
            },
            CommandEntry {
                id: "nav.forward",
                title_key: "command.nav.forward",
                shortcut: "Alt+Right",
            },
            CommandEntry {
                id: "lsp.format",
                title_key: "command.lsp.format",
                shortcut: "Shift+Alt+F",
            },
            CommandEntry {
                id: "subtitle.merge",
                title_key: "command.subtitle.merge",
                shortcut: "",
            },
            CommandEntry {
                id: "subtitle.split",
                title_key: "command.subtitle.split",
                shortcut: "",
            },
            CommandEntry {
                id: "subtitle.shift_time",
                title_key: "command.subtitle.shift_time",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.ai.local.url",
                title_key: "settings.ai.local.url.edit",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.ai.local.model",
                title_key: "settings.ai.local.model.edit",
                shortcut: "",
            },
            CommandEntry {
                id: "settings.editor.encoding",
                title_key: "settings.editor.encoding.edit",
                shortcut: "",
            },
        ];
        for (id, title_key) in crate::templates::ai_structured_entries() {
            entries.push(CommandEntry {
                id,
                title_key,
                shortcut: "",
            });
        }
        for (id, title_key) in crate::templates::template_entries() {
            entries.push(CommandEntry {
                id,
                title_key,
                shortcut: "",
            });
        }
        entries.push(CommandEntry {
            id: "task.edit",
            title_key: "task.edit",
            shortcut: "",
        });
        entries
    })
}

pub fn set_dynamic_commands(commands: Vec<DynamicCommand>) {
    DYNAMIC
        .get_or_init(|| RwLock::new(Vec::new()))
        .write()
        .clone_from(&commands);
}

fn dynamic_commands() -> Vec<DynamicCommand> {
    DYNAMIC.get().map(|d| d.read().clone()).unwrap_or_default()
}

pub fn command_group(id: &str) -> &'static str {
    if id.starts_with("file.") || id == "recent.files" {
        "command.group.file"
    } else if id.starts_with("workspace.") {
        "command.group.workspace"
    } else if id.starts_with("export.") {
        "command.group.export"
    } else if id.starts_with("ai.")
        || id == "chat.toggle"
        || id == "chat.agent.toggle"
        || id == "agent.cancel"
    {
        "command.group.ai"
    } else if matches!(
        id.split('.').next(),
        Some("find") | Some("goto") | Some("line") | Some("bookmark") | Some("modified")
    ) || matches!(
        id,
        "toggle.comment"
            | "select.between_brackets"
            | "mark.toggle"
            | "column.insert"
            | "tail.toggle"
            | "macro.record"
            | "macro.play"
            | "split.toggle"
            | "sync_scroll.toggle"
    ) {
        "command.group.edit"
    } else if id.starts_with("view.")
        || matches!(
            id,
            "focus.toggle"
                | "toggle.preview"
                | "toggle.open_docs"
                | "work_mode.create"
                | "work_mode.craft"
        )
    {
        "command.group.view"
    } else {
        "command.group.advanced"
    }
}

pub fn command_icon(reference: &CommandRef) -> IconName {
    match reference {
        CommandRef::Static(i) => entry(*i)
            .map(|cmd| icon_for_action(cmd.id))
            .unwrap_or(IconName::CircleHelp),
        CommandRef::Dynamic(i) => dynamic_commands()
            .get(*i)
            .map(|cmd| icon_for_action(&cmd.id))
            .unwrap_or(IconName::CircleHelp),
    }
}

pub fn filter_commands_grouped(query: &str) -> Vec<(String, Vec<(CommandRef, String)>)> {
    let items = filter_commands(query);
    let mut groups: Vec<(String, Vec<(CommandRef, String)>)> = Vec::new();
    for (reference, label) in items {
        let group_key = match &reference {
            CommandRef::Static(i) => registry()
                .get(*i)
                .map(|cmd| command_group(cmd.id))
                .unwrap_or("command.group.advanced"),
            CommandRef::Dynamic(_) => "command.group.advanced",
        };
        let group_label = t(group_key);
        if let Some(entry) = groups.iter_mut().find(|(g, _)| g == &group_label) {
            entry.1.push((reference, label));
        } else {
            groups.push((group_label, vec![(reference, label)]));
        }
    }
    groups
}

pub fn filter_commands(query: &str) -> Vec<(CommandRef, String)> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    for (i, cmd) in registry().iter().enumerate() {
        let title = t(cmd.title_key);
        if q.is_empty()
            || title.to_lowercase().contains(&q)
            || cmd.id.contains(&q)
            || title.contains(query.trim())
        {
            out.push((
                CommandRef::Static(i),
                format!("{}  {}", title, format_shortcut(cmd.shortcut)),
            ));
        }
    }
    for (i, cmd) in dynamic_commands().iter().enumerate() {
        if q.is_empty()
            || cmd.title.to_lowercase().contains(&q)
            || cmd.id.to_lowercase().contains(&q)
        {
            out.push((CommandRef::Dynamic(i), cmd.title.clone()));
        }
    }
    out
}

pub fn entry(index: usize) -> Option<&'static CommandEntry> {
    registry().get(index)
}

pub fn resolve_command(reference: CommandRef) -> Option<String> {
    match reference {
        CommandRef::Static(i) => entry(i).map(|cmd| cmd.id.to_string()),
        CommandRef::Dynamic(i) => dynamic_commands().get(i).map(|cmd| cmd.id.clone()),
    }
}
