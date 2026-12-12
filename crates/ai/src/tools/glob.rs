use async_trait::async_trait;
use serde_json::{json, Value};

use super::{permission_ask, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct GlobTool;

#[async_trait]
impl WorkspaceTool for GlobTool {
    fn id(&self) -> &'static str {
        "glob"
    }

    fn description(&self) -> &str {
        "Find files in the workspace matching a glob pattern (e.g. **/*.md)."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Glob pattern" }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let pattern = require_str(&args, "pattern")?;
        permission_ask(
            ctx,
            "read",
            vec!["*".into()],
            self.id(),
            "",
            json!({ "pattern": pattern }),
        )?;
        let paths = ctx.host.glob(&pattern)?;
        let listing: Vec<String> = paths
            .iter()
            .map(|p| p.display().to_string().replace('\\', "/"))
            .collect();
        let output = listing.join("\n");
        let (output, truncated) =
            super::truncate::truncate_output(&output, super::truncate::DEFAULT_MAX_OUTPUT);
        Ok(ToolOutput {
            title: pattern.clone(),
            output,
            metadata: json!({ "count": paths.len(), "truncated": truncated }),
        })
    }
}
