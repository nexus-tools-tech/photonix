//! Icon size helpers and official Seti UI file-type icon mapping.

use std::path::Path;

use gpui::{Hsla, IntoElement, Pixels};

use crate::color_util::theme_token;
use crate::icons::IconName;
use crate::ui::metrics::icon_md;

fn is_light_theme() -> bool {
    photonix_theme::with_active(|t| t.id == photonix_theme::ThemeId::Light).unwrap_or(false)
}

/// Official VS Code / Seti UI color palette (with dark & light theme variants).
pub mod seti_colors {
    use gpui::Hsla;
    use super::is_light_theme;

    /// Seti Blue (`#519aba` dark / `#498ba7` light): TS, C, C++, C#, Python, Go, Markdown, Word, Docker
    pub fn blue() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x498ba7).into()
        } else {
            gpui::rgb(0x519aba).into()
        }
    }

    /// Seti Yellow (`#cbcb41` dark / `#b7b73b` light): JavaScript, JSON
    pub fn yellow() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0xb7b73b).into()
        } else {
            gpui::rgb(0xcbcb41).into()
        }
    }

    /// Seti Orange (`#e37933` dark / `#cc6d2e` light): HTML, XML, Makefile
    pub fn orange() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0xcc6d2e).into()
        } else {
            gpui::rgb(0xe37933).into()
        }
    }

    /// Seti Green (`#8dc149` dark / `#7fae42` light): Shell, Bash, Vue
    pub fn green() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x7fae42).into()
        } else {
            gpui::rgb(0x8dc149).into()
        }
    }

    /// Seti Red (`#cc3e44` dark / `#b8383d` light): Java, Ruby
    pub fn red() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0xb8383d).into()
        } else {
            gpui::rgb(0xcc3e44).into()
        }
    }

    /// Seti Purple (`#a074c4` dark / `#9068b0` light): YAML, Images, C Header
    pub fn purple() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x9068b0).into()
        } else {
            gpui::rgb(0xa074c4).into()
        }
    }

    /// Seti Pink (`#f55385` dark / `#dd4b78` light): SCSS, SQL / Database
    pub fn pink() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0xdd4b78).into()
        } else {
            gpui::rgb(0xf55385).into()
        }
    }

    /// Seti Grey-Light (`#6d8086` dark / `#627379` light): Rust, TOML, Config
    pub fn grey_light() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x627379).into()
        } else {
            gpui::rgb(0x6d8086).into()
        }
    }

    /// Seti Grey (`#4d5a5e` dark / `#455155` light): PowerShell, Lock files
    pub fn grey() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x455155).into()
        } else {
            gpui::rgb(0x4d5a5e).into()
        }
    }

    /// Seti White (`#d4d7d6` dark / `#bfc2c1` light): Plain text, Default
    pub fn white() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0xbfc2c1).into()
        } else {
            gpui::rgb(0xd4d7d6).into()
        }
    }

    /// Seti Ignore (`#41535b` dark / `#3b4b52` light): .gitignore, git ignore
    pub fn ignore() -> Hsla {
        if is_light_theme() {
            gpui::rgb(0x3b4b52).into()
        } else {
            gpui::rgb(0x41535b).into()
        }
    }
}

/// Pick a file-tree icon from path extension (directories use folder open/closed).
pub fn icon_for_path(path: &Path, is_dir: bool, expanded: bool) -> IconName {
    if is_dir {
        return if expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        };
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        // Markdown / prose
        "md" | "markdown" | "mdx" | "mdown" | "mkd" | "rst" | "adoc" | "asciidoc" => {
            IconName::FileTypeMd
        }
        // Office / rich documents
        "doc" | "docx" | "rtf" | "odt" | "ott" | "fodt" | "uot" | "pages" | "pdf" => {
            IconName::FileTypeDoc
        }
        // Images
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "avif"
        | "heic" => IconName::FileTypeImage,
        // Data / config
        "json" | "jsonc" | "json5" | "ndjson" | "geojson" => IconName::FileTypeJson,
        "toml" => IconName::FileTypeToml,
        "yaml" | "yml" => IconName::FileTypeYaml,
        "xml" | "xsd" | "xsl" | "xslt" | "plist" => IconName::FileTypeXml,
        "ini" | "cfg" | "conf" | "env" | "properties" | "editorconfig" => IconName::FileTypeToml,
        "lock" | "sum" => IconName::FileTypeLock,
        // Web
        "html" | "htm" | "xhtml" | "svg" => IconName::FileTypeHtml,
        "css" | "scss" | "sass" | "less" => IconName::FileTypeCss,
        "vue" | "svelte" | "astro" => IconName::FileTypeHtml,
        // Languages
        "rs" => IconName::FileTypeRs,
        "py" | "pyw" | "pyi" | "pyx" => IconName::FileTypePy,
        "js" | "mjs" | "cjs" | "jsx" => IconName::FileTypeJs,
        "ts" | "tsx" | "mts" | "cts" => IconName::FileTypeTs,
        "go" => IconName::FileTypeGo,
        "java" => IconName::FileTypeJava,
        "kt" | "kts" | "scala" | "groovy" | "gradle" | "dart" => IconName::FileTypeJava,
        "c" | "h" | "ino" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => IconName::FileTypeC,
        "cs" | "fs" | "fsx" | "vb" => IconName::FileTypeCs,
        "rb" | "erb" | "rake" | "gemspec" | "php" | "phtml" | "swift" | "lua" | "r" => {
            IconName::FileTypeRb
        }
        "sql" | "psql" | "mysql" | "pgsql" | "sqlite" => IconName::FileTypeSql,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" => IconName::FileTypeSh,
        "pl" | "pm" | "t" | "m" | "mm" | "jl" | "hs" | "lhs" | "erl" | "hrl" | "ex" | "exs"
        | "nim" | "zig" | "v" => IconName::FileTypeC,
        "tf" | "tfvars" | "hcl" | "graphql" | "gql" | "proto" | "protobuf" | "cmake" | "make"
        | "mk" | "mak" | "mod" | "wat" | "wast" => IconName::FileTypeToml,
        // Subtitles stay on the captions glyph
        "srt" | "vtt" | "ass" | "ssa" => IconName::Captions,
        // Spreadsheets / tables / niche plain text share one generic document glyph
        "csv" | "tsv" | "txt" | "text" | "log" | "logs" | "nfo" => IconName::FileTypeText,
        "dockerfile" | "containerfile" | "nginx" => IconName::FileTypeSh,
        _ if name == "dockerfile" || name == "containerfile" || name.ends_with("dockerfile") => {
            IconName::FileTypeSh
        }
        _ if name == ".gitignore"
            || name == ".dockerignore"
            || name == ".gitattributes"
            || name == ".editorconfig" =>
        {
            IconName::FileTypeLock
        }
        _ if name == "makefile" || name == "gnumakefile" || name == "cargo.toml" => {
            IconName::FileTypeToml
        }
        _ if name == "readme" || name == "license" || name == "licence" || name == "changelog" => {
            IconName::FileTypeText
        }
        // Unknown / niche plain text: one generic document glyph
        _ => IconName::FileTypeText,
    }
}

/// Semantic tint for file-tree icons using official Seti UI color palette.
pub fn icon_color_for_path(path: &Path, is_dir: bool) -> Hsla {
    if is_dir {
        return theme_token("accent.muted");
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        // Rust -> Seti grey-light
        "rs" => seti_colors::grey_light(),
        // Python -> Seti blue
        "py" | "pyw" | "pyi" | "pyx" => seti_colors::blue(),
        // JavaScript -> Seti yellow
        "js" | "mjs" | "cjs" | "jsx" => seti_colors::yellow(),
        // TypeScript -> Seti blue
        "ts" | "tsx" | "mts" | "cts" => seti_colors::blue(),
        // Go -> Seti blue
        "go" => seti_colors::blue(),
        // Java & JVM -> Seti red
        "java" | "kt" | "kts" | "scala" | "groovy" | "gradle" | "dart" => seti_colors::red(),
        // C/C++ -> Seti blue, Header -> Seti purple
        "c" | "ino" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => seti_colors::blue(),
        "h" => seti_colors::purple(),
        // C# -> Seti blue
        "cs" | "fs" | "fsx" | "vb" => seti_colors::blue(),
        // Ruby -> Seti red
        "rb" | "erb" | "rake" | "gemspec" | "php" | "phtml" | "swift" | "lua" | "r" => {
            seti_colors::red()
        }
        // Data / JSON -> Seti yellow
        "json" | "jsonc" | "json5" | "ndjson" | "geojson" => seti_colors::yellow(),
        // Config / TOML -> Seti grey-light
        "toml" | "ini" | "cfg" | "conf" | "env" | "properties" | "editorconfig" => {
            seti_colors::grey_light()
        }
        // YAML -> Seti purple
        "yaml" | "yml" => seti_colors::purple(),
        // Lock files -> Seti grey
        "lock" | "sum" => seti_colors::grey(),
        // Markdown / prose -> Seti blue
        "md" | "markdown" | "mdx" | "mdown" | "mkd" | "rst" | "adoc" | "asciidoc" => {
            seti_colors::blue()
        }
        // Office / rich documents -> Seti blue
        "doc" | "docx" | "rtf" | "odt" | "ott" | "fodt" | "uot" | "pages" | "pdf" => {
            seti_colors::blue()
        }
        // Images -> Seti purple
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "avif"
        | "heic" | "svg" => seti_colors::purple(),
        // HTML -> Seti orange
        "html" | "htm" | "xhtml" => seti_colors::orange(),
        "vue" | "svelte" | "astro" => seti_colors::green(),
        // XML -> Seti orange
        "xml" | "xsd" | "xsl" | "xslt" | "plist" => seti_colors::orange(),
        // CSS -> Seti blue, SCSS/Sass/Less -> Seti pink
        "css" => seti_colors::blue(),
        "scss" | "sass" | "less" => seti_colors::pink(),
        // Shell -> Seti green, PowerShell / cmd -> Seti grey
        "sh" | "bash" | "zsh" | "fish" => seti_colors::green(),
        "ps1" | "psm1" | "bat" | "cmd" => seti_colors::grey(),
        // SQL / Database -> Seti pink
        "sql" | "psql" | "mysql" | "pgsql" | "sqlite" => seti_colors::pink(),
        // Subtitles / captions
        "srt" | "vtt" | "ass" | "ssa" => seti_colors::grey_light(),
        // Plain text / logs / spreadsheets
        "csv" | "tsv" | "txt" | "text" | "log" | "logs" | "nfo" => seti_colors::white(),
        _ if name == "dockerfile" || name == "containerfile" || name.ends_with("dockerfile") => {
            seti_colors::blue()
        }
        _ if name == ".gitignore" || name == ".dockerignore" || name == ".gitattributes" => {
            seti_colors::ignore()
        }
        _ if name == "makefile" || name == "gnumakefile" => seti_colors::orange(),
        _ if name == "cargo.toml" => seti_colors::grey_light(),
        _ if name == "package.json" || name == "tsconfig.json" => seti_colors::yellow(),
        _ => seti_colors::white(),
    }
}

/// File-tree / tab glyph: Lucide currentColor strokes tinted by file-type tokens.
pub fn file_icon_element(
    path: &Path,
    is_dir: bool,
    expanded: bool,
    size: Pixels,
) -> impl IntoElement {
    let icon = icon_for_path(path, is_dir, expanded);
    crate::icons::icon_sized(icon, size, icon_color_for_path(path, is_dir))
}

/// Default icon size for chrome controls.
pub fn default_icon_size() -> gpui::Pixels {
    icon_md()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn directory_icons_reflect_expansion() {
        let dir = Path::new("src");
        assert_eq!(icon_for_path(dir, true, false), IconName::Folder);
        assert_eq!(icon_for_path(dir, true, true), IconName::FolderOpen);
    }

    #[test]
    fn rust_files_use_code_icon() {
        let file = Path::new("lib.rs");
        assert_eq!(icon_for_path(file, false, false), IconName::FileTypeRs);
    }

    #[test]
    fn rust_files_use_seti_tint() {
        let file = Path::new("lib.rs");
        assert_eq!(icon_color_for_path(file, false), seti_colors::grey_light());
    }

    #[test]
    fn language_files_use_distinct_icons() {
        assert_eq!(
            icon_for_path(Path::new("main.py"), false, false),
            IconName::FileTypePy
        );
        assert_eq!(
            icon_for_path(Path::new("app.js"), false, false),
            IconName::FileTypeJs
        );
        assert_eq!(
            icon_for_path(Path::new("main.ts"), false, false),
            IconName::FileTypeTs
        );
        assert_eq!(
            icon_for_path(Path::new("App.tsx"), false, false),
            IconName::FileTypeTs
        );
        assert_eq!(
            icon_for_path(Path::new("main.go"), false, false),
            IconName::FileTypeGo
        );
        assert_eq!(
            icon_for_path(Path::new("Main.java"), false, false),
            IconName::FileTypeJava
        );
        assert_eq!(
            icon_for_path(Path::new("main.c"), false, false),
            IconName::FileTypeC
        );
        assert_eq!(
            icon_for_path(Path::new("Program.cs"), false, false),
            IconName::FileTypeCs
        );
        assert_eq!(
            icon_for_path(Path::new("app.rb"), false, false),
            IconName::FileTypeRb
        );
        assert_eq!(
            icon_for_path(Path::new("index.html"), false, false),
            IconName::FileTypeHtml
        );
        assert_eq!(
            icon_for_path(Path::new("app.css"), false, false),
            IconName::FileTypeCss
        );
        assert_eq!(
            icon_for_path(Path::new("README.md"), false, false),
            IconName::FileTypeMd
        );
        assert_eq!(
            icon_for_path(Path::new("package.json"), false, false),
            IconName::FileTypeJson
        );
        assert_eq!(
            icon_for_path(Path::new("Cargo.toml"), false, false),
            IconName::FileTypeToml
        );
        assert_eq!(
            icon_for_path(Path::new("app.yaml"), false, false),
            IconName::FileTypeYaml
        );
        assert_eq!(
            icon_for_path(Path::new("pom.xml"), false, false),
            IconName::FileTypeXml
        );
        assert_eq!(
            icon_for_path(Path::new("Cargo.lock"), false, false),
            IconName::FileTypeLock
        );
        assert_eq!(
            icon_for_path(Path::new("setup.sh"), false, false),
            IconName::FileTypeSh
        );
        assert_eq!(
            icon_for_path(Path::new("schema.sql"), false, false),
            IconName::FileTypeSql
        );
        assert_eq!(
            icon_for_path(Path::new("notes.txt"), false, false),
            IconName::FileTypeText
        );
        assert_eq!(
            icon_for_path(Path::new("letter.doc"), false, false),
            IconName::FileTypeDoc
        );
        assert_eq!(
            icon_for_path(Path::new("essay.uot"), false, false),
            IconName::FileTypeDoc
        );
        assert_eq!(
            icon_for_path(Path::new("tsconfig.jsonc"), false, false),
            IconName::FileTypeJson
        );
        assert_eq!(
            icon_for_path(Path::new("photo.png"), false, false),
            IconName::FileTypeImage
        );
        assert_eq!(
            icon_for_path(Path::new("unknown.xyz"), false, false),
            IconName::FileTypeText
        );
    }

    #[test]
    fn language_file_icons_are_original_assets() {
        for icon in [
            IconName::FileTypeRs,
            IconName::FileTypePy,
            IconName::FileTypeJs,
            IconName::FileTypeTs,
            IconName::FileTypeGo,
            IconName::FileTypeJava,
            IconName::FileTypeC,
            IconName::FileTypeCs,
            IconName::FileTypeRb,
            IconName::FileTypeHtml,
            IconName::FileTypeCss,
            IconName::FileTypeMd,
            IconName::FileTypeJson,
            IconName::FileTypeSh,
            IconName::FileTypeSql,
            IconName::FileTypeToml,
            IconName::FileTypeYaml,
            IconName::FileTypeXml,
            IconName::FileTypeLock,
            IconName::FileTypeText,
            IconName::FileTypeDoc,
            IconName::FileTypeImage,
        ] {
            assert!(
                icon.asset_path().starts_with("icons/file-type-"),
                "{icon:?} must use a dedicated file-type asset, not a borrowed Lucide action icon"
            );
        }
    }
}
