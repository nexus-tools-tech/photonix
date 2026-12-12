// Ed25519 public key for release manifest verification (hex, 32 bytes).
// DEV_PUBLIC_KEY_HEX is the development key shipped in-repo for local testing.
// Official commercial distributions inject PHOTONIX_UPDATE_TRUST_KEY_HEX at compile time.
pub const DEV_PUBLIC_KEY_HEX: &str =
    "a69b0ce0ebe655c12d7814e429788068c5cdad6bf770a6e6215f27af72996c00";

pub const TRUSTED_PUBLIC_KEY_HEX: &str = match option_env!("PHOTONIX_UPDATE_TRUST_KEY_HEX") {
    Some(v) if !v.is_empty() => v,
    _ => DEV_PUBLIC_KEY_HEX,
};

pub fn is_dev_trust_key() -> bool {
    TRUSTED_PUBLIC_KEY_HEX.eq_ignore_ascii_case(DEV_PUBLIC_KEY_HEX)
}
