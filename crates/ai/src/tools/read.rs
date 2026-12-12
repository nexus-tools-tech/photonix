use async_trait::async_trait;
use serde_json::{json, Value};

use super::{permission_ask, require_path, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct ReadTool;

#[async_trait]
impl WorkspaceTool for ReadTool {
    fn id(&self) -> &'static str {
        "read"
    }

    fn description(&self) -> &str {
        "Read a file or list a directory in the workspace. By default returns up to 2000 lines from the start. Use offset/limit for large files (1-based lines)."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Absolute or workspace-relative path" },
                "offset": { "type": "integer", "description": "1-based start line (defaults to 1)" },
                "limit": { "type": "integer", "description": "Max lines to read (defaults to 2000)" }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let path_str = require_path(&args)?;
        let path = std::path::Path::new(&path_str);
        let offset = args
            .get("offset")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .or(Some(2000));
        permission_ask(
            ctx,
            "read",
            vec![path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("*")
                .into()],
            self.id(),
            "",
            json!({ "path": path_str }),
        )?;
        let text = ctx.host.read_text(path, offset, limit)?;
        let (output, truncated) =
            super::truncate::truncate_output(&text, super::truncate::DEFAULT_MAX_OUTPUT);
        Ok(ToolOutput {
            title: path_str.clone(),
            output,
            metadata: json!({ "path": path_str, "truncated": truncated }),
        })
    }
}
