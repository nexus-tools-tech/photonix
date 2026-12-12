# Workspace AI Agent

Photonix includes an optional **workspace agent** that can read, search, edit, write, and delete files inside the open workspace using tool-calling LLMs.

## Enable

1. Open **Settings → AI** and turn on **Enable workspace agent (tool-calling)**.
2. Open a workspace folder.
3. In the chat panel header, switch from **Consult** to **Agent**.
4. Send a natural-language task (e.g. “Unify glossary terms in all markdown files”).

Agent mode is **off by default**. Consult chat remains the default experience.

## Requirements

- A configured AI provider that supports **function / tool calling** (OpenAI-compatible API).
- Agent works only when a workspace is open; paths outside the workspace root are rejected.

## Tools

| Tool | Purpose |
|------|---------|
| `read` | Read file or list directory (paginated lines) |
| `glob` | Find files by simple glob pattern |
| `grep` | Search file contents in the workspace |
| `write` | Create or overwrite a file |
| `edit` | Replace text in a file |
| `delete` | Move a file to `.photonix/trash/` (recoverable) |
| `skill` | Load a workspace or user skill (`SKILL.md`) |

## Permissions

- **Read** is allowed by default (except `*.env` files, which prompt).
- **Edit** and **delete** always prompt unless you choose **Always allow** for that pattern.
- “Always allow” rules are saved per workspace in `agent-permissions.json` under your Photonix config directory.
- Set `agent_auto_allow_read: false` in `settings.json` to prompt before every read.

When a write/edit is pending, the UI shows a diff preview and **Allow once**, **Always allow**, or **Cancel**.

## Open documents vs disk

- If a file is **open in a tab**, agent writes go to the **editor buffer** as an **AI transaction** (undo with Ctrl+Z). The on-disk file is updated when you save.
- If a file is **not open**, writes go directly to disk.
- While a file is open, `read` uses the in-memory buffer content so the agent sees unsaved edits.

## Skills

Place skills under:

- `<workspace>/.photonix/skills/<name>/SKILL.md`
- `<config>/photonix/skills/<name>/SKILL.md`

Skills are discovered at agent context creation and listed in the system prompt.

## Settings (`settings.json`)

| Field | Default | Meaning |
|-------|---------|---------|
| `ai.agent_enabled` | `false` | Master switch |
| `ai.agent_max_steps` | `24` | Max tool loop iterations per message |
| `ai.agent_auto_allow_read` | `true` | When false, read operations prompt |

## Logging

Agent activity is logged under targets `ai.agent` and `ai.agent.tool` with `request_id`, `workspace_id`, tool name, and path. **File contents are never logged.**

## Undo

Edits applied to open buffers use `TransactionKind::Ai`. Use the editor undo stack to revert agent changes.

## Related docs

- [功能规格.md](./功能规格.md) — acceptance ID **P1-A06**
- [产品指导文档.md](./产品指导文档.md) — AI product principles
