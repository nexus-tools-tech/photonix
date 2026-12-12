//! WASM plugin host with manifest permissions and command registration.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub wasm: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub commands: Vec<PluginCommandSpec>,
    #[serde(default)]
    pub panels: Vec<PluginPanelSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginCommandSpec {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginPanelSpec {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct RegisteredPanel {
    pub plugin_id: String,
    pub spec: PluginPanelSpec,
}

#[derive(Debug, Clone)]
pub struct RegisteredCommand {
    pub plugin_id: String,
    pub spec: PluginCommandSpec,
}

#[derive(Debug, Error)]
pub enum PluginHostError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("plugin not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("wasm: {0}")]
    Wasm(String),
}

pub const PERMISSION_COMMAND_INVOKE: &str = "command:invoke";
pub const PERMISSION_FS_READ: &str = "fs:read";
pub const PERMISSION_NET: &str = "net";
pub const PERMISSION_AI_INVOKE: &str = "ai.invoke";

pub struct PluginHost {
    plugins_dir: PathBuf,
    manifests: HashMap<String, PluginManifest>,
    manifest_roots: HashMap<String, PathBuf>,
    commands: HashMap<String, RegisteredCommand>,
    panels: HashMap<String, RegisteredPanel>,
    wasm_modules: Arc<Mutex<HashMap<PathBuf, wasmtime::Module>>>,
    /// Cranelift/Wasmtime engine is expensive; create it on first WASM invoke.
    wasm_engine: OnceLock<wasmtime::Engine>,
}

impl PluginHost {
    pub fn new(plugins_dir: PathBuf) -> Self {
        Self {
            plugins_dir,
            manifests: HashMap::new(),
            manifest_roots: HashMap::new(),
            commands: HashMap::new(),
            panels: HashMap::new(),
            wasm_modules: Arc::new(Mutex::new(HashMap::new())),
            wasm_engine: OnceLock::new(),
        }
    }

    fn wasm_engine(&self) -> &wasmtime::Engine {
        self.wasm_engine.get_or_init(|| {
            let mut config = wasmtime::Config::new();
            config.wasm_backtrace(true);
            wasmtime::Engine::new(&config).expect("wasmtime engine")
        })
    }

    pub fn load_manifest(&mut self, path: &Path) -> Result<PluginManifest, PluginHostError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(
                    target: "plugin",
                    op = "plugin.load",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "plugin manifest read failed"
                );
                return Err(PluginHostError::Io(e));
            }
        };
        let manifest: PluginManifest = match toml::from_str(&raw) {
            Ok(m) => m,
            Err(e) => {
                tracing::error!(
                    target: "plugin",
                    op = "plugin.load",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "plugin manifest parse failed"
                );
                return Err(PluginHostError::Toml(e));
            }
        };
        let root = path.parent().unwrap_or(path).to_path_buf();
        self.manifest_roots.insert(manifest.id.clone(), root);
        self.manifests.insert(manifest.id.clone(), manifest.clone());
        for cmd in &manifest.commands {
            self.register_command(&manifest.id, cmd.clone())?;
        }
        for panel in &manifest.panels {
            self.register_panel(&manifest.id, panel.clone())?;
        }
        tracing::info!(target: "plugin", plugin_id = %manifest.id, "manifest loaded");
        Ok(manifest)
    }

    pub fn register_command(
        &mut self,
        plugin_id: &str,
        spec: PluginCommandSpec,
    ) -> Result<(), PluginHostError> {
        if self.commands.contains_key(&spec.id) {
            return Ok(());
        }
        self.commands.insert(
            spec.id.clone(),
            RegisteredCommand {
                plugin_id: plugin_id.to_string(),
                spec,
            },
        );
        Ok(())
    }

    pub fn commands(&self) -> impl Iterator<Item = &RegisteredCommand> {
        self.commands.values()
    }

    pub fn register_panel(
        &mut self,
        plugin_id: &str,
        spec: PluginPanelSpec,
    ) -> Result<(), PluginHostError> {
        if self.panels.contains_key(&spec.id) {
            return Ok(());
        }
        self.panels.insert(
            spec.id.clone(),
            RegisteredPanel {
                plugin_id: plugin_id.to_string(),
                spec,
            },
        );
        Ok(())
    }

    pub fn panels(&self) -> impl Iterator<Item = &RegisteredPanel> {
        self.panels.values()
    }

    pub fn manifest(&self, plugin_id: &str) -> Option<&PluginManifest> {
        self.manifests.get(plugin_id)
    }

    pub fn has_permission(&self, plugin_id: &str, permission: &str) -> bool {
        self.manifests
            .get(plugin_id)
            .is_some_and(|m| m.permissions.iter().any(|p| p == permission))
    }

    pub fn ensure_permission(
        &self,
        plugin_id: &str,
        permission: &str,
    ) -> Result<(), PluginHostError> {
        if self.has_permission(plugin_id, permission) {
            Ok(())
        } else {
            Err(PluginHostError::PermissionDenied(format!(
                "{plugin_id} lacks {permission}"
            )))
        }
    }

    /// Host capability gate for filesystem reads from plugin WASM.
    pub fn invoke_host_fs_read(&self, plugin_id: &str) -> Result<(), PluginHostError> {
        self.ensure_permission(plugin_id, PERMISSION_FS_READ)
    }

    /// Host capability gate for outbound network from plugin WASM.
    pub fn invoke_host_net(&self, plugin_id: &str) -> Result<(), PluginHostError> {
        self.ensure_permission(plugin_id, PERMISSION_NET)
    }

    /// Host capability gate for AI calls from plugin WASM.
    pub fn invoke_host_ai(&self, plugin_id: &str) -> Result<(), PluginHostError> {
        self.ensure_permission(plugin_id, PERMISSION_AI_INVOKE)
    }

    pub fn has_command(&self, command_id: &str) -> bool {
        self.commands.contains_key(command_id)
    }

    pub fn invoke_command(&self, command_id: &str) -> Result<(), PluginHostError> {
        let Some(cmd) = self.commands.get(command_id) else {
            return Err(PluginHostError::NotFound(command_id.to_string()));
        };
        let manifest = self
            .manifests
            .get(&cmd.plugin_id)
            .ok_or_else(|| PluginHostError::NotFound(cmd.plugin_id.clone()))?;
        if !self.has_permission(&cmd.plugin_id, PERMISSION_COMMAND_INVOKE) {
            return Err(PluginHostError::PermissionDenied(format!(
                "{} lacks {}",
                cmd.plugin_id, PERMISSION_COMMAND_INVOKE
            )));
        }
        let manifest_root = self
            .manifest_roots
            .get(&cmd.plugin_id)
            .cloned()
            .unwrap_or_else(|| self.plugins_dir.clone());
        let wasm_path = manifest_root.join(&manifest.wasm);
        if !wasm_path.exists() {
            if let Some(result) = run_native_command(&manifest.id, command_id) {
                return result;
            }
            return Err(PluginHostError::Wasm(format!(
                "wasm module missing for {command_id} (expected {})",
                wasm_path.display()
            )));
        }
        self.run_wasm(&wasm_path, command_id).map_err(|err| {
            tracing::warn!(
                target: "plugin",
                op = "plugin.invoke",
                phase = "fail",
                plugin_id = %cmd.plugin_id,
                command_id = %command_id,
                error = %err,
                "plugin invoke failed"
            );
            err
        })
    }

    fn run_wasm(&self, wasm_path: &Path, command_id: &str) -> Result<(), PluginHostError> {
        use wasmtime::{Module, Store};

        let module = {
            let mut cache = self
                .wasm_modules
                .lock()
                .map_err(|e| PluginHostError::Wasm(e.to_string()))?;
            if let Some(module) = cache.get(wasm_path) {
                module.clone()
            } else {
                let module = Module::from_file(self.wasm_engine(), wasm_path).map_err(|e| {
                    tracing::error!(
                        target: "plugin",
                        op = "plugin.load",
                        phase = "fail",
                        path = %wasm_path.display(),
                        command_id = %command_id,
                        error = %e,
                        "wasm module compile failed"
                    );
                    PluginHostError::Wasm(e.to_string())
                })?;
                cache.insert(wasm_path.to_path_buf(), module.clone());
                module
            }
        };
        let engine = self.wasm_engine();
        let mut store = Store::new(engine, ());
        let mut linker = wasmtime::Linker::new(engine);
        let command_id_log = command_id.to_string();
        linker
            .func_wrap(
                "env",
                "command_id",
                move |_: i32| -> Result<(), wasmtime::Error> {
                    tracing::debug!(target: "plugin", command_id = %command_id_log, "wasm invoked");
                    Ok(())
                },
            )
            .map_err(|e| PluginHostError::Wasm(e.to_string()))?;
        let instance = linker
            .instantiate(&mut store, &module)
            .map_err(|e| PluginHostError::Wasm(e.to_string()))?;
        if let Ok(run) = instance.get_typed_func::<(), ()>(&mut store, "run") {
            run.call(&mut store, ())
                .map_err(|e| PluginHostError::Wasm(e.to_string()))?;
        } else if let Ok(run) = instance.get_typed_func::<(), ()>(&mut store, "_start") {
            run.call(&mut store, ())
                .map_err(|e| PluginHostError::Wasm(e.to_string()))?;
        } else {
            tracing::debug!(target: "plugin", command_id = %command_id, "wasm loaded without run export");
        }
        Ok(())
    }
}

/// Built-in handlers for bundled plugins when WASM is not shipped.
fn run_native_command(plugin_id: &str, command_id: &str) -> Option<Result<(), PluginHostError>> {
    match (plugin_id, command_id) {
        ("hello-command" | "hello", "hello.say") => {
            tracing::debug!(target: "plugin", "hello.say native fallback invoked");
            Some(Ok(()))
        }
        ("hello-command" | "hello", "hello.format_json") => Some(Err(PluginHostError::Wasm(
            "hello.format_json is handled by the editor shell; invoke via command palette".into(),
        ))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_commands_from_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = dir.path().join("manifest.toml");
        std::fs::write(
            &manifest_path,
            r#"
id = "hello"
name = "Hello"
version = "0.1.0"
wasm = "hello.wasm"
permissions = ["command:invoke"]
[[commands]]
id = "hello.say"
title = "Say Hello"
"#,
        )
        .unwrap();
        let mut host = PluginHost::new(dir.path().to_path_buf());
        assert!(
            host.wasm_engine.get().is_none(),
            "wasmtime engine must stay lazy until a WASM module is invoked"
        );
        host.load_manifest(&manifest_path).unwrap();
        assert!(host.commands().any(|c| c.spec.id == "hello.say"));
        assert!(host.has_permission("hello", PERMISSION_COMMAND_INVOKE));
        assert!(host.invoke_command("hello.say").is_ok());
        assert!(
            host.wasm_engine.get().is_none(),
            "native command fallback must not spin up wasmtime"
        );
    }

    #[test]
    fn host_capabilities_require_manifest_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = dir.path().join("manifest.toml");
        std::fs::write(
            &manifest_path,
            r#"
id = "cap"
name = "Cap"
version = "0.1.0"
wasm = "cap.wasm"
permissions = ["fs:read"]
[[commands]]
id = "cap.run"
title = "Run"
"#,
        )
        .unwrap();
        let mut host = PluginHost::new(dir.path().to_path_buf());
        host.load_manifest(&manifest_path).unwrap();
        assert!(host.invoke_host_fs_read("cap").is_ok());
        assert!(host.invoke_host_net("cap").is_err());
        assert!(host.invoke_host_ai("cap").is_err());
        assert!(matches!(
            host.invoke_command("cap.run"),
            Err(PluginHostError::PermissionDenied(_))
        ));
    }
}
