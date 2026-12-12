use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::errors::{DOWNLOAD_HTTP, DOWNLOAD_SIZE, SHA256_MISMATCH};
use crate::manifest::ReleaseAsset;
use crate::url::{url_host_for_log, validate_update_url};

pub async fn download_asset(
    asset: &ReleaseAsset,
    work_dir: &Path,
    mut on_progress: impl FnMut(Option<u8>),
) -> anyhow::Result<PathBuf> {
    validate_update_url(&asset.url, "asset")?;

    let client = reqwest::Client::builder()
        .user_agent(format!(
            "Photonix/{}",
            crate::version::current_app_version()
        ))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    photonix_logging::px_info!(
        target: "update",
        op = "update.download",
        phase = "start",
        host = %url_host_for_log(&asset.url),
        kind = %asset.kind,
        "downloading update asset"
    );

    let ext = match asset.kind.as_str() {
        "portable-zip" => "zip",
        "nsis" => "exe",
        "macos-app" => "tar.gz",
        "appimage" => "AppImage",
        _ => "bin",
    };
    let dest = work_dir.join(format!("download.{ext}"));
    let part = work_dir.join(format!("download.{ext}.part"));

    if dest.exists() {
        let _ = tokio::fs::remove_file(&dest).await;
    }

    let mut attempts = 0;
    let result = loop {
        attempts += 1;

        let mut resume_from = 0u64;
        if part.exists() {
            if let Ok(meta) = tokio::fs::metadata(&part).await {
                let len = meta.len();
                if let Some(expected_size) = asset.size {
                    if len < expected_size {
                        resume_from = len;
                    } else {
                        let _ = tokio::fs::remove_file(&part).await;
                    }
                } else if len > 0 {
                    resume_from = len;
                }
            }
        }

        let mut req = client.get(&asset.url);
        if resume_from > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={resume_from}-"));
        }

        let send_res = req.send().await;
        let response = match send_res {
            Ok(resp) => {
                if resp.status().is_server_error() && attempts < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(500 * (1 << attempts))).await;
                    continue;
                }
                resp
            }
            Err(err) if (err.is_connect() || err.is_timeout()) && attempts < 3 => {
                tokio::time::sleep(std::time::Duration::from_millis(500 * (1 << attempts))).await;
                continue;
            }
            Err(err) => break Err(anyhow::anyhow!("{DOWNLOAD_HTTP}: {err}")),
        };

        let status = response.status();
        let is_partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !status.is_success() && !is_partial {
            break Err(anyhow::anyhow!("{DOWNLOAD_HTTP}: HTTP {status}"));
        }

        let (mut file, mut downloaded, mut hasher) = if is_partial && resume_from > 0 {
            let mut existing = tokio::fs::File::open(&part).await?;
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 64 * 1024];
            let mut read_total = 0u64;
            loop {
                let n = existing.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                read_total += n as u64;
            }
            drop(existing);

            let f = tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .await?;
            (f, read_total, h)
        } else {
            let f = tokio::fs::File::create(&part).await?;
            (f, 0u64, Sha256::new())
        };

        let total = if is_partial {
            response
                .content_length()
                .map(|rem| resume_from + rem)
                .or(asset.size.filter(|s| *s > 0))
        } else {
            response
                .content_length()
                .filter(|t| *t > 0)
                .or(asset.size.filter(|s| *s > 0))
        };

        let mut last_pct: Option<u8> = None;
        let mut stream_err = None;
        let mut mut_resp = response;

        while let Ok(Some(chunk)) = mut_resp.chunk().await {
            hasher.update(&chunk);
            if let Err(e) = file.write_all(&chunk).await {
                stream_err = Some(anyhow::Error::from(e));
                break;
            }
            downloaded += chunk.len() as u64;
            if let Some(total) = total {
                let pct = ((downloaded as f64 / total as f64) * 100.0).min(100.0) as u8;
                if last_pct != Some(pct) {
                    last_pct = Some(pct);
                    on_progress(Some(pct));
                }
            }
        }

        if let Some(err) = stream_err {
            if attempts < 3 {
                tokio::time::sleep(std::time::Duration::from_millis(500 * (1 << attempts))).await;
                continue;
            }
            break Err(err);
        }

        if let Err(e) = file.flush().await {
            break Err(anyhow::Error::from(e));
        }
        drop(file);

        on_progress(Some(100));

        if let Some(expected_size) = asset.size {
            if downloaded != expected_size {
                let _ = tokio::fs::remove_file(&part).await;
                break Err(anyhow::anyhow!(
                    "{DOWNLOAD_SIZE}: expected {expected_size} bytes, got {downloaded}"
                ));
            }
        }

        let digest = hex::encode(hasher.finalize());
        let expected = asset.sha256.to_ascii_lowercase();
        if digest != expected {
            let _ = tokio::fs::remove_file(&part).await;
            break Err(anyhow::anyhow!(
                "{SHA256_MISMATCH}: expected {expected}, got {digest}"
            ));
        }

        tokio::fs::rename(&part, &dest).await?;
        break Ok(());
    };

    if result.is_err() {
        let _ = tokio::fs::remove_file(&dest).await;
        let _ = tokio::fs::remove_file(&part).await;
        return result.map(|_| dest);
    }

    photonix_logging::px_info!(
        target: "update",
        op = "update.download",
        phase = "ok",
        host = %url_host_for_log(&asset.url),
        "update asset verified"
    );

    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::env;

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn rejects_bad_sha256_over_loopback() {
        let _lock = env::lock();
        std::env::set_var("PHOTONIX_UPDATE_SKIP_VERIFY", "1");
        let body = b"not-a-real-zip";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        let asset = crate::manifest::ReleaseAsset {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            kind: "portable-zip".into(),
            url: format!("http://127.0.0.1:{port}/bad.zip"),
            sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
            size: Some(body.len() as u64),
        };
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("download.zip");
        let err = download_asset(&asset, dir.path(), |_| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains(SHA256_MISMATCH), "{err}");
        assert!(!dest.exists());
        handle.join().unwrap();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn rejects_size_mismatch_and_deletes_partial() {
        let _lock = env::lock();
        std::env::set_var("PHOTONIX_UPDATE_SKIP_VERIFY", "1");
        let body = b"1234567890";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        let asset = crate::manifest::ReleaseAsset {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            kind: "portable-zip".into(),
            url: format!("http://127.0.0.1:{port}/sized.zip"),
            sha256: hex::encode(Sha256::digest(body)),
            size: Some(999),
        };
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("download.zip");
        let err = download_asset(&asset, dir.path(), |_| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains(DOWNLOAD_SIZE), "{err}");
        assert!(!dest.exists());
        handle.join().unwrap();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn resumes_partial_download_with_range_header() {
        let _lock = env::lock();
        std::env::set_var("PHOTONIX_UPDATE_SKIP_VERIFY", "1");
        let full_body = b"hello world from photonix auto-update";
        let prefix = &full_body[..11];
        let suffix = &full_body[11..];

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("bytes=11-") {
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 11-{}/{}\r\n\r\n",
                        suffix.len(),
                        full_body.len() - 1,
                        full_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(suffix);
                } else {
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", full_body.len());
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(full_body);
                }
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("download.zip.part");
        std::fs::write(&part, prefix).unwrap();

        let asset = crate::manifest::ReleaseAsset {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            kind: "portable-zip".into(),
            url: format!("http://127.0.0.1:{port}/resumed.zip"),
            sha256: hex::encode(Sha256::digest(full_body)),
            size: Some(full_body.len() as u64),
        };

        let dest = download_asset(&asset, dir.path(), |_| {})
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), full_body);
        assert!(!part.exists());
        handle.join().unwrap();
        std::env::remove_var("PHOTONIX_UPDATE_SKIP_VERIFY");
    }
}
