import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

ROOT = Path(__file__).resolve().parents[2]
EXE = "devboard.exe" if sys.platform == "win32" else "devboard"
HANDLED = __import__("re").compile(r"Failed to load resource: the server responded with a status of 4\d\d")
BIN = Path(os.environ.get("DEVBOARD_BIN", ROOT / "target" / "debug" / EXE))


def cli(env: dict[str, str], *args: str) -> str:
    """Runs the devboard binary with `env` and returns its stdout; fails the test on a non-zero exit."""
    r = subprocess.run([str(BIN), *args], env=env, capture_output=True, text=True, encoding="utf-8")
    assert r.returncode == 0, f"{args}: {r.stderr}"
    return r.stdout


@pytest.fixture()
def home() -> tuple[dict[str, str], Path]:
    """Returns (env, tmp) for a home seeded with the demo boards: checkout (a file on card 3, which claude-main holds; a request on card 4), docs-site, and the archived poc; the built-in photos come from a local folder of 1×1 images (`tmp/photos`) instead of Pexels."""
    tmp = Path(tempfile.mkdtemp())
    env = {k: v for k, v in os.environ.items() if not k.startswith("DEVBOARD_")}
    photos = tmp / "photos"
    photos.mkdir()
    png = __import__("base64").b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
    for c in json.loads((ROOT / "skills" / "devboard" / "web" / "backgrounds" / "credits.json").read_text(encoding="utf-8")):
        for w in ("1920", "600"):
            (photos / f"{c['id'][1:]}-{w}.jpg").write_bytes(png)
    source = "file:///" + str(photos).replace("\\", "/").lstrip("/") + "/{n}-{w}.jpg"
    env.update(DEVBOARD_HOME=str(tmp / "home"), DEVBOARD_LANG="en", DEVBOARD_NOTIFY="0", DEVBOARD_ROLLOUTS=str(tmp / "no-rollouts"), DEVBOARD_BACKGROUNDS_URL=source)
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
    return env, tmp


@pytest.fixture()
def server(home: tuple[dict[str, str], Path]) -> Iterator[str]:
    """Starts `devboard serve --port 0` on the seeded home, yields its base URL and stops it afterwards."""
    env, _ = home
    p = subprocess.Popen([str(BIN), "serve", "--port", "0"], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
    line = p.stdout.readline() if p.stdout else ""
    port = line.split("127.0.0.1:")[1].split("/")[0]
    yield f"http://127.0.0.1:{port}"
    p.kill()
    p.wait()


@pytest.fixture(params=[(1440, "light", "no-preference"), (1920, "dark", "reduce")], ids=["1440-light", "1920-dark-reduced"])
def page_at(request: pytest.FixtureRequest, server: str) -> Iterator[Callable[[str], Any]]:
    """Yields open(path) -> page: a Chromium page at the parameter's width, colour scheme and motion setting, opened at `<server>/<path>` once the view is ready; `open.page` is the page and `open.base` the URL. Console errors (except the 4xx responses the page handles, which Chromium logs as resource errors) and requests outside the server fail the test at teardown."""
    from playwright.sync_api import sync_playwright

    width, scheme, motion = request.param
    pw = sync_playwright().start()
    browser = pw.chromium.launch()
    ctx = browser.new_context(viewport={"width": width, "height": 1000}, color_scheme=scheme, reduced_motion=motion)
    page = ctx.new_page()
    errors: list[str] = []
    outside: list[str] = []
    page.on("console", lambda m: errors.append(m.text) if m.type == "error" and not HANDLED.search(m.text) else None)
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.on("request", lambda r: outside.append(r.url) if not r.url.startswith(server) and not r.url.startswith("data:") else None)

    def open_(path: str) -> Any:
        """Opens `<server>/<path>` and waits until the view has rendered and its entry animations have finished."""
        page.goto(server + "/" + path)
        hash_ = path if path.startswith("#") else "#/"
        page.wait_for_selector(f'#view[data-route="{hash_}"]')
        page.wait_for_function("() => document.getAnimations().every(a => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity)")
        return page

    open_.page = page  # type: ignore[attr-defined]
    open_.base = server  # type: ignore[attr-defined]
    yield open_
    try:
        assert errors == [], errors
        assert outside == [], outside
    finally:
        browser.close()
        pw.stop()


def api(base: str, path: str, body: Any = None) -> tuple[int, Any]:
    """Calls the server API (a POST with X-Board when `body` is given) and returns (status, parsed JSON)."""
    import urllib.error
    import urllib.request

    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(base + path, data=data, headers={"X-Board": "1", "Content-Type": "application/json"} if data else {})
    try:
        with urllib.request.urlopen(req) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def drag(pg: Any, src: str, dst: str, dy: float | None = None) -> None:
    """Drags `src` onto `dst` with real mouse steps (down, ten moves, up) once animations have finished, scrolling `dst` into view first (the board scrolls sideways on narrow screens); `dy` is the drop point from the top of `dst`, its middle by default."""
    pg.wait_for_function("() => document.getAnimations().every(a => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity)")
    pg.locator(dst).scroll_into_view_if_needed()
    a = pg.locator(src).bounding_box()
    b = pg.locator(dst).bounding_box()
    pg.mouse.move(a["x"] + a["width"] / 2, a["y"] + a["height"] / 2)
    pg.mouse.down()
    x, y = b["x"] + 20, b["y"] + (b["height"] / 2 if dy is None else dy)
    pg.mouse.move(x, y, steps=10)
    pg.mouse.up()
