# Photonix Release Notes

## Release v0.1.12

- 🖱️ **Windows 11 现代右键菜单体验调优**：重构 Explorer Command 注入组件，动态识别目录与文件并精确呈现 "Open with Photonix" / "Edit with Photonix"；优化静默安装与卸载流程中的 AppX Sparse Package 外部位置绑定。
- 🤖 **平台流式 AI 与异常处理加固**：深度解析上游模型嵌套错误信息与额度提示，针对模型空响应与意外断连提供友好阻断与重试提示。
- 🔐 **本地会话退出安全保障**：登出操作无论服务端网络响应状态如何，均强制彻底清空本地授权 Session 凭据，防止状态滞留。
- 🎨 **AI 模型切换下拉体验优化**：精简模型菜单结构并自适应布局高度，提升交互流畅度与响应速度。
- 🔄 **全平台自动升级保障**：覆盖 Portable、NSIS 与 MSIX，确保历史版本顺畅升级至 v0.1.12。

## Release v0.1.11

- 🤖 **平台 AI 配额与 BYOK 无缝回退**：当免费或匿名每日配额耗尽时，自动标记状态并智能切换至用户本地配置的自定义 API Key（DeepSeek / OpenAI / 本地模型），同时精准展示配额与登录提示。
- 🔐 **设备硬件挑战验证强化**：激活与匿名会话引入服务端 Challenge 挑战签名与 TPM / EK Attestation 验证链路，全面提升设备鉴权安全性。
- 🔄 **全链路自动升级兼容**：完整覆盖 Portable、NSIS 与 Microsoft Store (MSIX) 三形态打包与 Gate 门禁，确保 v0.1.10 及更早历史版本顺畅无损自动升级至 v0.1.11。

## Release v0.1.10

- 🛍️ **Microsoft Store (MSIX) 原生支持**：新增符合微软商店标准的 Full MSIX 格式打包，支持零成本代码签名与微软商店一键提交/侧载安装。
- 📦 **更新系统智能模式切换**：在 MSIX 运行环境下自动切换为托管更新模式（Managed），遵循 Windows 应用商店只读目录规范，与既有 S3 自动升级完全隔离且互不冲突。
- 🖱️ **Windows 11 现代右键菜单集成**：MSIX 与 NSIS 版本均原生集成 Windows 11 现代右键扩展菜单 ("Edit with Photonix" / "Open with Photonix")。
- 🔗 **系统级协议与别名路由**：原生声明 `photonix://` 协议与命令行别名 `photonix`，实现无缝登录授权与终端调用。
- 🔄 **自动升级系统升级保障**：历史版本（v0.1.9 及更早版本）通过 S3/Ed25519 验签流水线无缝全自动升级至 v0.1.10，状态持久化不受影响。

## Release v0.1.9

- 🖼️ **全格式高性能图片子系统**：新增硬件加速的高性能图片与矢量图形查看器，原生支持 PNG、JPG、WebP、GIF、SVG、PSD、JXL、RAW 等丰富格式，具备流畅平滑缩放与多帧动画回放。
- 📄 **PDF 渲染与阅读体验升级**：大幅重构与优化 PDF 渲染调度，页面加载与流式渲染响应更迅速，多页快速翻阅更平滑。
- ⚡ **启动与交互性能深度调优**：精简启动依赖树与运行时初始化链，进一步缩短冷启动耗时并提升多文档切换流畅度。
- 🔄 **自动升级系统可靠性升级**：全流程对接 Release Gate 签名与多端分发链路，确保历史版本顺畅静默/提示自动升级。

## Release v0.1.8

- 🔒 **进程单例隔离**：区分调试与发布版本的命名管道，避免多环境并行运行时实例冲突与消息串扰。
- 📖 **LLM 引导完善**：全面优化模型配置流程与说明引导，降低上手门槛与配置困惑。
- 🔄 **自动升级系统保障**：严格遵循版本契约与打包门禁，确保从 v0.1.7 无缝热修升级与本地状态持久化。

## Release v0.1.7

- 🚀 **High Performance Core**: 100% Rust + GPUI hardware-accelerated workspace rendering at 120 FPS.
- ⚡ **Low Latency Architecture**: Sub-millisecond keystroke responsiveness with Piece Table & Rope engine.
- 🤖 **Deep AI Integration**: Context-aware Copilot integration with intelligent project symbol extraction.
- 🎨 **Refined Interface**: Pixel-perfect UI styling, improved dark/light themes, and full multi-language localization.
- 📦 **Automated Distribution**: Aligned with modern release pipelines across GitHub Releases, AWS S3 mirror, and in-app auto updates.

## Release v0.1.6

- 100% Rust + GPUI hardware-accelerated text workstation.
- Sub-millisecond keystroke latency and 120 FPS fluid rendering.
- Large file handling engine with Piece Table & Rope architecture.
- Predictive ghost text completions and inline AI rewrite split-diff preview.
