#!/usr/bin/env python3
"""Collect i18n keys referenced from Rust sources (static + catalog registries)."""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CRATES = ROOT / "crates"

PLURAL_SUFFIXES = (".one", ".other", ".few", ".many")
KEY_ALLOWLIST = {"utf-8", "gbk", "big5", "shift_jis", "windows-1252", "utf-16le"}


def add_key(keys: set[str], key: str, *, allow_plural: bool = False) -> None:
    if not key or key in KEY_ALLOWLIST or key.startswith("nonexistent."):
        return
    if not allow_plural and any(key.endswith(s) for s in PLURAL_SUFFIXES):
        return
    keys.add(key)


def expand_plural_variants(keys: set[str], all_keys: set[str]) -> set[str]:
    allowed = set(keys)
    for key in list(keys):
        if any(key.endswith(s) for s in PLURAL_SUFFIXES):
            continue
        for suffix in PLURAL_SUFFIXES:
            plural = f"{key}{suffix}"
            if plural in all_keys:
                allowed.add(plural)
        for candidate in all_keys:
            if candidate.startswith(f"{key}.") and candidate.rsplit(".", 1)[-1] in {
                "one",
                "other",
                "few",
                "many",
            }:
                allowed.add(candidate)
    return allowed


def collect_from_rust(all_keys: set[str]) -> set[str]:
    used: set[str] = set()
    key_pattern = re.compile(r'(?:\bt|\btranslate)\(\s*"([^"]+)"')
    title_key_pattern = re.compile(r'title_key:\s*"([^"]+)"')
    buffer_lang_pattern = re.compile(r'"buffer\.language\.[a-z_]+"')
    quoted_key_pattern = re.compile(r'"([a-z][a-z0-9_.]{2,})"')

    for path in CRATES.rglob("*.rs"):
        if "tests" in path.parts:
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for m in key_pattern.finditer(text):
            add_key(used, m.group(1))
        for m in title_key_pattern.finditer(text):
            add_key(used, m.group(1))
        for m in quoted_key_pattern.finditer(text):
            candidate = m.group(1)
            if candidate in all_keys:
                add_key(used, candidate, allow_plural=True)
        if path.name == "keymap.rs":
            for m in re.finditer(r'\("command\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("workspace\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("preview\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("export\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("chat\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("action\.[^"]+", "([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'\("(command\.group\.[^"]+)"', text):
                add_key(used, m.group(1))
        if path.name == "menu_bar.rs":
            for m in re.finditer(r'item\("([^"]+)",', text):
                add_key(used, m.group(1))
            for m in re.finditer(r'Self::\w+ => "([^"]+)"', text):
                if m.group(1).startswith(("menu.", "command.", "action.")):
                    add_key(used, m.group(1))
        if path.name == "status_bar.rs":
            for m in buffer_lang_pattern.finditer(text):
                add_key(used, m.group(0).strip('"'))
        for m in re.finditer(r't_plural\(\s*"([^"]+)"', text):
            add_key(used, m.group(1))

    plugins = ROOT / "plugins"
    if plugins.is_dir():
        title_pattern = re.compile(r'title\s*=\s*"([^"]+)"')
        for manifest in plugins.rglob("manifest.toml"):
            text = manifest.read_text(encoding="utf-8", errors="replace")
            for m in title_pattern.finditer(text):
                add_key(used, m.group(1))

    # format_search_progress uses progress.file / progress.match / progress.line
    used.update(
        {
            "search.status.progress.line",
            "search.status.progress.file",
            "search.status.progress.match",
            "hint.shortcuts",
            "error.missing_translation",
            "startup.loading",
        }
    )
    return used


def main() -> int:
    import json

    en_path = ROOT / "locales/en/messages.json"
    all_keys = set(json.loads(en_path.read_text(encoding="utf-8")).keys())
    used = collect_from_rust(all_keys)
    allowed = expand_plural_variants(used, all_keys)
    unused = sorted(all_keys - allowed)
    if "--prune" in sys.argv:
        if not unused:
            print("No unused keys to prune.")
            return 0
        en = json.loads(en_path.read_text(encoding="utf-8"))
        for key in unused:
            del en[key]
        en_path.write_text(
            json.dumps(en, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        print(f"Pruned {len(unused)} unused keys from {en_path.name}.")
        return 0
    if unused and "--check" in sys.argv:
        print("Unused i18n keys in locales/en/messages.json:", file=sys.stderr)
        for key in unused:
            print(f"  {key}", file=sys.stderr)
        return 1
    if "--check" not in sys.argv:
        for key in sorted(used):
            print(key)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
