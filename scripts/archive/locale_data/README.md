# Deprecated — do not edit

`scripts/locale_data/` was the legacy translation pipeline. It is **no longer a source of truth**.

**Current workflow:**

1. Edit `locales/en/messages.json` (English source keys).
2. Add or update non-English strings in `scripts/i18n_product_overrides.py`.
3. Run `python scripts/build-locale-files.py` to sync all locales and regenerate `locales/_patches/` (diff-only, generated).

These Python modules remain for historical reference only. New strings must not be added here.
