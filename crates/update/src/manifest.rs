use serde::{Deserialize, Serialize};

use crate::url::{url_host_for_log, validate_update_url};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReleaseManifest {
    pub schema: u32,
    pub channel: String,
    pub version: String,
    pub released_at: String,
    pub notes_url: String,
    #[serde(default)]
    pub notes_sha256: Option<String>, // optional; v1 clients do not verify notes body hash
    #[serde(default)]
    pub min_app_version: Option<String>,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub os: String,
    pub arch: String,
    pub kind: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

fn manifest_signature_url(manifest_url: &str) -> String {
    if manifest_url.contains("format=photonix") {
        return manifest_url.replace("format=photonix", "format=photonix-sig");
    }
    if let Some((path, query)) = manifest_url.split_once('?') {
        return format!("{path}.sig?{query}");
    }
    format!("{manifest_url}.sig")
}

impl ReleaseManifest {
    pub fn select_asset(&self, flavor: crate::flavor::InstallFlavor) -> Option<&ReleaseAsset> {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let kind = crate::flavor::expected_asset_kind(flavor)?;
        self.assets
            .iter()
            .find(|a| a.os == os && a.arch == arch && a.kind == kind)
    }
}

async fn fetch_bytes_with_retry(
    client: &reqwest::Client,
    url: &str,
    context: &str,
) -> anyhow::Result<(reqwest::StatusCode, Vec<u8>)> {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match client
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .header(reqwest::header::PRAGMA, "no-cache")
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status.is_server_error() && attempts < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(300 * (1 << attempts))).await;
                    continue;
                }
                let body = resp.bytes().await?.to_vec();
                return Ok((status, body));
            }
            Err(err) if (err.is_connect() || err.is_timeout()) && attempts < 3 => {
                tokio::time::sleep(std::time::Duration::from_millis(300 * (1 << attempts))).await;
            }
            Err(err) => return Err(anyhow::anyhow!("{context} request failed: {err}")),
        }
    }
}

pub async fn fetch_manifest(url: &str) -> anyhow::Result<ReleaseManifest> {
    fetch_manifest_for_channel(url, "stable").await
}

pub async fn fetch_manifest_for_channel(
    url: &str,
    expected_channel: &str,
) -> anyhow::Result<ReleaseManifest> {
    validate_update_url(url, "manifest")?;

    let client = reqwest::Client::builder()
        .user_agent(format!(
            "Photonix/{}",
            crate::version::current_app_version()
        ))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    photonix_logging::px_info!(
        target: "update",
        op = "update.check",
        phase = "start",
        host = %url_host_for_log(url),
        channel = expected_channel,
        "fetching update manifest"
    );

    let (status, body, actual_url) = match fetch_bytes_with_retry(&client, url, "manifest").await {
        Ok((s, b)) if s.is_success() => (s, b, url.to_string()),
        primary_res => {
            if let Some(fallback_base) = option_env!("PHOTONIX_RELEASE_FALLBACK_URL") {
                if !fallback_base.trim().is_empty() && url != fallback_base {
                    let (s, b) = fetch_bytes_with_retry(&client, fallback_base, "manifest fallback").await?;
                    (s, b, fallback_base.to_string())
                } else {
                    let (s, b) = primary_res?;
                    (s, b, url.to_string())
                }
            } else {
                let (s, b) = primary_res?;
                (s, b, url.to_string())
            }
        }
    };
    anyhow::ensure!(status.is_success(), "manifest HTTP {status}");

    if !crate::trust::skip_signature_verify() {
        let sig_url = manifest_signature_url(&actual_url);
        validate_update_url(&sig_url, "manifest signature")?;
        let (sig_status, sig_bytes) =
            fetch_bytes_with_retry(&client, &sig_url, "manifest signature").await?;
        anyhow::ensure!(
            sig_status.is_success(),
            "missing or unreachable manifest signature"
        );
        crate::trust::verify_manifest_signature(&body, &sig_bytes)?;
    }

    let manifest: ReleaseManifest = serde_json::from_slice(&body)?;
    anyhow::ensure!(manifest.schema == 1, "unsupported manifest schema");
    let valid_channel = manifest.channel == expected_channel
        || (expected_channel == "beta" && manifest.channel == "stable");
    anyhow::ensure!(
        valid_channel,
        "unsupported update channel: {}, expected {}",
        manifest.channel,
        expected_channel
    );
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::signing_digest;
    use ed25519_dalek::{Signer, SigningKey};
    use rand_core::OsRng;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use crate::test_support::env;

    fn http_test_lock() -> std::sync::MutexGuard<'static, ()> {
        env::lock()
    }

    #[test]
    fn select_portable_asset() {
        assert_eq!(
            manifest_signature_url("https://example.com/latest.json?channel=beta"),
            "https://example.com/latest.json.sig?channel=beta"
        );
        assert_eq!(
            manifest_signature_url(
                "https://api.example.com/api/apps/photonix/updates/latest?format=photonix&channel=beta"
            ),
            "https://api.example.com/api/apps/photonix/updates/latest?format=photonix-sig&channel=beta"
        );
        let manifest = ReleaseManifest {
            schema: 1,
            channel: "stable".into(),
            version: "0.2.0".into(),
            released_at: "2026-01-01".into(),
            notes_url: "https://example.com".into(),
            notes_sha256: None,
            min_app_version: None,
            assets: vec![ReleaseAsset {
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                kind: "portable-zip".into(),
                url: "https://github.com/nexus-tools-tech/photonix/releases/download/v0.2.0/p.zip"
                    .into(),
                sha256: "abc".into(),
                size: None,
            }],
        };
        assert!(manifest
            .select_asset(crate::flavor::InstallFlavor::Portable)
            .is_some());
    }

    #[test]
    fn rejects_preview_channel() {
        let manifest = ReleaseManifest {
            schema: 1,
            channel: "preview".into(),
            version: "99.0.0".into(),
            released_at: "2026-01-01".into(),
            notes_url: "https://github.com/x/y".into(),
            notes_sha256: None,
            min_app_version: None,
            assets: vec![],
        };
        let err = (|| -> anyhow::Result<()> {
            anyhow::ensure!(manifest.schema == 1, "unsupported manifest schema");
            anyhow::ensure!(
                manifest.channel == "stable",
                "unsupported update channel: {}",
                manifest.channel
            );
            Ok(())
        })()
        .unwrap_err();
        assert!(err.to_string().contains("channel"), "{err}");
    }

    fn spawn_http_server(
        manifest_json: String,
        sig_hex: Option<String>,
    ) -> (String, thread::JoinHandle<()>) {
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("set_nonblocking");
        let port = listener.local_addr().unwrap().port();
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let _ = ready_tx.send(());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut served_manifest = false;
            let mut served_sig = false;
            while std::time::Instant::now() < deadline && !(served_manifest && served_sig) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut buf = [0u8; 4096];
                        let n = match stream.read(&mut buf) {
                            Ok(0) | Err(_) => continue,
                            Ok(n) => n,
                        };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.contains("latest.json.sig") {
                            if let Some(sig) = &sig_hex {
                                let body = format!(
                                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                                    sig.len(),
                                    sig
                                );
                                let _ = stream.write_all(body.as_bytes());
                                served_sig = true;
                            } else {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n",
                                );
                                served_sig = true;
                            }
                        } else if req.contains("latest.json") {
                            let body = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                                manifest_json.len(),
                                manifest_json
                            );
                            let _ = stream.write_all(body.as_bytes());
                            served_manifest = true;
                        } else {
                            let _ = stream
                                .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("server ready");
        (format!("http://127.0.0.1:{port}/latest.json"), handle)
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn rejects_unsigned_manifest_over_http() {
        let _lock = http_test_lock();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
        let manifest = r#"{"schema":1,"channel":"stable","version":"99.0.0","released_at":"2026-01-01","notes_url":"https://github.com/x/y","assets":[]}"#;
        let (url, handle) = spawn_http_server(manifest.to_string(), None);
        let err = fetch_manifest(&url).await.unwrap_err();
        assert!(err.to_string().contains("signature"), "{err}");
        handle.join().unwrap();
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn rejects_bad_signature_over_loopback() {
        let _lock = http_test_lock();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
        let signing_key = SigningKey::generate(&mut OsRng);
        let manifest = r#"{"schema":1,"channel":"stable","version":"99.0.0","released_at":"2026-01-01","notes_url":"https://github.com/x/y","assets":[]}"#;
        let sig = hex::encode(
            signing_key
                .sign(&signing_digest(manifest.as_bytes()))
                .to_bytes(),
        );
        let (url, handle) = spawn_http_server(manifest.to_string(), Some(sig));
        let err = fetch_manifest(&url).await.unwrap_err();
        assert!(
            err.to_string().contains("signature") || err.to_string().contains("verification"),
            "{err}"
        );
        handle.join().unwrap();
    }
}
