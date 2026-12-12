# Photonix Theme 规格

> **版本**：1.4

## 主题包 TOML

```toml
id = "photonix-dark"
name = "Photonix Dark"
appearance = "dark"   # dark | light | high-contrast
density = "default"   # default | compact（可选，缺省 default）

[tokens]
"editor.bg" = "#2b2d30"
"accent.primary" = "#3574f0"
# ...

[metrics]
titlebar_h = 32
toolbar_h = 36
tab_h = 32
island_gap = 5
island_radius = 10
# ...

[typography]
ui_family = ".SystemUIFont"
editor_families = ["JetBrains Mono", "Cascadia Code"]
ui_size = 13
editor_size = 14
```

- 颜色：`#RRGGBB` 或带透明度的 `#RRGGBBAA`
- 必填 token 见 `photonix-theme` `REQUIRED_TOKENS`；可选 token 有内置 fallback（如 `main.bg`、`island.bg`、`tab.underline`）

### 自定义主题示例

将文件保存为 `{config}/Photonix/themes/my-theme.toml`：

```toml
id = "my-theme"
name = "My Theme"
appearance = "dark"

[tokens]
"editor.bg" = "#1e1e2e"
"editor.fg" = "#cdd6f4"
"editor.gutter" = "#181825"
"editor.gutter.fg" = "#6c7086"
"editor.selection" = "#45475a"
"editor.cursor" = "#f5e0dc"
"editor.bracket_match" = "#89b4fa"
"chrome.bg" = "#11111b"
"chrome.bar" = "#181825"
"chrome.border" = "#313244"
"chrome.muted" = "#a6adc8"
"chrome.button.bg" = "#1e1e2e"
"chrome.button.border" = "#45475a"
"chrome.button.hover" = "#313244"
"chrome.elevated" = "#1e1e2e"
"chrome.overlay" = "#11111b"
"chrome.close.hover" = "#e64553"
"tab.active" = "#313244"
"tab.inactive" = "#11111b"
"tab.hover" = "#262637"
"sidebar.bg" = "#181825"
"statusbar.bg" = "#11111b"
"fg.primary" = "#cdd6f4"
"accent.primary" = "#cba6f7"
"accent.muted" = "#7f849c"
"list.hover" = "#262637"
"list.selected" = "#313244"
"chat.user" = "#45475a"
"chat.assistant" = "#1e1e2e"
"search.match" = "#f38ba8"
"sem.ai" = "#cba6f7"
"sem.error" = "#f38ba8"
"sem.warn" = "#fab387"
"sem.success" = "#a6e3a1"
"syntax.keyword" = "#cba6f7"
"syntax.string" = "#a6e3a1"
"syntax.heading" = "#89b4fa"
"syntax.comment" = "#6c7086"
```

在设置中选择该主题（`appearance = custom`）即可加载。

## Token 表

| Token | 用途 |
|-------|------|
| editor.bg / fg / selection / cursor / bracket_match | 编辑区 |
| editor.gutter / editor.gutter.fg | 行号槽 |
| chrome.bg / bar / border / muted | 外壳与边框 |
| chrome.button.bg / border / hover | 按钮 |
| chrome.elevated | 浮层/卡片背景 |
| chrome.overlay | 模态遮罩（配合 opacity） |
| chrome.close.hover | 窗口关闭 hover |
| tab.active / inactive / hover / underline | 文档标签（下划线用 `tab.underline`） |
| main.bg | Islands 画布底色 |
| island.bg / island.border | 圆角分区面板 |
| toolbar.bg / menu.bg / menu.hover | 顶栏与菜单 |
| button.ghost.hover | Ghost 工具按钮 hover（支持 `#RRGGBBAA`） |
| fg.primary / fg.muted / fg.disabled | 文字层级 |
| separator | 菜单/状态栏分隔线 |
| focus.ring | 焦点环 |
| sidebar.bg | 遗留 token，**禁止**当作岛背景；岛表面只用 `island.bg` |
| statusbar.bg | 状态栏 |
| fg.primary | 主文字 |
| accent.primary / accent.muted | 主强调色（非 AI 专用） |
| list.hover / list.selected | 列表悬停/选中 |
| chat.user / chat.assistant | 聊天气泡 |
| search.match | 搜索结果高亮 |
| sem.ai / sem.error / sem.warn / sem.success | 语义 |
| syntax.keyword / string / heading / comment | 语法 capture |

## 设计常量（Rust）

间距/圆角/尺寸由主题 `[metrics]` 驱动，经 `crates/app/src/ui/metrics.rs` 解析；`crates/app/src/design.rs` 为薄转发层。

### 界面密度（UiDensity）

| 值 | 说明 |
|----|------|
| `default` | 标准间距、字号与图标 |
| `compact` | 命名档位（半径 8 / 间隙 4、`tree_row_h` 20、顶栏 32 等），不是全局 ×0.88；字号下限 11/12 |

用户设置字段：`ui_density`；设置页「外观 → 界面密度」可切换。切换后通过 `window.refresh()` 重算 chrome 高度。

### UI Manager

统一入口：`crates/app/src/ui/manager.rs` 的 `UiManager`（apply + 查询门面）：

| API | 用途 |
|-----|------|
| `apply_or_fallback()` | **生产启动入口**：`apply_from_settings` 失败则回退 photonix-dark / 内置 Dark |
| `apply_from_settings()` | 只改快照与 palette；**生产换肤不要单独调用** |
| `apply_from_settings_fanout(user, has_window)` | **运行时生产路径**：apply 后返回 `AppliedAppearance { theme_id, fanout }` |
| `appearance_fanout(has_window)` | 是否 `window.refresh()` / 置 `pending_appearance_refresh`；**RootView 不得手写该决策** |
| `apply_workspace_overlay()` | 工作区主题覆盖（保留用户 density）；内部走 fanout |
| `set_density()` | 持久化并 `apply_from_settings_fanout(..., false)` |
| `set_appearance()` / `quick_cycle_appearance()` | 外观切换并写回；内部 fanout(false)；有窗时 Root 再 `after_appearance_change` |
| `sync_system_theme_if_needed()` | `appearance=system` 时跟随 OS |
| `metrics()` / `ui_font_size()` / `editor_font_size()` | 布局与字号查询 |
| `font_scale_from_setting()` | 编辑器字号预设（small/medium/large） |
| `plugin_token(name)` | 插件唯一颜色入口（内部 `theme_token`）；禁止插件硬编码色 |

控件配方（岛/`island_panel_shell`+极弱 `shadow_sm`、底栏/`bottom_panel_shell`、工具窗 pill Tab/`tool_window_tab(_bar)`、编辑器面包屑/`editor_breadcrumb_bar`、过滤框/`filter_field_shell`、工作区 widget/`workspace_widget`、Chat 输入条/`chat_input_bar`、设置导航 pill/`settings_nav_pill`、标题条、ghost 按钮、勾选/单选、状态栏分隔、菜单表面/`floating_menu_shell`（`faint_separator`+`shadow_lg`）、活动条磁贴、文档标签、工具/主按钮、文件树行、空编辑器、弹窗表面、预览标题/列表）**只从** `crates/app/src/ui/style.rs` 取；`chrome.rs` 只保留 tooltip、点击与窗控（可用 `pub use` 转发配方）。`theme_manager` **仅**负责外观标签（`appearance_label` / `theme_status_label`），不再应用主题。生产换肤只能走 `UiManager`（启动用 `apply_or_fallback`；切换用 `apply_from_settings_fanout` + Root `after_appearance_change`；`apply_theme_from_draft` / `apply_theme_from_user_settings` / `SettingsPanel::preview_theme` 也走 fanout(false)）；`rebuild_theme_cache` 为 `pub(crate)`。换肤路径固定为 **apply → rebuild → fan-out**（`AppearanceFanout` 含 `notify_editors`，幽灵文本随主题变）。

**未填下方 8.1 手工表之前，不得宣称观感验收完成。**

菜单下拉定位：每项稳定 id `("menu-top", idx)` 由 `CaptureLeft` **转发内层 ElementId**（禁止问 `AnyElement::id()`）；打开菜单先等一帧 `prepaint` 写入实测 `bounds.left` 再画 overlay。若第二帧捕获仍 ≤0.5，再 `notify` 等一帧；仍失败则落在菜单行原点，**运行时禁止 `shape_line`**。估宽 / `dropdown_left_px` 仅 `#[cfg(test)]`。

文件树语言图标使用 `assets/icons/file-type-*.svg` 自绘描边（Lucide 风格、`currentColor`），覆盖 rs/py/js/ts/go/java/c/cs/rb/**html/css/md/json/sh/sql**（toml/yaml/ini 与 json 共用标），不借用动作图标、不使用 JetBrains 资源。

输入 / 菜单项 / 对话框焦点边使用 `focus.ring`（fallback `accent.primary`）。高对比主题有 WCAG 量级对比度单测（`editor.fg` vs `editor.bg` ≥ 7:1 等）。插件 UI 必须走 `ui::plugin_token` / `PluginBridge::token`。

### 产品 8.1 验收（Theme Manager）

自动化（`cargo test -p photonix-theme --lib` / `cargo test -p photonix-app --lib` / `--test sla_acceptance` / `--test integration`）：

- `UiManager::apply_from_settings` 切换亮/暗后 `island.bg` 等 token 变色。
- `UiManager::apply_from_settings_fanout(false)` 的 `AppearanceFanout` 置 `pending_window_refresh` 且 `notify_editors`（幽灵文本契约；不必真开窗）。
- `UiManager::appearance_fanout(has_window)` 是 pending vs `window.refresh()` 的唯一决策源；cached chrome epoch 递增。
- 设置预览后取消走 `after_appearance_change`（恢复磁盘主题并 fan-out）。
- `CaptureLeft` 转发内层 id；壳层搜索/命令面板/右键菜单/设置导航宽度、聊天泡最大宽、Tab 滚动步长、预览标题、默认窗口、滑块最小高、滚轮行高走 `ThemeMetrics`。
- 高对比 `editor.fg` vs `editor.bg` 等对比度抽检（WCAG AAA / AA 量级）。

**未在参考硬件填写下方手工表之前，不得宣称产品 8.1 观感验收完成。** 无窗口 CI 不能伪造「手工实测」数字。

手工清单（真机对照 IDEA New UI **完成度**，校准不是抄皮肤；10 语 × 亮/暗）：

| # | 操作 | 期望 | 发版前实测（日期/机型，空=未跑） |
|---|------|------|--------------------------------|
| 1 | 亮 / 暗 / 高对比 / 自定义主题 | 菜单、面板、编辑器、对话框、状态栏、幽灵文本一起变 | |
| 2 | Compact 密度 | 顶栏/标签/状态栏/图标/字号缩小 | |
| 3 | Ctrl+T 快切外观 | 同上，无需重启 | |
| 4 | 设置里预览主题后点取消 | `.cached()` 标签条/树/聊天/状态栏回到已保存主题 | |
| 5 | 打开/关闭菜单 | 下拉对齐对应顶栏项；首帧与次帧不跳到错误位置 | |
| 6 | 拖侧栏 / 拖底栏 | 岛圆角与间隙保持；状态栏仍为贴边通栏 | |
| 7 | 打字与滚动 | 编辑热路径不受换肤 fan-out 影响（notify 预算不变） | |

无法在无窗口环境做截图级回归时，以上手工项仍须发版前在参考硬件填写。真机对照 IDEA 是观感校准，**禁止**宣称已 100% 复制 JetBrains 皮肤。

### 高对比对比度基线（自动化）

| 对 | 门槛 |
|----|------|
| `editor.fg` vs `editor.bg` | ≥ 7:1（AAA） |
| `fg.primary` vs `chrome.bg` | ≥ 4.5:1（AA；HC chrome.bg 为 #1a1a1a） |
| `chrome.muted` vs `editor.bg` | ≥ 4.5:1（AA 正文） |
| `accent.primary` vs `editor.bg` | ≥ 3:1（UI 组件） |

### 排版（字体降级方案）

GPUI 通过字体族名称加载系统字体，不嵌入字体文件：

| 项 | 说明 |
|----|------|
| `typography::ui_font_family()` | 根布局 UI 字体（来自主题 `ui_family`） |
| `style::editor_font(base, text_system)` | 编辑区字体：按 `editor_families` 探测已安装族 |
| `style::effective_editor_font_size(scale)` | `editor_size ×` 用户字号比例 |
| `menu_bar::measure_menu_top_item_width()` | 顶栏菜单字形宽度（单测 / 首帧回退） |
| 菜单实测 `bounds.left` | 下拉对齐的权威来源（`ui::capture::CaptureLeft`） |

### 滚动条

共享实现：`crates/app/src/scrollbar.rs`

| 属性 | 来源 |
|------|------|
| 默认宽度 | `metrics.scrollbar_width`（通常 6px） |
| Hover 宽度 | `metrics.scrollbar_width_hover`（通常 10px） |
| 滑块颜色 | `chrome.muted` |
| 滑块最小高度 | `metrics.scrollbar_min_thumb`（通常 28px；compact 缩放） |
| 滚轮行高 | `metrics.wheel_line`（通常 22px） |
| 默认/Hover 透明度 | `metrics.scrollbar_thumb_opacity` / `_hover` |
| 轨道 | 透明 |

## 加载优先级

显式命令 > 用户设置 > 工作区 overlay（name 或 appearance）> 跟随系统 > 默认暗

生产启动入口：`UiManager::apply_or_fallback()`（失败回退 dark）。运行时切换：`apply_from_settings_fanout()`（`apply_from_settings` 仅内部/测试）；`apply_workspace_overlay()` / `set_density()` / `set_appearance()` 内部走 fanout。有窗时 Root 必须再 `after_appearance_change`。

## 用户主题目录

`{config}/Photonix/themes/*.toml`

自定义主题须包含全部 `REQUIRED_TOKENS`，否则启动/加载时报错。
