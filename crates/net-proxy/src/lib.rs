//! System HTTP/SOCKS proxy detection for outbound BYOK AI requests.

use std::sync::Mutex;
use std::time::{Duration, Instant};

static PROXY_CACHE: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
const PROXY_CACHE_TTL: Duration = Duration::from_secs(60);

/// Get system proxy URL if configured, cached for 60 seconds.
pub fn get_system_proxy_url() -> Option<String> {
    if let Ok(guard) = PROXY_CACHE.lock() {
        if let Some((cached_at, ref url)) = *guard {
            if cached_at.elapsed() < PROXY_CACHE_TTL {
                return url.clone();
            }
        }
    }

    let detected = detect_system_proxy();
    if let Ok(mut guard) = PROXY_CACHE.lock() {
        *guard = Some((Instant::now(), detected.clone()));
    }
    detected
}

pub fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let servers: Vec<&str> = raw
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if servers.is_empty() {
        return None;
    }
    for prefix in &["https=", "http="] {
        if let Some(entry) = servers.iter().find(|s| s.starts_with(prefix)) {
            let addr = entry.trim_start_matches(prefix).trim();
            if !addr.is_empty() {
                return Some(addr.to_string());
            }
        }
    }
    let first = servers[0];
    if let Some((_, addr)) = first.split_once('=') {
        let trimmed = addr.trim();
        if !trimmed.is_empty() {
            Some(trimmed.to_string())
        } else {
            None
        }
    } else {
        Some(first.to_string())
    }
}

fn detect_system_proxy() -> Option<String> {
    for var in &[
        "ALL_PROXY",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "all_proxy",
        "https_proxy",
        "http_proxy",
    ] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let url = if trimmed.starts_with("http://")
                    || trimmed.starts_with("https://")
                    || trimmed.starts_with("socks5://")
                {
                    trimmed.to_string()
                } else {
                    format!("http://{trimmed}")
                };
                tracing::info!(target: "net_proxy", "detect_system_proxy: env {var} = {url}");
                return Some(url);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        #[link(name = "advapi32")]
        extern "system" {
            fn RegOpenKeyExW(
                hKey: isize,
                lpSubKey: *const u16,
                ulOptions: u32,
                samDesired: u32,
                phkResult: *mut isize,
            ) -> i32;
            fn RegQueryValueExW(
                hKey: isize,
                lpValueName: *const u16,
                lpReserved: *mut u32,
                lpType: *mut u32,
                lpData: *mut u8,
                lpcbData: *mut u32,
            ) -> i32;
            fn RegCloseKey(hKey: isize) -> i32;
        }

        const HKEY_CURRENT_USER: isize = -2147483647i32 as isize;
        const KEY_QUERY_VALUE: u32 = 0x0001;

        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
                .encode_utf16()
                .collect();
        let enable_name: Vec<u16> = "ProxyEnable\0".encode_utf16().collect();
        let server_name: Vec<u16> = "ProxyServer\0".encode_utf16().collect();

        unsafe {
            let mut hkey: isize = 0;
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            ) == 0
            {
                let mut proxy_enabled = false;
                let mut val: u32 = 0;
                let mut val_size: u32 = std::mem::size_of::<u32>() as u32;
                let mut val_type: u32 = 0;
                if RegQueryValueExW(
                    hkey,
                    enable_name.as_ptr(),
                    std::ptr::null_mut(),
                    &mut val_type,
                    &mut val as *mut u32 as *mut u8,
                    &mut val_size,
                ) == 0
                {
                    proxy_enabled = val != 0;
                }

                let mut proxy_server = None;
                if proxy_enabled {
                    let mut buf = [0u16; 512];
                    let mut buf_size: u32 = (buf.len() * 2) as u32;
                    if RegQueryValueExW(
                        hkey,
                        server_name.as_ptr(),
                        std::ptr::null_mut(),
                        &mut val_type,
                        buf.as_mut_ptr() as *mut u8,
                        &mut buf_size,
                    ) == 0
                    {
                        let len = (buf_size / 2) as usize;
                        let slice = if len > 0 && buf[len - 1] == 0 {
                            &buf[..len - 1]
                        } else {
                            &buf[..len]
                        };
                        let server_str = String::from_utf16_lossy(slice);
                        if let Some(parsed) = parse_windows_proxy_server(&server_str) {
                            proxy_server = Some(parsed);
                        }
                    }
                }
                RegCloseKey(hkey);

                if let Some(server) = proxy_server {
                    let url = if server.starts_with("http://")
                        || server.starts_with("https://")
                        || server.starts_with("socks5://")
                    {
                        server
                    } else {
                        format!("http://{server}")
                    };
                    tracing::info!(
                        target: "net_proxy",
                        "detect_system_proxy: windows registry proxy configured = {url}"
                    );
                    return Some(url);
                }
            }
        }
        tracing::info!(target: "net_proxy", "detect_system_proxy: no proxy configured");
        None
    }

    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_windows_proxy_server() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:10001"),
            Some("127.0.0.1:10001".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:10001;https=127.0.0.1:10001"),
            Some("127.0.0.1:10001".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:1080"),
            Some("127.0.0.1:1080".to_string())
        );
        assert_eq!(parse_windows_proxy_server(""), None);
    }
}
