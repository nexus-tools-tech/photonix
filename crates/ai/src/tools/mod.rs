//! Individual workspace tools.

mod delete;
mod edit;
mod glob;
mod grep;
mod read;
mod skill_tool;
mod write;

pub use delete::DeleteTool;
pub use edit::EditTool;
pub use glob::GlobTool;
pub use grep::GrepTool;
pub use read::ReadTool;
pub use skill_tool::SkillInvokeTool;
pub use write::WriteTool;

use async_trait::async_trait;
use serde_json::Value;
use thiserror::Error;

use crate::permission::{PermissionAction, PermissionError, PermissionGate, PermissionRequest};
use crate::skill::SkillCatalog;
use crate::tools::host::ToolHost;

pub mod host;
pub mod truncate;

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    #[error("permission: {0}")]
    Permission(#[from] PermissionError),
    #[error("host: {0}")]
    Host(#[from] crate::tools::host::HostError),
    #[error("{0}")]
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub title: String,
    pub output: String,
    pub metadata: Value,
}

pub struct ToolCtx<'a> {
    pub gate: &'a PermissionGate,
    pub host: &'a dyn ToolHost,
    pub skills: &'a SkillCatalog,
    pub ask: &'a (dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError>
             + Send
             + Sync),
}

pub use crate::permission::PermissionDecision;

#[async_trait]
pub trait WorkspaceTool: Send + Sync {
    fn id(&self) -> &'static str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> Value;
    async fn execute(&self, args: Value, ctx: &ToolCtx<'_>) -> Result<ToolOutput, ToolError>;
}

#[derive(Default)]
pub struct ToolRegistry {
    tools: Vec<Box<dyn WorkspaceTool>>,
}

impl ToolRegistry {
    pub fn empty() -> Self {
        Self::default()
    }
    pub fn workspace_default() -> Self {
        let mut reg = Self { tools: Vec::new() };
        reg.register(ReadTool);
        reg.register(GlobTool);
        reg.register(GrepTool);
        reg.register(WriteTool);
        reg.register(EditTool);
        reg.register(DeleteTool);
        reg.register(SkillInvokeTool);
        reg
    }

    pub fn register<T: WorkspaceTool + 'static>(&mut self, tool: T) {
        self.tools.push(Box::new(tool));
    }

    pub fn specs(&self) -> Vec<crate::agent::ToolSpec> {
        self.tools
            .iter()
            .map(|t| crate::agent::ToolSpec {
                name: t.id().to_string(),
                description: t.description().to_string(),
                parameters: t.parameters_schema(),
            })
            .collect()
    }

    pub fn get(&self, name: &str) -> Option<&dyn WorkspaceTool> {
        self.tools
            .iter()
            .find(|t| t.id() == name)
            .map(|t| t.as_ref())
    }

    pub async fn execute(
        &self,
        name: &str,
        args: Value,
        ctx: &ToolCtx<'_>,
    ) -> Result<ToolOutput, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::Failed(format!("unknown tool: {name}")))?;
        tool.execute(args, ctx).await
    }
}

pub(crate) fn require_str(args: &Value, key: &str) -> Result<String, ToolError> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| ToolError::InvalidArgs(format!("missing or invalid `{key}`")))
}

pub(crate) fn require_path(args: &Value) -> Result<String, ToolError> {
    require_str(args, "path")
        .or_else(|_| require_str(args, "file_path"))
        .or_else(|_| require_str(args, "file"))
        .or_else(|_| require_str(args, "filepath"))
        .or_else(|_| require_str(args, "target_file"))
        .map_err(|_| {
            ToolError::InvalidArgs(
                "missing or invalid target file path (expected parameter 'path', e.g. path: \"filename.md\")".to_string(),
            )
        })
}

pub(crate) fn permission_ask(
    ctx: &ToolCtx<'_>,
    permission: &str,
    patterns: Vec<String>,
    tool_name: &str,
    call_id: &str,
    metadata: Value,
) -> Result<(), ToolError> {
    match ctx.gate.check_or_need_ask(permission, &patterns) {
        Ok(()) => return Ok(()),
        Err(PermissionAction::Deny) => return Err(PermissionError::Denied.into()),
        Err(PermissionAction::Ask) => {}
        Err(PermissionAction::Allow) => return Ok(()),
    }
    let req = PermissionRequest::new(permission, patterns.clone(), tool_name, call_id, metadata);
    match (ctx.ask)(req)? {
        PermissionDecision::Once => Ok(()),
        PermissionDecision::Always => {
            for pat in patterns {
                ctx.gate.remember_always(permission, &pat);
            }
            Ok(())
        }
        PermissionDecision::Reject => Err(PermissionError::Rejected.into()),
    }
}
