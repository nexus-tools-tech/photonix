use async_trait::async_trait;
use serde_json::{json, Value};

use crate::patch::unified_diff;

use super::{permission_ask, require_path, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct WriteTool;

#[async_trait]
impl WorkspaceTool for WriteTool {
    fn id(&self) -> &'static str {
        "write"
    }

    fn description(&self) -> &str {
        "Create a new file or completely overwrite a file in the workspace with new content. For modifying parts of existing files, prefer the edit tool."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Workspace-relative or absolute file path to create or write" },
                "content": { "type": "string", "description": "Full file content" }
            },
            "required": ["path", "content"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let path_str = require_path(&args)?;
        let content = require_str(&args, "content")?;
        let path = std::path::Path::new(&path_str);
        let rel = path.file_name().and_then(|n| n.to_str()).unwrap_or("*");
        let old = ctx.host.peek_text(path).unwrap_or_default();
        let label = path_str.clone();
        let diff = unified_diff(&old, &content, &label);
        permission_ask(
            ctx,
            "edit",
            vec![rel.into()],
            self.id(),
            "",
            json!({ "path": path_str, "action": "write", "diff": diff }),
        )?;
        let meta = ctx.host.write_text(path, &content)?;
        let display_title = std::path::Path::new(&meta.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| meta.path.display().to_string());
        Ok(ToolOutput {
            title: display_title,
            output: format!(
                "Wrote file successfully ({}).\n\nDiff preview:\n{}",
                if meta.created { "created" } else { "updated" },
                meta.diff
            ),
            metadata: json!({ "path": path_str, "created": meta.created, "diff": meta.diff }),
        })
    }
}
