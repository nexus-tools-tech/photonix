#!/usr/bin/env python3
"""Apply i18n audit fixes — delegates to build-locale-files.py (single entry)."""

from __future__ import annotations

import runpy
import sys
from pathlib import Path

if __name__ == "__main__":
    script = Path(__file__).resolve().parent / "build-locale-files.py"
    sys.argv[0] = str(script)
    runpy.run_path(str(script), run_name="__main__")
