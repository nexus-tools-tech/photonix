---
name: unify-glossary
description: Unify terminology across workspace files using .photonix/glossary.toml. Use when the user asks to align terms or unify wording.
---

# Unify glossary terms

1. Read `.photonix/glossary.toml` with the read tool.
2. For each term, grep the workspace for the old wording.
3. Apply edits with the edit tool (prefer small, precise replacements).
4. Summarize which files were changed.

Do not edit files outside the workspace. Ask permission before bulk writes.
