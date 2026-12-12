# Photonix Local Operations

## One-Time Setup

```powershell
# Install git hooks under .githooks/
./scripts/setup-git-hooks.ps1

# Rust toolchain (matches rust-toolchain.toml)
rustup toolchain install 1.97.1 --component rustc,cargo,rustfmt,clippy
```

## Day-to-Day Checks

- **commit**: `pre-commit` scans staged files for leaked secrets.
- **push**: `pre-push` verifies version tags match `Cargo.toml` and scans tracked files against open-source leak patterns.
- **Local CI verification**:

```powershell
powershell -File scripts/ci-local.ps1 -Profile commit
# Or release binary + benchmarks:
powershell -File scripts/ci-local.ps1 -Profile push
```

## Building from Source

```powershell
cargo build --release -p photonix
cargo run --release -p photonix
```

Note: Signed official Windows/macOS/Linux installers and NexusTools Cloud integrations are built downstream in the private distribution pipeline.
