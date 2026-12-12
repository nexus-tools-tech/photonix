use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

include!("trust_key.rs");

/// Signature verification bypass — debug builds only (`PHOTONIX_UPDATE_SKIP_VERIFY=1`).
pub fn skip_signature_verify() -> bool {
    cfg!(debug_assertions) && std::env::var("PHOTONIX_UPDATE_SKIP_VERIFY").is_ok()
}

pub fn verify_manifest_signature(manifest_bytes: &[u8], sig_file: &[u8]) -> anyhow::Result<()> {
    if skip_signature_verify() {
        return Ok(());
    }

    let sig_hex = std::str::from_utf8(sig_file)
        .map(|s| s.trim())
        .map_err(|_| anyhow::anyhow!("invalid signature file encoding"))?;

    let sig_bytes = hex::decode(sig_hex).map_err(|_| anyhow::anyhow!("invalid signature hex"))?;
    let signature = Signature::from_slice(&sig_bytes)
        .map_err(|_| anyhow::anyhow!("invalid ed25519 signature"))?;

    let key_bytes = hex::decode(TRUSTED_PUBLIC_KEY_HEX)
        .map_err(|_| anyhow::anyhow!("invalid embedded public key"))?;
    let verifying_key = VerifyingKey::from_bytes(
        key_bytes
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("bad public key length"))?,
    )
    .map_err(|_| anyhow::anyhow!("invalid verifying key"))?;

    let digest = Sha256::digest(manifest_bytes);
    verifying_key
        .verify(&digest, &signature)
        .map_err(|_| anyhow::anyhow!("manifest signature verification failed"))?;
    Ok(())
}

pub fn signing_digest(manifest_bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(manifest_bytes).to_vec()
}

pub fn sign_manifest(manifest_bytes: &[u8], signing_key_hex: &str) -> anyhow::Result<String> {
    let seed = hex::decode(signing_key_hex.trim())?;
    let key_bytes: [u8; 32] = seed
        .try_into()
        .map_err(|_| anyhow::anyhow!("signing key must be 32 bytes"))?;
    let signing_key = SigningKey::from_bytes(&key_bytes);
    let digest = signing_digest(manifest_bytes);
    let sig = signing_key.sign(&digest);
    Ok(hex::encode(sig.to_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn sign_verify_roundtrip() {
        let manifest = br#"{"schema":1,"version":"0.2.0"}"#;
        let signing_key = SigningKey::generate(&mut OsRng);
        let sig = signing_key.sign(&signing_digest(manifest));
        let vk = signing_key.verifying_key();
        vk.verify(&Sha256::digest(manifest), &sig).unwrap();
    }
}
