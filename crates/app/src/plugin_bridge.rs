//! WASM plugin host bridge — loads manifests and registers palette commands.
//!
//! Plugin UI must consume [`crate::ui::plugin_token`]; never hardcode colors.

use std::path::PathBuf;
use std::sync::Arc;

use photonix_i18n::translate;
use photonix_plugin_host::{PluginHost, RegisteredCommand};
use photonix_settings::user_config_dir;

/// Resolve a manifest command title: `title` may be an i18n key (`plugin.*`).
pub fn localize_plugin_title(title: &str) -> String {
    if title.contains('.') {
        if let Ok(text) = translate(title, &[]) {
            return text;
        }
    }
    title.to_string()
}

#[derive(Clone)]
pub struct PluginBridge {
    host: Arc<PluginHost>,
}

impl PluginBridge {
    pub fn empty() -> Self {
        Self {
            host: Arc::new(PluginHost::new(plugins_dir())),
        }
    }

    pub fn load_from_config() -> Self {
        let dir = plugins_dir();
        let mut host = PluginHost::new(dir.clone());
        load_manifests_from(&mut host, &dir);
        if let Some(config) = user_config_dir() {
            let user_plugins = config.join("plugins");
            if user_plugins != dir {
                load_manifests_from(&mut host, &user_plugins);
            }
        }
        Self {
            host: Arc::new(host),
        }
    }

    pub fn commands(&self) -> impl Iterator<Item = &RegisteredCommand> {
        self.host.commands()
    }

    pub fn has_command(&self, command_id: &str) -> bool {
        self.host.has_command(command_id)
    }

    pub async fn invoke_async(
        &self,
        command_id: &str,
    ) -> Result<(), photonix_plugin_host::PluginHostError> {
        let host = self.host.clone();
        let id = command_id.to_string();
        crate::async_util::run_blocking(move || host.invoke_command(&id)).await
    }
}

fn load_manifests_from(host: &mut PluginHost, dir: &PathBuf) {
    if !dir.is_dir() {
        return;
    }
    if let Ok(read) = std::fs::read_dir(dir) {
        for entry in read.flatten() {
            let manifest = entry.path().join("manifest.toml");
            if manifest.is_file() {
                let _ = host.load_manifest(&manifest);
            }
        }
    }
}

fn plugins_dir() -> PathBuf {
    let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    if bundled.is_dir() {
        return bundled;
    }
    user_config_dir()
        .map(|d| d.join("plugins"))
        .unwrap_or_else(|| PathBuf::from("plugins"))
}
