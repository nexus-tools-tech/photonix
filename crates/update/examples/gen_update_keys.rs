//! One-off helper: `cargo run -p photonix-update --example gen_update_keys`

fn main() {
    use ed25519_dalek::SigningKey;
    use rand_core::OsRng;
    let signing_key = SigningKey::generate(&mut OsRng);
    let verifying_key = signing_key.verifying_key();
    println!(
        "PHOTONIX_UPDATE_SIGNING_KEY={}",
        hex::encode(signing_key.to_bytes())
    );
    println!(
        "PHOTONIX_UPDATE_PUBLIC_KEY={}",
        hex::encode(verifying_key.to_bytes())
    );
}
