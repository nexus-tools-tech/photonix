//! Stable update error codes for UI and logs (no raw URLs in user-facing text).

pub const MANIFEST_FETCH: &str = "manifest_fetch";
pub const MANIFEST_VERIFY: &str = "manifest_verify";
pub const MANIFEST_CHANNEL: &str = "manifest_channel";
pub const MANIFEST_ASSET: &str = "manifest_asset";
pub const MIN_VERSION: &str = "min_version";
pub const DOWNLOAD_HTTP: &str = "download_http";
pub const DOWNLOAD_SIZE: &str = "download_size";
pub const SHA256_MISMATCH: &str = "sha256_mismatch";
pub const STAGE_FAILED: &str = "stage_failed";
pub const WORK_DIR: &str = "work_dir";
pub const NO_ASSET: &str = "no_asset";
pub const DEV_BUILD: &str = "dev_build_no_updates";
pub const GENERIC: &str = "update_failed";

pub fn user_message(code: &str) -> &'static str {
    match code {
        MANIFEST_FETCH => "update.error.manifest_fetch",
        MANIFEST_VERIFY => "update.error.manifest_verify",
        MANIFEST_CHANNEL => "update.error.manifest_channel",
        MANIFEST_ASSET => "update.error.manifest_asset",
        MIN_VERSION => "update.error.min_version",
        DOWNLOAD_HTTP => "update.error.download_http",
        DOWNLOAD_SIZE => "update.error.download_size",
        SHA256_MISMATCH => "update.error.sha256_mismatch",
        STAGE_FAILED => "update.error.stage_failed",
        WORK_DIR => "update.error.work_dir",
        NO_ASSET => "update.error.no_asset",
        DEV_BUILD => "update.error.dev_build",
        _ => "update.error.generic",
    }
}

pub fn classify(err: &anyhow::Error) -> String {
    let msg = err.to_string().to_ascii_lowercase();
    if msg.contains("manifest http")
        || msg.contains("missing or unreachable")
        || msg.contains("host not allowed")
        || msg.contains("insecure")
    {
        return MANIFEST_FETCH.into();
    }
    if msg.contains("manifest signature verification failed")
        || msg.contains("verification failed")
        || msg.contains("invalid signature")
        || msg.contains("invalid ed25519")
        || msg.contains("bad public key")
        || msg.contains("invalid verifying key")
    {
        return MANIFEST_VERIFY.into();
    }
    if msg.contains("manifest signature") {
        return MANIFEST_FETCH.into();
    }
    if msg.contains("unsupported update channel") {
        return MANIFEST_CHANNEL.into();
    }
    if msg.contains("download http") {
        return DOWNLOAD_HTTP.into();
    }
    if msg.contains("size mismatch") {
        return DOWNLOAD_SIZE.into();
    }
    if msg.contains("sha256") {
        return SHA256_MISMATCH.into();
    }
    if msg.contains("below required minimum") {
        return MIN_VERSION.into();
    }
    if msg.contains("no asset") {
        return NO_ASSET.into();
    }
    if msg.contains("host not allowed") || msg.contains("insecure") {
        return MANIFEST_FETCH.into();
    }
    GENERIC.into()
}
