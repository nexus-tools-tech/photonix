use async_trait::async_trait;
use serde_json::{json, Value};

use super::{permission_ask, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct DeleteTool;

#[async_trait]
impl WorkspaceTool for DeleteTool {
    fn id(&self) -> &'static str {
        "delete"
    }

    fn description(&self) -> &str {
        "Move a file to workspace trash (.photonix/trash). Requires user permission."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "File to delete" }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let path_str = require_str(&args, "path")?;
        let path = std::path::Path::new(&path_str);
        let rel = path.file_name().and_then(|n| n.to_str()).unwrap_or("*");
        permission_ask(
            ctx,
            "delete",
            vec![rel.into()],
            self.id(),
            "",
            json!({ "path": path_str }),
        )?;
        let trash_path = ctx.host.trash(path)?;
        Ok(ToolOutput {
            title: path_str.clone(),
            output: format!("Moved to trash: {}", trash_path.display()),
            metadata: json!({ "path": path_str, "trash": trash_path.display().to_string() }),
        })
    }
}
