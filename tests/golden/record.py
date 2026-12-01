import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CASES = ROOT / "tests" / "golden" / "cases"
EXPECTED = ROOT / "tests" / "golden" / "expected"
PY07 = ROOT / "target" / "py07"
CLEARED = ("DEVBOARD_LANG", "DEVBOARD_TEMPLATE", "DEVBOARD_ROLLOUTS", "DEVBOARD_NOTIFY_CMD", "DEVBOARD_AGENT",
           "BOARD_ACTOR", "DEVBOARD_SHARED", "DEVBOARD_BINARY", "CLAUDE_PLUGIN_DATA")

TS = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:[+-]\d{2}:\d{2}|Z)")
TSM = re.compile(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}")
HM = re.compile(r"(?<![\d:])\d{2}:\d{2}(?![\d:])")
ETAG = re.compile(r"etag: [0-9a-f]{12}")
ETAG_JSON = re.compile(r'"etag": "[0-9a-f]{12}"')
SHA = re.compile(r"sha1 [0-9a-f]{12}")
SRC = re.compile(r"apply:[0-9a-f]{8}")
UNTIL_TS = re.compile(r'"until_ts": [0-9.e+]+')
CLI = re.compile(r"(?:python3 \"?\S*?devboard\.py\"?|bash \"[^\"]*scripts/devboard\"|bash \S*scripts/devboard|devboard(?= summary))")


def cli_07() -> Path:
    """Return the path of devboard.py inside a git worktree of tag v0.7.0 at target/py07, creating the worktree when it is missing."""
    if not PY07.exists():
        subprocess.run(["git", "-C", str(ROOT), "worktree", "add", "--detach", str(PY07), "v0.7.0"], check=True,
                       capture_output=True)
    return PY07 / "skills" / "devboard" / "scripts" / "devboard.py"


def normalize(text: str, tmp: Path) -> str:
    """Return `text` with the run-dependent parts replaced by placeholders: the temp dir by <TMP>, ISO timestamps by <TS>, `YYYY-MM-DD HH:MM` by <TSM>, standalone `HH:MM` by <HM>, etags by <ETAG>, sha1 prefixes by <SHA>, apply sources by <SRC> and the CLI invocation path by <CLI>."""
    text = text.replace(str(tmp), "<TMP>")
    text = text.replace(json.dumps(str(tmp))[1:-1], "<TMP>")
    text = TS.sub("<TS>", text)
    text = TSM.sub("<TSM>", text)
    text = HM.sub("<HM>", text)
    text = ETAG.sub("etag: <ETAG>", text)
    text = ETAG_JSON.sub('"etag": "<ETAG>"', text)
    text = SHA.sub("sha1 <SHA>", text)
    text = SRC.sub("apply:<SRC>", text)
    text = UNTIL_TS.sub('"until_ts": <UTS>', text)
    return CLI.sub("<CLI>", text)


def expand(arg: str, tmp: Path) -> str:
    """Return `arg` with the placeholders {tmp}, {home} and {repo} replaced by the case's temp paths."""
    return arg.replace("{tmp}", str(tmp)).replace("{home}", str(tmp / "home")).replace("{repo}", str(tmp / "repo"))


def run_case(case: dict, cli_argv: list[str]) -> dict:
    """Run one golden case with the command prefix `cli_argv` in a fresh temp dir holding home/, repo/, outside/ and userhome/, and return {"stdout", "stderr", "code"} normalised; a failing setup command raises SystemExit unless the case sets "setup_may_fail"."""
    with tempfile.TemporaryDirectory() as t:
        tmp = Path(t).resolve()
        for d in ("home", "repo", "outside", "userhome"):
            (tmp / d).mkdir()
        for rel, content in case.get("files", {}).items():
            p = tmp / expand(rel, tmp)
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(expand(content, tmp), encoding="utf-8", newline="")
        env = {k: v for k, v in os.environ.items() if k not in CLEARED}
        env.update(DEVBOARD_HOME=str(tmp / "home"), DEVBOARD_NOTIFY="0", TZ="America/Sao_Paulo", DEVBOARD_LAUNCHER="/opt/devboard/scripts/devboard",
                   HOME=str(tmp / "userhome"), PYTHONIOENCODING="utf-8")
        env.update({k: expand(v, tmp) for k, v in case.get("env", {}).items()})
        cwd = tmp / case.get("cwd", "repo")
        for argv in case.get("setup", []):
            r = subprocess.run([*cli_argv, *[expand(a, tmp) for a in argv]], cwd=cwd, env=env,
                               capture_output=True, text=True, encoding="utf-8")
            if r.returncode != 0 and not case.get("setup_may_fail"):
                raise SystemExit(f"{case['name']}: setup {argv} failed ({r.returncode}): {r.stderr}")
        stdin = case.get("stdin")
        r = subprocess.run([*cli_argv, *[expand(a, tmp) for a in case["run"]]], cwd=cwd, env=env,
                           input=expand(stdin, tmp) if stdin is not None else None, capture_output=True,
                           text=True, encoding="utf-8")
        return {"stdout": normalize(r.stdout, tmp), "stderr": normalize(r.stderr, tmp), "code": r.returncode}


def main(names: list[str]) -> None:
    """Record the expected output of the named cases (every case without "manual": true when `names` is empty) by running them against devboard 0.7.0 and writing tests/golden/expected/<name>.json."""
    cli = cli_07()
    EXPECTED.mkdir(parents=True, exist_ok=True)
    files = [CASES / f"{n}.json" for n in names] if names else sorted(CASES.glob("*.json"))
    for f in files:
        case = json.loads(f.read_text(encoding="utf-8"))
        case.setdefault("name", f.stem)
        if case.get("manual"):
            continue
        out = run_case(case, [sys.executable, str(cli)])
        (EXPECTED / f"{f.stem}.json").write_text(json.dumps(out, ensure_ascii=False, indent=2) + "\n",
                                                 encoding="utf-8")
        print(f"recorded {f.stem}: exit {out['code']}")


if __name__ == "__main__":
    main(sys.argv[1:])
