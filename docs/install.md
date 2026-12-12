# Photonix 安装与分发

> 各平台打包脚本位于 `installer/`。便携模式通过 `PHOTONIX_PORTABLE=1` 将配置写入程序目录下的 `data/`（仅 Windows 便携 zip / 每用户安装版；AppImage 与 macOS `.app` 使用用户配置目录）。

## Windows

### 正式发布（与 GitHub Release 一致）

```powershell
powershell -File scripts/package-github-windows.ps1
```

产物：`dist/Photonix-portable-win64.zip` + `dist/Photonix-setup-*-win64.exe`。详见 [release.md](./release.md)。

> **已废弃：** `scripts/package-win.ps1`（旧版 `dist/photonix-win64.zip` 布局）。

### 便携版（开发 / 单脚本）

```powershell
.\installer\windows\package-portable.ps1
```

产物：`dist/Photonix-portable-win64.zip`

- 解压后运行 `Start-Photonix.cmd`（自动设置 `PHOTONIX_PORTABLE=1`）
- 或直接：`$env:PHOTONIX_PORTABLE=1; .\photonix.exe`
- DeepSeek API Key：`data/secrets.toml`
- 包含 `photonix-update-helper.exe`（退出后替换，保留 `data/`）

### 安装版

```powershell
.\installer\windows\package-installer.ps1
# CI / 发布：必须生成 NSIS 安装包
.\installer\windows\package-installer.ps1 -RequireNsis
```

需要 [NSIS](https://nsis.sourceforge.io/) `3.10.x`（`choco install nsis --version=3.10.0 -y --allow-downgrade`）。无 `makensis` 时脚本仍会生成 `dist/installer-staging/` 供手动打包；加 `-RequireNsis` 时缺失 NSIS 会直接失败。

默认安装到 `%LOCALAPPDATA%\Programs\Photonix`（每用户，无需管理员）。

## macOS

```bash
chmod +x installer/macos/build-app.sh
./installer/macos/build-app.sh
```

产物：

- `dist/Photonix.app`
- `dist/Photonix-macos-<arch>-<version>.tar.gz`（`<arch>` 为 `aarch64` 或 `x86_64`）

便携启动：`Photonix.app/Contents/MacOS/photonix-portable`（脚本会设置 `PHOTONIX_PORTABLE=1`，但自动更新仍按 `.app` flavor 处理）。

## Linux

```bash
chmod +x installer/linux/build-appimage.sh
./installer/linux/build-appimage.sh
```

产物：`dist/Photonix-<version>-x86_64.AppImage`（需 `appimagetool`）

**v1 自动更新：** Linux 仅发布并匹配 `x86_64` AppImage 资产；`aarch64`/ARM Linux 不会收到 in-place 更新（清单无对应 asset 时会提示无可用包，不会静默失败）。deb 包仍为托管安装，不自更新。

便携启动：`./photonix-portable.sh` 或 AppImage（AppRun 已设置 `PHOTONIX_PORTABLE=1`；KVP/toast 写入 `~/.config/Photonix/`）。

### .deb 包

```bash
./installer/linux/build-deb.sh
```

产物包含 `usr/lib/photonix/locales/{10 语}/messages.json`（与 Windows 便携包相同的热修路径）。`photonix` 启动脚本按 `LANG` 设置本地化的 `PHOTONIX_UPDATE_EXPLANATION`。

## `PHOTONIX_PORTABLE` 语义

| 值 | 配置目录 (`settings.json`) | Locale 覆盖 |
|----|---------------------------|-------------|
| `1` / `true` / `yes` / 空 | `{exe_dir}/data/` | `{exe_dir}/locales/` |
| `/path/to/root` | `/path/to/root/data/` | `/path/to/root/locales/` |
| 未设置 | 系统用户配置目录 | 仅内嵌 + 开发树向上查找 |

由 `photonix_settings::portable_root()` 统一解析（settings / theme / update / i18n 共用）。

## 自动更新

官方构建默认开启后台检查（启动 60 秒后首次检查，之后每 6 小时）。可在 **设置 → 高级 → 自动更新** 关闭。

- 清单：`latest.json` + `latest.json.sig`（Ed25519，公钥内置于程序）
- 覆盖 URL：环境变量 `PHOTONIX_UPDATE_BASE`（测试用；debug 构建无此变量时不轮询）
- 便携版 / 每用户安装版：下载 zip → 校验 → 退出后由 staging 目录中的 `photonix-update-helper.exe` 替换（保留 `data/`；`themes/`、`locales/` 仅合并包内文件，不删除用户额外文件）
- AppImage / macOS `.app`：原子替换后重启 `$APPIMAGE` 或 bundle 内二进制
- deb / 包管理器安装：设置 `PHOTONIX_UPDATE_EXPLANATION` 或检测到系统路径时仅提示，不自行下载

发布签名密钥：见 [scripts/UPDATE_KEYS.md](../scripts/UPDATE_KEYS.md)（生产发版前必须轮换开发公钥）。

## 从源码运行

```bash
cargo run -p photonix
```

Debug 构建默认视为 `dev` flavor，不会后台检查更新；本地测试更新需设置 `PHOTONIX_UPDATE_BASE`。

## 可选依赖

### Rust LSP（Craft 模式）

安装 [rust-analyzer](https://rust-analyzer.github.io/) 并确保 `rust-analyzer` 在 PATH 中。未安装时 LSP 命令会显示 i18n 提示（`lsp.unavailable`），不影响核心编辑。

### PDF 导出

Markdown → PDF 依赖 headless **Microsoft Edge** 或 **Google Chrome**（Windows/macOS/Linux）。未找到浏览器时导出失败并提示 `export.pdf.no_browser`。

## 便携目录布局

```
Photonix-portable/
├── photonix.exe
├── photonix-update-helper.exe
├── themes/
├── locales/
├── data/          # settings.json、secrets.toml、用户主题（推荐放 data/themes/）
└── README-portable.txt
```
