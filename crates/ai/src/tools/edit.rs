use async_trait::async_trait;
use serde_json::{json, Value};

use crate::patch::unified_diff;

use super::{permission_ask, require_path, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct EditTool;

#[async_trait]
impl WorkspaceTool for EditTool {
    fn id(&self) -> &'static str {
        "edit"
    }

    fn description(&self) -> &str {
        "Replace exact text in a file. new_string must strictly conform to the document's surrounding style, tone, brevity, and structure. When modifying or appending a numbered item or section, inspect adjacent/sibling items and match their exact granularity and bullet pattern without introducing unwarranted subsections or tables."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Workspace-relative or absolute file path to edit" },
                "old_string": { "type": "string", "description": "The exact literal text in the file to be replaced" },
                "new_string": { "type": "string", "description": "Replacement text. Must match the style, brevity, bullet formatting, and granularity of surrounding sibling items" },
                "replace_all": { "type": "boolean", "description": "Whether to replace all occurrences or just the first matching one (defaults to false)" }
            },
            "required": ["path", "old_string", "new_string"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let path_str = require_path(&args)?;
        let old_string = require_str(&args, "old_string")?;
        let new_string = require_str(&args, "new_string")?;
        let replace_all = args
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if old_string == new_string {
            return Err(ToolError::Failed(
                "old_string and new_string are identical".into(),
            ));
        }
        let path = std::path::Path::new(&path_str);
        let rel = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("*");
        let content = ctx.host.peek_text(path)?;
        let (resolved_old, resolved_new, count) = match crate::patch::normalize_edit_strings(
            &content,
            &old_string,
            &new_string,
        ) {
            Some((ro, rn, c)) => (ro, rn, c),
            None => {
                return Err(ToolError::Failed(format!(
                    "old_string not found in {path_str}"
                )));
            }
        };
        if !replace_all && count > 1 {
            return Err(ToolError::Failed(format!(
                "old_string matches {count} times; set replace_all or use a more specific old_string"
            )));
        }
        let new_content = if replace_all {
            content.replace(&resolved_old, &resolved_new)
        } else {
            content.replacen(&resolved_old, &resolved_new, 1)
        };
        let diff = unified_diff(&content, &new_content, &path_str);
        permission_ask(
            ctx,
            "edit",
            vec![rel.into()],
            self.id(),
            "",
            json!({ "path": path_str, "diff": diff }),
        )?;
        let meta = ctx.host.edit_text(path, &resolved_old, &resolved_new, replace_all)?;
        let display_title = std::path::Path::new(&meta.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| meta.path.display().to_string());
        Ok(ToolOutput {
            title: display_title,
            output: format!(
                "Applied {} replacement(s).\n\nDiff preview:\n{}",
                meta.replacements, meta.diff
            ),
            metadata: json!({
                "path": path_str,
                "replacements": meta.replacements,
                "diff": meta.diff
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::{PermissionDecision, PermissionError, PermissionGate, PermissionRequest};
    use crate::skill::SkillCatalog;
    use crate::tools::host::{EditMeta, HostError, ToolHost, WriteMeta};
    use std::path::{Path, PathBuf};

    struct MemHost {
        files: std::collections::HashMap<PathBuf, String>,
    }

    impl MemHost {
        fn new() -> Self {
            let mut files = std::collections::HashMap::new();
            files.insert(PathBuf::from("a.md"), "hello hello".into());
            Self { files }
        }
    }

    impl ToolHost for MemHost {
        fn peek_text(&self, path: &Path) -> Result<String, HostError> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| HostError::NotFound(path.display().to_string()))
        }
        fn read_text(
            &self,
            path: &Path,
            _: Option<usize>,
            _: Option<usize>,
        ) -> Result<String, HostError> {
            self.peek_text(path)
        }
        fn list_dir(&self, _: &Path) -> Result<Vec<String>, HostError> {
            Ok(vec![])
        }
        fn write_text(&self, _: &Path, _: &str) -> Result<WriteMeta, HostError> {
            unimplemented!()
        }
        fn edit_text(
            &self,
            path: &Path,
            old: &str,
            new: &str,
            replace_all: bool,
        ) -> Result<EditMeta, HostError> {
            let content = self.peek_text(path)?;
            let count = content.matches(old).count();
            let _new_content = if replace_all {
                content.replace(old, new)
            } else {
                content.replacen(old, new, 1)
            };
            Ok(EditMeta {
                path: path.to_path_buf(),
                replacements: if replace_all { count } else { 1 },
                diff: String::new(),
            })
        }
        fn trash(&self, _: &Path) -> Result<PathBuf, HostError> {
            unimplemented!()
        }
        fn glob(&self, _: &str) -> Result<Vec<PathBuf>, HostError> {
            Ok(vec![])
        }
        fn grep(&self, _: &str, _: Option<&Path>, _: Option<&str>) -> Result<String, HostError> {
            Ok(String::new())
        }
    }

    fn ctx<'a>(
        host: &'a MemHost,
        gate: &'a PermissionGate,
        skills: &'a SkillCatalog,
        ask: &'a (dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync),
    ) -> ToolCtx<'a> {
        ToolCtx {
            gate,
            host,
            skills,
            ask,
        }
    }

    #[tokio::test]
    async fn edit_zero_matches_fails() {
        let host = MemHost::new();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let ask = |_| Ok(PermissionDecision::Once);
        let tool = EditTool;
        let err = tool
            .execute(
                json!({"path":"a.md","old_string":"missing","new_string":"x"}),
                &ctx(&host, &gate, &skills, &ask),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn edit_multiple_without_replace_all_fails() {
        let host = MemHost::new();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let ask = |_| Ok(PermissionDecision::Once);
        let tool = EditTool;
        let err = tool
            .execute(
                json!({"path":"a.md","old_string":"hello","new_string":"hi"}),
                &ctx(&host, &gate, &skills, &ask),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("matches 2"));
    }

    #[tokio::test]
    async fn edit_crlf_mismatch_succeeds() {
        let mut host = MemHost::new();
        host.files.insert(
            PathBuf::from("crlf.md"),
            "Line One\r\nLine Two\r\nLine Three".into(),
        );
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let ask = |_| Ok(PermissionDecision::Once);
        let tool = EditTool;
        // LLM provides \n, while host has \r\n
        let res = tool
            .execute(
                json!({
                    "path": "crlf.md",
                    "old_string": "Line One\nLine Two",
                    "new_string": "New One\nNew Two"
                }),
                &ctx(&host, &gate, &skills, &ask),
            )
            .await
            .expect("should match despite CRLF vs LF mismatch");
        assert!(res.output.contains("Applied 1 replacement"));
    }
}

