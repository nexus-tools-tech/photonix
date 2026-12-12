#!/usr/bin/env python3
"""Sync locale messages.json from English source + product overrides."""

from __future__ import annotations

import importlib.util
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EN_PATH = ROOT / "locales" / "en" / "messages.json"
PATCH_DIR = ROOT / "locales" / "_patches"

# Import overrides from sibling module
_spec = importlib.util.spec_from_file_location(
    "i18n_product_overrides", ROOT / "scripts" / "i18n_product_overrides.py"
)
_mod = importlib.util.module_from_spec(_spec)
assert _spec and _spec.loader
_spec.loader.exec_module(_mod)
overrides_for = _mod.overrides_for
NATIVE_NAMES = _mod.NATIVE_NAMES
LANG_TAGS = _mod.LANG_TAGS

CJK = {"zh-CN", "zh-TW", "ja", "ko"}

PLURAL_BASES = [
    "search.status.count",
    "search.status.files_skipped",
    "search.status.progress.file",
    "search.status.progress.match",
    "search.result.summary",
    "search.result.more_collapsed",
    "search.result.more_capped",
]

RU_PLURAL = {
    "search.status.count": {
        "one": "{count} совпадение",
        "few": "{count} совпадения",
        "many": "{count} совпадений",
        "other": "{count} совпадения",
    },
    "search.status.files_skipped": {
        "one": "Поиск завершён ({files} большой файл пропущен, {lines} длинная строка)",
        "few": "Поиск завершён ({files} больших файла пропущено, {lines} длинных строк)",
        "many": "Поиск завершён ({files} больших файлов пропущено, {lines} длинных строк)",
        "other": "Поиск завершён ({files} больших файлов пропущено, {lines} длинных строк)",
    },
    "search.status.progress.file": {
        "one": "{files} файл",
        "few": "{files} файла",
        "many": "{files} файлов",
        "other": "{files} файлов",
    },
    "search.status.progress.match": {
        "one": "{matches} совпадение",
        "few": "{matches} совпадения",
        "many": "{matches} совпадений",
        "other": "{matches} совпадений",
    },
    "search.result.summary": {
        "one": 'Поиск «{query}» ({files_matched} файл, {match_count} совпадение, {files_searched} файл) [{mode}]',
        "few": 'Поиск «{query}» ({files_matched} файла, {match_count} совпадения, {files_searched} файла) [{mode}]',
        "many": 'Поиск «{query}» ({files_matched} файлов, {match_count} совпадений, {files_searched} файлов) [{mode}]',
        "other": 'Поиск «{query}» ({files_matched} файлов, {match_count} совпадений, {files_searched} файлов) [{mode}]',
    },
    "search.result.more_collapsed": {
        "one": "… и ещё {count} совпадение (свернуть/развернуть или уточнить запрос)",
        "few": "… и ещё {count} совпадения (свернуть/развернуть или уточнить запрос)",
        "many": "… и ещё {count} совпадений (свернуть/развернуть или уточнить запрос)",
        "other": "… и ещё {count} совпадений (свернуть/развернуть или уточнить запрос)",
    },
    "search.result.more_capped": {
        "one": "… и ещё {count} совпадение (список ограничен для производительности)",
        "few": "… и ещё {count} совпадения (список ограничен для производительности)",
        "many": "… и ещё {count} совпадений (список ограничен для производительности)",
        "other": "… и ещё {count} совпадений (список ограничен для производительности)",
    },
}

EN_PLURAL_ONE = {
    "search.status.count": "{count} match",
    "search.status.files_skipped": "Search complete ({files} large file skipped, {lines} long line)",
    "search.status.progress.file": "{files} file",
    "search.status.progress.match": "{matches} match",
    "search.result.summary": 'Search "{query}" ({files_matched} file matched {match_count} time, {files_searched} file searched) [{mode}]',
    "search.result.more_collapsed": "… and {count} more match (collapse/expand or refine query)",
    "search.result.more_capped": "… and {count} more match (list capped for performance)",
}


def load_json(path: Path) -> dict[str, str]:
    return json.loads(path.read_text(encoding="utf-8"))


def save_json(path: Path, data: dict[str, str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(data, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


def patch_native_names(data: dict[str, str]) -> None:
    for key, value in NATIVE_NAMES.items():
        data[key] = value


def apply_plurals(data: dict[str, str], lang: str) -> None:
    if lang == "ru":
        for base, forms in RU_PLURAL.items():
            for cat, text in forms.items():
                data[f"{base}.{cat}"] = text
        return

    if lang == "en":
        for base, one in EN_PLURAL_ONE.items():
            data[f"{base}.one"] = one
            other = data.get(f"{base}.other", data.get(base, one))
            data[f"{base}.other"] = other
            data[f"{base}.few"] = other
            data[f"{base}.many"] = other
        return

    if lang in CJK:
        for base in PLURAL_BASES:
            other = data.get(f"{base}.other") or data.get(base, "")
            for cat in ("one", "other", "few", "many"):
                data[f"{base}.{cat}"] = other
        return

    # Western languages: one from overrides/data, other from base key
    for base in PLURAL_BASES:
        one = data.get(f"{base}.one") or EN_PLURAL_ONE.get(base, "")
        other = data.get(f"{base}.other") or data.get(base, "")
        data[f"{base}.one"] = one
        data[f"{base}.other"] = other
        data[f"{base}.few"] = other
        data[f"{base}.many"] = other


def sync_locale(lang: str, en: dict[str, str], en_keys: set[str]) -> dict[str, str]:
    path = ROOT / "locales" / lang / "messages.json"
    if path.exists():
        data = load_json(path)
    else:
        data = dict(en)

    # Key parity with English
    data.update({k: en[k] for k in en_keys if k not in data})

    # Product overrides (translations)
    data.update(overrides_for(lang))

    apply_plurals(data, lang)
    patch_native_names(data)

    # Drop legacy keys that overrides/plural tables may reintroduce.
    for k in list(data.keys()):
        if k not in en_keys:
            del data[k]
    return data


def write_patches(en: dict[str, str]) -> None:
    PATCH_DIR.mkdir(parents=True, exist_ok=True)
    for lang in LANG_TAGS:
        path = ROOT / "locales" / lang / "messages.json"
        if not path.exists():
            continue
        data = load_json(path)
        diff = {k: v for k, v in data.items() if en.get(k) != v}
        patch_path = PATCH_DIR / f"{lang}.json"
        save_json(patch_path, diff)
        print(f"Patch {patch_path.name}: {len(diff)} keys")


def main() -> None:
    en = load_json(EN_PATH)
    missing_en = [k for k in overrides_for("en") if k not in en]
    if missing_en:
        print(
            "ERROR: add missing English keys to locales/en/messages.json first:",
            ", ".join(sorted(missing_en)),
            file=sys.stderr,
        )
        sys.exit(1)
    en_keys = set(en.keys())

    for lang in LANG_TAGS:
        data = sync_locale(lang, en, en_keys)
        out_path = ROOT / "locales" / lang / "messages.json"
        assert set(data.keys()) == en_keys, f"{lang} key mismatch"
        save_json(out_path, data)
        print(f"Wrote {out_path} ({len(data)} keys)")

    write_patches(en)
    print("Locale sync complete.")


if __name__ == "__main__":
    main()
