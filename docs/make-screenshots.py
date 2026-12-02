import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs" / "screenshots"
EXE = "devboard.exe" if sys.platform == "win32" else "devboard"
BIN = Path(os.environ.get("DEVBOARD_BIN", ROOT / "target" / "release" / EXE))


def cli(env: dict[str, str], *args: str) -> None:
    """Runs the devboard binary with `env`, failing on a non-zero exit."""
    subprocess.run([str(BIN), *args], check=True, env=env, stdout=subprocess.DEVNULL)


def main() -> None:
    """Rebuilds docs/screenshots/board.png, card.png and home.png from the demo boards in docs/demo/: seeds a temporary data folder with the built binary (`DEVBOARD_BIN`, default target/release), serves it and captures the page at 1440×900 with Playwright for Python. Your own boards are never touched; backgrounds download from Pexels on first use, so without network the shots show gradients."""
    from playwright.sync_api import sync_playwright

    tmp = Path(tempfile.mkdtemp())
    env = {k: v for k, v in os.environ.items() if not k.startswith("DEVBOARD_")}
    env.update(HOME=str(tmp), USERPROFILE=str(tmp), DEVBOARD_HOME=str(tmp / ".devboard"), DEVBOARD_LANG="en", DEVBOARD_NOTIFY="0", DEVBOARD_ROLLOUTS=str(tmp / "no-rollouts"))
    for repo, board, title in (("acme-checkout", "checkout", "Acme Checkout · v2 launch"), ("acme-docs", "docs-site", "Docs site refresh"), ("old-poc", "poc", "Old proof of concept")):
        (tmp / repo).mkdir()
        cli(env, "init", board, "--title", title, "--repo", str(tmp / repo))
        seed = ROOT / "docs" / "demo" / f"{board}.json"
        if seed.exists():
            cli(env, "apply", str(seed))
    cli(env, "archive", "poc")
    cli(env, "ask", "4", "Which domain should the passkey use?", "--board", "checkout", "--by", "claude-main")
    cli(env, "claim", "3", "--board", "checkout", "--as", "claude-main", "--note", "tuning the threshold")
    cli(env, "attach", "3", str(ROOT / "docs" / "demo" / "fraud-checks-prd.md"), "--board", "checkout")
    srv = subprocess.Popen([str(BIN), "serve", "--port", "0"], env=env, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    base = "http://127.0.0.1:" + (srv.stdout.readline() if srv.stdout else "").split("127.0.0.1:")[1].split("/")[0]
    OUT.mkdir(parents=True, exist_ok=True)
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch()
            pg = browser.new_page(viewport={"width": 1440, "height": 900})
            for name, hash_ in (("board", "#/b/checkout"), ("card", "#/b/checkout/c/4"), ("home", "#/")):
                pg.goto(f"{base}/{hash_}")
                pg.wait_for_selector(f'#view[data-route="{hash_}"]')
                pg.wait_for_function("() => document.getAnimations().every(a => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity)")
                pg.wait_for_timeout(1500)
                pg.screenshot(path=str(OUT / f"{name}.png"))
            browser.close()
    finally:
        srv.kill()


main()
