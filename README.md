<div align="center">

# Photonix

**AI-native, GPU-accelerated lightweight text & Markdown editor built with Rust and GPUI.**

Part of the **[NexusTools](https://nexustools.tech/?utm_source=github&utm_medium=readme&utm_campaign=photonix)** open developer toolkit · **[GitHub (@nexus-tools-tech)](https://github.com/nexus-tools-tech)**

[![License](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.97.1-orange.svg)](rust-toolchain.toml)
[![GitHub Release](https://img.shields.io/github/v/release/nexus-tools-tech/photonix)](https://github.com/nexus-tools-tech/photonix/releases)
[![Downloads](https://img.shields.io/github/downloads/nexus-tools-tech/photonix/total)](https://github.com/nexus-tools-tech/photonix/releases)
[![Installers](https://img.shields.io/badge/Download-Signed%20Installers-emerald)](https://nexustools.tech/apps/photonix/?utm_source=github&utm_medium=readme_badge&utm_campaign=photonix)

</div>

---

<!-- Visual Showcase -->
![Photonix Live Demo](docs/assets/photonix-demo.gif)

<details>
<summary>Product Overview Card & Architecture Diagram (Open-Core Boundary)</summary>

![Photonix Overview](docs/assets/og-photonix.png)

![Photonix Open-Core Architecture](docs/assets/photonix-architecture.svg)

</details>

> **Built for Giant Files & Instant Editing**: Open **250MB+** logs and codebases smoothly with chunked rope indexing, GPU-accelerated GPUI rendering, inline AI rewrites, and zero Electron overhead.

---

## Features (100% Open & Local-First)

- **Ultra-fast GPU UI & Large File Engine**: Built on Rust + GPUI (`vendor/gpui`) with chunked virtualized editing capable of opening **250MB+** files smoothly.
- **Full Bring Your Own Key (BYOK) & Local AI**:
  - Inline AI rewrite & structured document transformations (summarize, translate, polish)
  - Workspace-aware AI Chat & Agent tool loop
  - Ghost inline Tab completion (`DeepSeek`, `OpenAI`, `Anthropic`, `OpenAI-compatible`, or local **Ollama** with zero external accounts)
- **Full Local Productivity Suite**: Split view, Markdown live preview, PDF viewer & export, HTML export, integrated terminal, LSP support, multi-workspace sessions, 10 built-in locales, and WASM plugin host.

## Open Source vs Official NexusTools Edition

| Capability | Open Source Build (this repo) | Official Signed Build ([nexustools.tech](https://nexustools.tech/apps/photonix/?utm_source=github&utm_medium=readme&utm_campaign=photonix)) |
|---|---|---|
| Core editor, 250MB+ engine, LSP, plugins | Included (100% unlocked) | Included (100% unlocked) |
| PDF & HTML local export | Included (100% unlocked) | Included (100% unlocked) |
| Local Ollama & BYOK API keys (`DEEPSEEK_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`) | Included | Included |
| Zero-config NexusTools Cloud AI Credits & SSO | — | Optional Managed Cloud ([Free Daily Quota](https://nexustools.tech/free-deepseek-tokens/?utm_source=github&utm_medium=readme&utm_campaign=photonix)) |
| Code-signed installers, MSIX, and auto-updater | DIY / Community | Official Signed Releases |

### Route A: Official Signed Installer (Recommended)

Want ready-to-run signed installers with managed cloud AI? Install in one command on Windows or download from **[nexustools.tech/apps/photonix](https://nexustools.tech/apps/photonix/?utm_source=github&utm_medium=readme_cta&utm_campaign=photonix)**:

```powershell
# Route A: Official Signed Windows Installer (auto-updates + optional NexusTools Cloud AI)
winget install NexusTools.Photonix
```

---

## Route B: Build from Source (100% Open & Local)

### Prerequisites

- Rust `1.97.1` (`rust-toolchain.toml`)
- Windows 10/11 (Visual Studio 2022 MSVC), macOS, or Linux toolchain

### Quick Start

```powershell
cargo build --release -p photonix
cargo run --release -p photonix
```

Configure your own AI key via **Settings -> AI**, or set environment variables:

```powershell
# DeepSeek / OpenAI / Anthropic BYOK
$env:DEEPSEEK_API_KEY = "sk-..."
# $env:OPENAI_API_KEY = "sk-..."
# $env:ANTHROPIC_API_KEY = "sk-ant-..."
# Or local Ollama (http://localhost:11434)
```

---

## More Open-Source Tools by NexusTools

| Tool | Description | Stack | Repository |
|---|---|---|---|
| **Photonix** | Ultra-fast 250MB+ large-file AI text, Markdown & code editor | Rust + GPUI | [nexus-tools-tech/photonix](https://github.com/nexus-tools-tech/photonix) |
| **NexusNote** | Local-first, AI-native Markdown & PDF workbench | Tauri v2 + Rust + Svelte 5 | [nexus-tools-tech/nexusnote](https://github.com/nexus-tools-tech/nexusnote) |

Explore all apps & prebuilt signed installers at **[nexustools.tech](https://nexustools.tech/?utm_source=github&utm_medium=readme&utm_campaign=photonix)**.

---

## Architecture

- `crates/core` — Text buffer, chunked large-file engine, transactions, edit history
- `crates/ai` — AI orchestrator, BYOK OpenAI-compatible & Ollama clients, Agent tool runtime, `CustomLlmBackend` extension trait
- `crates/host-api` — UI-free `HostExtension` contract (`OssHost` default unlocks all local/BYOK features)
- `crates/app` — GPUI workbench, editor views, panels, settings, PDF/HTML export, `AppHostUiBridge`
- `crates/photonix` — Open-source binary entrypoint (`photonix_app::run()`)

Logs are stored locally at `%LOCALAPPDATA%\Photonix\logs\photonix.log` (crash telemetry is disabled in OSS builds).

---

## License & Trademarks

- Licensed under the **[Apache License 2.0](LICENSE)**.
- The **Photonix** and **NexusTools** names and logos are protected under **[TRADEMARKS.md](TRADEMARKS.md)**.
## Engineering evidence & deep links

- Performance benchmarks (12ms / 250MB methodology): https://nexustools.tech/benchmarks/
- Guide: opening a 250MB log on Windows without crashing: https://nexustools.tech/guides/open-250mb-log-windows/
- Browser log viewer (64KB chunked, zero upload): https://nexustools.tech/free-tools/log-viewer/
- Offline OCR in the browser (Ctrl+V, zero upload): https://nexustools.tech/free-tools/image-to-text-ocr/
- Official signed builds: https://nexustools.tech/apps/photonix/ · https://nexustools.tech/apps/nexusnote/
