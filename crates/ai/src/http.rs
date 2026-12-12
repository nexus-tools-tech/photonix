//! Shared reqwest client builder wired to `photonix-net-proxy`.

/// Build a reqwest client configured with detected system HTTP/SOCKS proxy (if any).
pub fn build_http_client() -> reqwest::Client {
    let mut builder = reqwest::Client::builder();
    if let Some(proxy_url) = photonix_net_proxy::get_system_proxy_url() {
        match reqwest::Proxy::all(&proxy_url) {
            Ok(proxy) => {
                builder = builder.proxy(proxy);
            }
            Err(err) => {
                tracing::warn!(
                    target: "ai.http",
                    error = %err,
                    "ignoring invalid system proxy URL"
                );
            }
        }
    }
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

/// Build a reqwest client bypassing system proxy for loopback local model endpoints.
pub fn build_local_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}
