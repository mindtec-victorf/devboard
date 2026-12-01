#!/usr/bin/env python3
import os
import shutil
import subprocess
import sys
from pathlib import Path


def cached_binary(launcher: Path) -> str | None:
    """Return the devboard binary the launcher already downloaded for its version (in CLAUDE_PLUGIN_DATA, else <DEVBOARD_HOME or ~/.devboard>/bin), or None when there is none."""
    version = next((line.split("=", 1)[1].strip() for line in launcher.read_text(encoding="utf-8").splitlines() if line.startswith("VERSION=")), "")
    home = os.environ.get("DEVBOARD_HOME") or str(Path.home() / ".devboard")
    cache = Path(os.environ.get("CLAUDE_PLUGIN_DATA") or Path(home) / "bin")
    for name in (f"devboard-{version}.exe", f"devboard-{version}"):
        if (cache / name).is_file():
            return str(cache / name)
    return None


def main() -> int:
    """Run devboard 1.x with this process's arguments, stdin and exit code, for agents whose instructions still call `python3 .../devboard.py`: DEVBOARD_BINARY when set, else the launcher scripts/devboard through bash, else a binary the launcher already downloaded; without any of them print how to install and return 2."""
    launcher = Path(__file__).resolve().parents[3] / "scripts" / "devboard"
    binary = os.environ.get("DEVBOARD_BINARY")
    if binary:
        return subprocess.call([binary, *sys.argv[1:]])
    bash = shutil.which("bash")
    if bash:
        return subprocess.call([bash, str(launcher), *sys.argv[1:]])
    found = cached_binary(launcher)
    if found:
        return subprocess.call([found, *sys.argv[1:]], env=dict(os.environ, DEVBOARD_LAUNCHER=str(launcher)))
    print("devboard 1.x is a binary now: install it with  irm https://raw.githubusercontent.com/mindtec-victorf/devboard/main/install.ps1 | iex", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
