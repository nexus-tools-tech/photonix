//! Sign a manifest file: cargo run -p photonix-update --example sign_manifest -- path/to/latest.json

use std::env;
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("usage: sign_manifest <latest.json>"))?;
    let bytes = std::fs::read(&path)?;
    let key = env::var("PHOTONIX_UPDATE_SIGNING_KEY")
        .map_err(|_| anyhow::anyhow!("PHOTONIX_UPDATE_SIGNING_KEY not set"))?;
    let sig = photonix_update::sign_manifest(&bytes, &key)?;
    let sig_path = path.with_extension("json.sig");
    std::fs::write(&sig_path, format!("{sig}\n"))?;
    println!("Wrote {}", sig_path.display());
    Ok(())
}
