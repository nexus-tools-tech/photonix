use async_trait::async_trait;
use serde_json::{json, Value};

use super::{permission_ask, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct GrepTool;

#[async_trait]
impl WorkspaceTool for GrepTool {
    fn id(&self) -> &'static str {
        "grep"
    }

    fn description(&self) -> &str {
        "Search file contents in the workspace for a pattern (regex or plain text)."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Search pattern" },
                "path": { "type": "string", "description": "Optional file or directory" },
                "glob": { "type": "string", "description": "Optional file glob filter" }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let pattern = require_str(&args, "pattern")?;
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(std::path::Path::new);
        let glob = args.get("glob").and_then(|v| v.as_str());
        permission_ask(
            ctx,
            "read",
            vec!["*".into()],
            self.id(),
            "",
            json!({ "pattern": pattern }),
        )?;
        let text = ctx.host.grep(&pattern, path, glob)?;
        let (output, truncated) =
            super::truncate::truncate_output(&text, super::truncate::DEFAULT_MAX_OUTPUT);
        Ok(ToolOutput {
            title: pattern.clone(),
            output,
            metadata: json!({ "truncated": truncated }),
        })
    }
}
