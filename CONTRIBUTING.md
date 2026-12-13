# Contributing to Photonix

Welcome! **Photonix** is an open-source, AI-native lightweight text editor part of the **[NexusTools](https://nexustools.tech)** developer tools family (`github.com/nexus-tools-tech`).

## Development Setup

1. Install Rust toolchain (`1.97.1`, pinned in `rust-toolchain.toml`):
   ```powershell
   rustup toolchain install 1.97.1 --component rustc,cargo,rustfmt,clippy
   ```
2. Build and run:
   ```powershell
   cargo build -p photonix
   cargo run -p photonix
   ```
3. Run tests:
   ```powershell
   cargo test -p photonix-core -p photonix-ai -p photonix-app --lib
   ```

## Architecture & Scope

- **Open Source Core (this repository)**: 100% of local editing, large-file virtualized rendering, syntax highlighting, PDF/Markdown preview & export, plugin host, and BYOK (DeepSeek, OpenAI, OpenAI-compatible, Ollama local inference) live here under Apache-2.0.
- **Boundary Rule**: Keep this repository strictly self-contained with zero proprietary backend endpoints, hardcoded cloud keys, or telemetry DSNs. Extensions for hosted distributions plug into `crates/host-api` (`HostExtension`) and `crates/app/src/host.rs` (`AppHostUiBridge`).

## Pull Requests

- Keep functions concise, well-tested, and formatted (`cargo fmt --check`).
- By submitting a contribution, you agree that your contribution is licensed under the **Apache License 2.0**.
