#!/usr/bin/env python3
import os
import shutil
import subprocess
import sys
from pathlib import Path


def installed_binary(launcher: Path) -> str | None:
    """Return a devboard binary already on this machine: the one the launcher downloaded for its version (in CLAUDE_PLUGIN_DATA, else <DEVBOARD_HOME or ~/.devboard>/bin), the one install.ps1 put in %LOCALAPPDATA%\\devboard\\bin, or a native `devboard` program on the PATH; None when there is none."""
    version = next((line.split("=", 1)[1].strip() for line in launcher.read_text(encoding="utf-8").splitlines() if line.startswith("VERSION=")), "")
    home = os.environ.get("DEVBOARD_HOME") or str(Path.home() / ".devboard")
    candidates = [Path(os.environ.get("CLAUDE_PLUGIN_DATA") or Path(home) / "bin") / name for name in (f"devboard-{version}.exe", f"devboard-{version}")]
    if os.environ.get("LOCALAPPDATA"):
        candidates.append(Path(os.environ["LOCALAPPDATA"]) / "devboard" / "bin" / "devboard.exe")
    found = next((str(c) for c in candidates if c.is_file()), None)
    if found:
        return found
    on_path = shutil.which("devboard.exe") if os.name == "nt" else None
    return on_path


def usable_bash() -> str | None:
    """Return a bash that can run the launcher, skipping the WSL bridge C:\\Windows\\System32\\bash.exe, which cannot read Windows paths; None when there is none."""
    bash = shutil.which("bash")
    if bash and os.name == "nt" and Path(bash).parent.name.lower() == "system32":
        return None
    return bash


def main() -> int:
    """Run devboard 1.x with this process's arguments, stdin and exit code, for agents whose instructions still call `python3 .../devboard.py`: DEVBOARD_BINARY when set, else a binary already installed on this machine, else the launcher scripts/devboard through bash (which downloads the binary); without any of them print how to install and return 2."""
    launcher = Path(__file__).resolve().parents[3] / "scripts" / "devboard"
    env = dict(os.environ, DEVBOARD_LAUNCHER=str(launcher))
    binary = os.environ.get("DEVBOARD_BINARY") or installed_binary(launcher)
    if binary:
        return subprocess.call([binary, *sys.argv[1:]], env=env)
    bash = usable_bash()
    if bash:
        return subprocess.call([bash, str(launcher), *sys.argv[1:]])
    print("devboard 1.x is a binary now: install it with  irm https://raw.githubusercontent.com/mindtec-victorf/devboard/main/install.ps1 | iex", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
