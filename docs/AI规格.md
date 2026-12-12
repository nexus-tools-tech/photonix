# Photonix AI 规格

> **版本**：1.0  
> **上位**：[产品指导文档.md](./产品指导文档.md) §7.5

## 1. 模块

```text
ai/
  orchestrator.rs   # 路由、取消、request_id
  context.rs        # ContextPack
  policy.rs         # 工作区边界、隐私
  patch.rs          # 预览 diff / Edits
  provider/
    mod.rs          # Provider trait
    mock.rs         # feature ai-mock
    openai_compat.rs
```

## 2. Provider trait

```rust
async fn stream_complete(&self, req: AiRequest, cancel: &AtomicBool) -> Result<Vec<AiChunk>, AiError>;
```

- 超时、取消 token  
- 日志：仅 `request_id`、延迟、错误码；**禁止**记录选区全文默认

## 3. ContextPack

| 字段 | 默认 |
|------|------|
| selection | 当前选区 |
| surrounding | 前后各 N 字符（配置） |
| outline | Markdown 标题摘要 |
| extra_files | 用户显式附加；工作区指令时列表确认 |
| workspace_id | 脱敏 id |

**禁止**默认包含：API Key、日志原文、工作区外路径。

## 4. 交互

1. **Inline rewrite**：选区 + 指令 → 流式 → **预览层** → Apply / Reject
2. Apply → 单次 `TransactionKind::Ai`
3. Esc → 取消流（已有 Spike 行为）

### 4.0 选区指令改写（右键 AI 修改）

- **触发**：编辑器内选中文字 → 右键 **AI 修改** → 与 Ctrl+K 同款的 2 行浮动指令框（`ghost.prompt.rewrite.placeholder`）。
- **提交**：Enter / 发送；空指令等同 **Ctrl+Shift+A**（`polish`）。**不**进 Chat、**不**走幽灵 Tab。
- **生成**：`stream_rewrite_selection` + `ContextPack` 前后文 / 大纲 + `enrich_instruction` 风格；日志仅 `has_instruction` 与选区字数，**不记**正文。
- **结果**：底部 AI 预览条 → **Ctrl+Enter** 应用替换选区。

### 4.0.1 添加到 AI 输入框

- **触发**：右键 **添加到 AI 输入框**（有选区时显示）。
- **行为**：打开 Chat 面板，将选区格式化为可见引用块插入 composer（`> 文件名 (Lx–Ly)`），**不自动发送**；用户继续在输入框写指令后按现有 Chat 逻辑发送。

### 4.1 Tab 幽灵补全（FIM infill）

- **总开关**：`ai.ghost_completion`（默认 `false`）。关闭时整条 Tab 补全管线停用；**不影响**改写 / Chat / Agent。
- **独立模型**：`ai.completion_follow_main`（默认 `true`）。为 `false` 时可单独配置 `completion_provider` / `completion_model` / `completion_base_url`；`ai.enabled == false` 时仍允许独立 Ollama / mock 补全。
- **触发**：开启后**不会**在输入或移动光标时自动请求。**Ctrl+Space**（或 **Ctrl+.** 别名）立即请求补全；**Ctrl+K** 打开光标处指令框，输入后按 Enter 或发送按钮生成。Huge 文件跳过（Large 仍可用）。
- **等待中**：Esc 取消**这一次**请求（不记 reject）。转圈持续到返回或取消。
- **开关快捷键**：Ctrl+Alt+G 切换 `ghost_completion`；状态栏会显示已开启/已关闭。
- **上下文**：`CompletionPack`（prefix/suffix 窗口、block_kind、标题路径、风格、已打开文件摘录、可选 `user_instruction`）。**不把**已接受补全当作 few-shot 再塞回提示词。新空行（`EmptyGap`）按 **4–8 句一整段** 补全；行尾续写（`ParagraphEnd`）在当前段后追加 2–4 句新内容。后处理会剥掉 PREFIX 末尾已有的句子，并丢掉整段复读。日志仅记 `has_instruction`，不记指令正文。
- **Provider**：统一 OpenAI 兼容 chat SSE infill（`infill.rs`）；`CompletionService` 通过 `InfillBackendKind` 枚举分发（OpenAI 兼容 / Mock），与 `stream_rewrite` 解耦。
- **结果**：灰色幽灵文本出现在光标后（不是底部「AI 预览」改写条）。**Tab** 全文接受；`Alt+]` 下一词；`Alt+\` 下一行；**Esc 或其它按键 / 继续输入** 不接受。下一次仍需 Ctrl+Space 或 Ctrl+K。
- **和弦迁移**：原 **Ctrl+K** 和弦（工作区、Chat 等）改为 **Ctrl+Q** 前缀，以便编辑器内 **Ctrl+K** 专用于指令框。
- **日志**（`op=ai.infill`，同一 `request_id` 贯穿全程，不记录 prefix/suffix/补全正文）：`trigger` → `schedule` → `start` → `ok`/`degrade` → `apply`（`chars`/`lines`/`first_line_empty`/`source=http|memory`）→ `accept`/`reject`/`skip`。`reason` 标明 `ctrl_dot` / `tab` / `escape` / `edit` / `caret` / `retrigger` / `document` 等。后处理若把模型输出裁空，会降级保留可插入文本。

## 5. OpenAI 兼容 HTTP

- POST `{base}/v1/chat/completions`  
- 环境/设置：`ai.base_url`, `ai.model`, Key 来自 `KeyStore`  
- Windows KeyStore：文件 `%APPDATA%/Photonix/secrets.toml`（chmod 600 等效）或后续凭据库

## 6. Feature 开关

- `default`：mock + openai  
- `ai-mock` only：CI 与离线演示

## 7. 验收

- P0-A01–P0-A06 见 [功能规格.md](./功能规格.md)
