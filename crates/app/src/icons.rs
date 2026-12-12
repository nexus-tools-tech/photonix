//! Lucide SVG icons (embedded under `assets/icons/`).

use std::sync::{Arc, LazyLock};

use gpui::{img, prelude::*, svg, Hsla, ImageSource, ObjectFit, Pixels, RenderImage};
use image::{Frame, ImageFormat};
use smallvec::SmallVec;

use crate::color_util::theme_token;

pub(crate) static APP_ICON_RENDER: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let bytes = include_bytes!("../assets/app-icon.png");
    let mut data = image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .expect("decode app-icon.png")
        .into_rgba8();
    for pixel in data.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(data), 1)))
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconName {
    FilePlus,
    FolderOpen,
    Save,
    SaveAll,
    FileX,
    FileOutput,
    FileText,
    Undo,
    Redo,
    Search,
    FolderSearch,
    Replace,
    Sparkles,
    Ai,
    Command,
    Settings,
    Maximize,
    Files,
    ListTree,
    Eye,
    Captions,
    CircleAlert,
    MessageSquare,
    Minimize,
    Square,
    Close,
    Send,
    Copy,
    Scissors,
    ClipboardPaste,
    History,
    Folder,
    FolderX,
    Bookmark,
    ArrowRightToLine,
    Columns2,
    ArrowUpDown,
    Pilcrow,
    IndentIncrease,
    Download,
    BookOpen,
    Info,
    Languages,
    Palette,
    Keyboard,
    Wrench,
    SunMoon,
    Pencil,
    CircleHelp,
    Circle,
    CircleCheck,
    Check,
    ArrowLeftRight,
    BookmarkPlus,
    Plus,
    Paperclip,
    PanelLeft,
    PanelRight,
    PanelLeftRight,
    House,
    Type,
    LogOut,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    FileTypeRs,
    FileTypePy,
    FileTypeJs,
    FileTypeTs,
    FileTypeGo,
    FileTypeJava,
    FileTypeC,
    FileTypeCs,
    FileTypeRb,
    FileTypeHtml,
    FileTypeCss,
    FileTypeMd,
    FileTypeJson,
    FileTypeSh,
    FileTypeSql,
    FileTypeToml,
    FileTypeYaml,
    FileTypeXml,
    FileTypeLock,
    FileTypeText,
    FileTypeDoc,
    FileTypeImage,
    MoreHorizontal,
    AtSign,
    CircleUser,
    Loader0,
    Loader1,
    Loader2,
    Loader3,
    Loader4,
    Loader5,
    Loader6,
    Loader7,
}

impl IconName {
    pub fn asset_path(self) -> &'static str {
        match self {
            Self::FilePlus => "icons/file-plus.svg",
            Self::FolderOpen => "icons/folder-open.svg",
            Self::Save => "icons/save.svg",
            Self::SaveAll => "icons/save-all.svg",
            Self::FileX => "icons/file-x.svg",
            Self::FileOutput => "icons/file-output.svg",
            Self::FileText => "icons/file-text.svg",
            Self::Undo => "icons/undo-2.svg",
            Self::Redo => "icons/redo-2.svg",
            Self::Search => "icons/search.svg",
            Self::FolderSearch => "icons/folder-search.svg",
            Self::Replace => "icons/replace.svg",
            Self::Sparkles => "icons/sparkles.svg",
            Self::Ai => "icons/ai.svg",
            Self::Command => "icons/command.svg",
            Self::Settings => "icons/settings.svg",
            Self::Maximize => "icons/maximize-2.svg",
            Self::Files => "icons/files.svg",
            Self::ListTree => "icons/list-tree.svg",
            Self::Eye => "icons/eye.svg",
            Self::Captions => "icons/captions.svg",
            Self::CircleAlert => "icons/circle-alert.svg",
            Self::MessageSquare => "icons/message-square.svg",
            Self::Minimize => "icons/minus.svg",
            Self::Square => "icons/square.svg",
            Self::Close => "icons/x.svg",
            Self::Send => "icons/send.svg",
            Self::Copy => "icons/copy.svg",
            Self::Scissors => "icons/scissors.svg",
            Self::ClipboardPaste => "icons/clipboard-paste.svg",
            Self::History => "icons/history.svg",
            Self::Folder => "icons/folder.svg",
            Self::FolderX => "icons/folder-x.svg",
            Self::Bookmark => "icons/bookmark.svg",
            Self::ArrowRightToLine => "icons/arrow-right-to-line.svg",
            Self::Columns2 => "icons/columns-2.svg",
            Self::ArrowUpDown => "icons/arrow-up-down.svg",
            Self::Pilcrow => "icons/pilcrow.svg",
            Self::IndentIncrease => "icons/indent-increase.svg",
            Self::Download => "icons/download.svg",
            Self::BookOpen => "icons/book-open.svg",
            Self::Info => "icons/info.svg",
            Self::Languages => "icons/languages.svg",
            Self::Palette => "icons/palette.svg",
            Self::Keyboard => "icons/keyboard.svg",
            Self::Wrench => "icons/wrench.svg",
            Self::SunMoon => "icons/sun-moon.svg",
            Self::Pencil => "icons/pencil.svg",
            Self::CircleHelp => "icons/circle-help.svg",
            Self::Circle => "icons/circle.svg",
            Self::CircleCheck => "icons/circle-check.svg",
            Self::Check => "icons/check.svg",
            Self::ArrowLeftRight => "icons/arrow-left-right.svg",
            Self::BookmarkPlus => "icons/bookmark-plus.svg",
            Self::Plus => "icons/plus.svg",
            Self::Paperclip => "icons/paperclip.svg",
            Self::PanelLeft => "icons/panel-left.svg",
            Self::PanelRight => "icons/panel-right.svg",
            Self::PanelLeftRight => "icons/panel-left-right.svg",
            Self::House => "icons/house.svg",
            Self::Type => "icons/type.svg",
            Self::LogOut => "icons/log-out.svg",
            Self::ChevronLeft => "icons/chevron-left.svg",
            Self::ChevronRight => "icons/chevron-right.svg",
            Self::ChevronDown => "icons/chevron-down.svg",
            Self::FileTypeRs => "icons/file-type-rs.svg",
            Self::FileTypePy => "icons/file-type-py.svg",
            Self::FileTypeJs => "icons/file-type-js.svg",
            Self::FileTypeTs => "icons/file-type-ts.svg",
            Self::FileTypeGo => "icons/file-type-go.svg",
            Self::FileTypeJava => "icons/file-type-java.svg",
            Self::FileTypeC => "icons/file-type-c.svg",
            Self::FileTypeCs => "icons/file-type-cs.svg",
            Self::FileTypeRb => "icons/file-type-rb.svg",
            Self::FileTypeHtml => "icons/file-type-html.svg",
            Self::FileTypeCss => "icons/file-type-css.svg",
            Self::FileTypeMd => "icons/file-type-md.svg",
            Self::FileTypeJson => "icons/file-type-json.svg",
            Self::FileTypeSh => "icons/file-type-sh.svg",
            Self::FileTypeSql => "icons/file-type-sql.svg",
            Self::FileTypeToml => "icons/file-type-toml.svg",
            Self::FileTypeYaml => "icons/file-type-yaml.svg",
            Self::FileTypeXml => "icons/file-type-xml.svg",
            Self::FileTypeLock => "icons/file-type-lock.svg",
            Self::FileTypeText => "icons/file-type-text.svg",
            Self::FileTypeDoc => "icons/file-type-doc.svg",
            Self::FileTypeImage => "icons/file-type-image.svg",
            Self::MoreHorizontal => "icons/more-horizontal.svg",
            Self::AtSign => "icons/at-sign.svg",
            Self::CircleUser => "icons/circle-user.svg",
            Self::Loader0 => "icons/loader-0.svg",
            Self::Loader1 => "icons/loader-1.svg",
            Self::Loader2 => "icons/loader-2.svg",
            Self::Loader3 => "icons/loader-3.svg",
            Self::Loader4 => "icons/loader-4.svg",
            Self::Loader5 => "icons/loader-5.svg",
            Self::Loader6 => "icons/loader-6.svg",
            Self::Loader7 => "icons/loader-7.svg",
        }
    }
}

pub fn loader_for_frame(frame: u8) -> IconName {
    match frame % 8 {
        0 => IconName::Loader0,
        1 => IconName::Loader1,
        2 => IconName::Loader2,
        3 => IconName::Loader3,
        4 => IconName::Loader4,
        5 => IconName::Loader5,
        6 => IconName::Loader6,
        _ => IconName::Loader7,
    }
}

/// Map a command / menu action id to its icon.
pub fn icon_for_action(action_id: &str) -> IconName {
    match action_id {
        "file.new" => IconName::FilePlus,
        "file.open" => IconName::FileText,
        "file.open_folder" => IconName::FolderOpen,
        "file.save" => IconName::Save,
        "file.save_as" => IconName::FileOutput,
        "file.save_all" => IconName::SaveAll,
        "file.close_tab" => IconName::FileX,
        "file.reopen_encoding" => IconName::FileText,
        "recent.files" => IconName::History,
        "workspace.add_root" => IconName::Folder,
        "workspace.recent" => IconName::History,
        "edit.undo" => IconName::Undo,
        "edit.redo" => IconName::Redo,
        "edit.cut" => IconName::Scissors,
        "edit.copy" => IconName::Copy,
        "edit.paste" => IconName::ClipboardPaste,
        "find.toggle" => IconName::Search,
        "find.replace" => IconName::Replace,
        "find.project" => IconName::Folder,
        "find.mark" => IconName::Bookmark,
        "goto.line" => IconName::ArrowRightToLine,
        "bookmark.next" | "bookmark.copy" | "bookmark.cut" | "bookmark.delete" => {
            IconName::Bookmark
        }
        "view.sidebar.files" => IconName::Files,
        "view.sidebar.outline" => IconName::ListTree,
        "view.sidebar.preview" => IconName::Eye,
        "view.sidebar.chat" => IconName::Ai,
        "split.toggle" => IconName::Columns2,
        "sync_scroll.toggle" => IconName::ArrowUpDown,
        "focus.toggle" => IconName::Maximize,
        "view.whitespace" => IconName::Pilcrow,
        "view.indent" => IconName::IndentIncrease,
        "chat.toggle" => IconName::Ai,
        "command.palette" => IconName::Command,
        "settings.open" => IconName::Settings,
        "logs.export" => IconName::Download,
        "about" => IconName::Info,
        "theme.toggle" => IconName::SunMoon,
        "locale.toggle" => IconName::Languages,
        "ai.rewrite" => IconName::Sparkles,
        "ai.document.summarize" => IconName::FileText,
        "ai.document.translate" => IconName::Languages,
        "toggle.comment" => IconName::Pencil,
        "toggle.preview" => IconName::Eye,
        "export.pdf" | "export.html" => IconName::FileOutput,
        "line.duplicate" | "line.move_up" | "line.move_down" | "line.merge" | "line.split" => {
            IconName::Pencil
        }
        "mark.toggle" => IconName::Bookmark,
        "macro.record" | "macro.play" => IconName::Command,
        "grammar.install" => IconName::Download,
        "window.pin" => IconName::PanelLeft,
        "lsp.hover" | "lsp.goto_definition" | "lsp.format" => IconName::Info,
        "subtitle.merge" | "subtitle.split" | "subtitle.shift_time" => IconName::Captions,
        "work_mode.create" | "work_mode.craft" => IconName::Pencil,
        "tail.toggle" | "select.between_brackets" => IconName::ArrowLeftRight,
        "column.insert" => IconName::Columns2,
        "modified.next" | "modified.prev" => IconName::History,
        "task.edit" => IconName::Pencil,
        id if id.starts_with("settings.") => IconName::Settings,
        id if id.starts_with("ai.") => IconName::Sparkles,
        id if id.starts_with("template.") => IconName::FileText,
        _ => IconName::CircleHelp,
    }
}

/// Same PNG as the Windows taskbar icon (`app-icon.png` / `app-icon.ico`).
pub fn app_icon(size: Pixels) -> impl IntoElement {
    img(ImageSource::Render(APP_ICON_RENDER.clone()))
        .size(size)
        .object_fit(ObjectFit::Contain)
        .flex_shrink_0()
}

pub fn icon(name: IconName) -> impl IntoElement {
    icon_sized(
        name,
        crate::ui::metrics::icon_md(),
        theme_token("fg.primary"),
    )
}

pub fn icon_muted(name: IconName) -> impl IntoElement {
    icon_sized(
        name,
        crate::ui::metrics::icon_md(),
        theme_token("chrome.muted"),
    )
}

pub fn icon_sized(name: IconName, size: Pixels, color: Hsla) -> impl IntoElement {
    svg()
        .path(name.asset_path())
        .size(size)
        .text_color(color)
        .flex_shrink_0()
}
