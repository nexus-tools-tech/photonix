//! HTTPS URL validation and host allow-list for update feeds.

use std::sync::OnceLock;

const DEFAULT_OSS_UPDATE_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

static EXTRA_ALLOWED_HOSTS: OnceLock<Vec<String>> = OnceLock::new();

/// Register additional HTTPS hostnames allowed for update feeds and assets
/// (used by first-party packaged distributions at startup).
pub fn register_allowed_update_hosts(hosts: &[&str]) {
    let list: Vec<String> = hosts
        .iter()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .collect();
    let _ = EXTRA_ALLOWED_HOSTS.set(list);
}

fn is_allowed_update_host(host: &str) -> bool {
    if DEFAULT_OSS_UPDATE_HOSTS
        .iter()
        .any(|h| host.eq_ignore_ascii_case(h))
    {
        return true;
    }

    if let Some(registered) = EXTRA_ALLOWED_HOSTS.get() {
        if registered.iter().any(|allowed| host.eq_ignore_ascii_case(allowed)) {
            return true;
        }
    }

    if let Some(compile_hosts) = option_env!("PHOTONIX_UPDATE_ALLOWED_HOSTS") {
        if compile_hosts
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|allowed| host.eq_ignore_ascii_case(allowed))
        {
            return true;
        }
    }

    if let Ok(extra) = std::env::var("PHOTONIX_UPDATE_ALLOWED_HOSTS") {
        if extra
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|allowed| host.eq_ignore_ascii_case(allowed))
        {
            return true;
        }
    }

    if let Some(compile_base) = option_env!("PHOTONIX_RELEASE_BASE") {
        if let Ok(parsed) = reqwest::Url::parse(compile_base.trim()) {
            if parsed.host_str().is_some_and(|h| host.eq_ignore_ascii_case(h)) {
                return true;
            }
        }
    }

    if let Some(registered_url) = crate::registered_manifest_url() {
        if let Ok(parsed) = reqwest::Url::parse(registered_url.trim()) {
            if parsed.host_str().is_some_and(|h| host.eq_ignore_ascii_case(h)) {
                return true;
            }
        }
    }

    if let Ok(base) = std::env::var("PHOTONIX_UPDATE_BASE") {
        if let Ok(parsed) = reqwest::Url::parse(base.trim()) {
            if parsed.host_str().is_some_and(|h| host.eq_ignore_ascii_case(h)) {
                return true;
            }
        }
    }

    false
}

pub fn validate_update_url(url: &str, context: &str) -> anyhow::Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(|_| anyhow::anyhow!("invalid {context} URL"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("missing host in {context} URL"))?;

    if is_loopback_host(host) {
        anyhow::ensure!(
            parsed.scheme() == "http" || parsed.scheme() == "https",
            "unsupported scheme for loopback {context} URL"
        );
        return Ok(());
    }

    anyhow::ensure!(
        parsed.scheme() == "https",
        "insecure {context} URL rejected (https required)"
    );

    if is_allowed_update_host(host) {
        return Ok(());
    }

    anyhow::bail!("host not allowed for {context}: {host}");
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

pub fn url_host_for_log(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::env;

    #[test]
    fn rejects_unknown_https_host() {
        let _lock = env::lock();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
        std::env::remove_var("PHOTONIX_UPDATE_BASE");
        assert!(validate_update_url("https://evil.example/latest.json", "manifest").is_err());
    }

    #[test]
    fn allows_loopback_http() {
        let _lock = env::lock();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
        assert!(validate_update_url("http://127.0.0.1:8080/latest.json", "manifest").is_ok());
    }

    #[test]
    fn allows_github_releases_host() {
        assert!(validate_update_url(
            "https://github.com/nexus-tools-tech/photonix/releases/latest/download/latest.json",
            "manifest"
        )
        .is_ok());
    }

    #[test]
    fn rejects_unlisted_external_host() {
        std::env::remove_var("PHOTONIX_UPDATE_BASE");
        assert!(
            validate_update_url("https://untrusted.example.invalid/stream", "manifest")
                .is_err()
        );
    }
}
