//! Per-language comment delimiters for toggle-comment.

use std::path::Path;

use photonix_core::LanguageHint;

#[derive(Debug, Clone, Copy)]
pub struct CommentStyle {
    pub line_prefix: &'static str,
}

pub fn comment_style(language: LanguageHint) -> CommentStyle {
    match language {
        LanguageHint::Python | LanguageHint::Shell | LanguageHint::Yaml => {
            CommentStyle { line_prefix: "# " }
        }
        LanguageHint::Rust
        | LanguageHint::JavaScript
        | LanguageHint::TypeScript
        | LanguageHint::Go
        | LanguageHint::Json
        | LanguageHint::Sql
        | LanguageHint::C
        | LanguageHint::Cpp
        | LanguageHint::Java
        | LanguageHint::CSharp
        | LanguageHint::Ruby
        | LanguageHint::Php => CommentStyle { line_prefix: "// " },
        LanguageHint::Html | LanguageHint::Css => CommentStyle { line_prefix: "// " },
        LanguageHint::Markdown | LanguageHint::Plain | LanguageHint::Srt => CommentStyle {
            line_prefix: "<!-- ",
        },
        LanguageHint::Toml | LanguageHint::Custom => CommentStyle { line_prefix: "# " },
    }
}

fn line_prefix_for(path: Option<&Path>, language: LanguageHint) -> String {
    if let Some(path) = path {
        if let Some(custom) = crate::custom_lang::for_path(path) {
            let prefix = custom.comment_prefix.trim_end();
            return if prefix.ends_with(' ') {
                prefix.to_string()
            } else {
                format!("{prefix} ")
            };
        }
    }
    comment_style(language).line_prefix.to_string()
}

pub fn toggle_line_comment(line: &str, language: LanguageHint) -> String {
    toggle_line_comment_for_path(line, language, None)
}

pub fn toggle_line_comment_for_path(
    line: &str,
    language: LanguageHint,
    path: Option<&Path>,
) -> String {
    let prefix = line_prefix_for(path, language);
    let trimmed = line.trim_start();
    let indent = &line[..line.len().saturating_sub(trimmed.len())];
    if language == LanguageHint::Markdown || language == LanguageHint::Plain {
        if trimmed.starts_with("<!-- ") && trimmed.ends_with(" -->") {
            return format!(
                "{}{}",
                indent,
                trimmed.trim_start_matches("<!-- ").trim_end_matches(" -->")
            );
        }
        return format!("{indent}<!-- {trimmed} -->");
    }
    if trimmed.starts_with(&prefix) {
        format!("{indent}{}", trimmed.trim_start_matches(&prefix))
    } else {
        format!("{indent}{prefix}{trimmed}")
    }
}
