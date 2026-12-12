use async_trait::async_trait;
use serde_json::{json, Value};

use super::{permission_ask, require_str, ToolCtx, ToolError, ToolOutput, WorkspaceTool};

pub struct SkillInvokeTool;

fn sibling_files(skill_md: &std::path::Path) -> Vec<String> {
    let Some(dir) = skill_md.parent() else {
        return Vec::new();
    };
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "SKILL.md")
        .collect();
    names.sort();
    names
}

#[async_trait]
impl WorkspaceTool for SkillInvokeTool {
    fn id(&self) -> &'static str {
        "skill"
    }

    fn description(&self) -> &str {
        "Load a specialized skill by name. Skills provide domain-specific instructions for tasks."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "Skill name from available skills list" }
            },
            "required": ["name"]
        })
    }

    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError> {
        let name = require_str(&args, "name")?;
        permission_ask(
            ctx,
            "skill",
            vec![name.clone()],
            self.id(),
            "",
            json!({ "name": name }),
        )?;
        let skill = ctx.skills.get(&name).ok_or_else(|| {
            let available: Vec<_> = ctx.skills.names();
            ToolError::Failed(format!(
                "Skill \"{name}\" not found. Available: {}",
                if available.is_empty() {
                    "none".into()
                } else {
                    available.join(", ")
                }
            ))
        })?;
        let files = sibling_files(&skill.location);
        let files_line = if files.is_empty() {
            "(no additional files in skill directory)".to_string()
        } else {
            files.join(", ")
        };
        let output = format!(
            "<skill_content name=\"{}\">\n{}\n</skill_content>\n\n<skill_files>\n{}\n</skill_files>",
            skill.name, skill.content, files_line
        );
        Ok(ToolOutput {
            title: format!("Loaded skill: {}", skill.name),
            output,
            metadata: json!({ "name": skill.name, "location": skill.location, "skill_files": files }),
        })
    }
}
