//! Parse SKILL.md frontmatter.

use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Clone)]
pub struct SkillInfo {
    pub name: String,
    pub description: Option<String>,
    pub location: PathBuf,
    pub content: String,
}

#[derive(Debug, Error)]
pub enum SkillParseError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("missing frontmatter")]
    MissingFrontmatter,
    #[error("missing name in frontmatter")]
    MissingName,
}

pub fn parse_skill_file(path: &Path) -> Result<SkillInfo, SkillParseError> {
    let text = std::fs::read_to_string(path)?;
    let (frontmatter, body) =
        split_frontmatter(&text).ok_or(SkillParseError::MissingFrontmatter)?;
    let mut name = None;
    let mut description = None;
    for line in frontmatter.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("name:") {
            name = Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
        } else if let Some(v) = line.strip_prefix("description:") {
            description = Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    let name = name.ok_or(SkillParseError::MissingName)?;
    Ok(SkillInfo {
        name,
        description,
        location: path.to_path_buf(),
        content: body.trim().to_string(),
    })
}

fn split_frontmatter(text: &str) -> Option<(String, String)> {
    let text = text.strip_prefix("---")?;
    let rest = text
        .strip_prefix('\n')
        .or_else(|| text.strip_prefix("\r\n"))?;
    let end = rest.find("\n---")?;
    let (fm, body) = rest.split_at(end);
    let body = body.strip_prefix("\n---").unwrap_or(body);
    let body = body.strip_prefix('\n').unwrap_or(body);
    Some((fm.to_string(), body.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter() {
        let text = "---\nname: test-skill\ndescription: A test\n---\n\n# Body\n";
        let (fm, body) = split_frontmatter(text).unwrap();
        assert!(fm.contains("test-skill"));
        assert!(body.contains("# Body"));
    }
}
