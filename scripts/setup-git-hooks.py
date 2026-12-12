#!/usr/bin/env python3
"""Install Photonix git hooks (cross-platform)."""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    subprocess.run(
        ["git", "-C", str(ROOT), "config", "core.hooksPath", ".githooks"],
        check=True,
    )
    print("Git hooks path set to .githooks")
    print("  pre-commit: secret filename/content scan only (seconds)")
    print("  pre-push:   blocks v* tag push until scripts/package-github-windows.ps1 passes")
    print("              (PHOTONIX_SKIP_HOOKS ignored for v* tags; git push --no-verify skips hook — GitHub gate is backstop)")
    print("Windows release pack:     powershell -File scripts/package-github-windows.ps1")
    print("Optional full CI:         powershell -File scripts/ci-local.ps1 -Profile push")
    return 0


if __name__ == "__main__":
    sys.exit(main())
