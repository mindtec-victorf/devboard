import subprocess
import sys
from pathlib import Path

from conftest import BIN, home


def main(out: str) -> None:
    """Seeds the demo home, serves it and writes screenshots of the board, an open card, the table, the home and For you at 1920×1080 into `out`, plus the mockup board for comparison."""
    from playwright.sync_api import sync_playwright

    env, _ = home.__wrapped__()
    p = subprocess.Popen([str(BIN), "serve", "--port", "0"], env=env, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    base = "http://127.0.0.1:" + p.stdout.readline().split("127.0.0.1:")[1].split("/")[0]
    Path(out).mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        b = pw.chromium.launch()
        pg = b.new_page(viewport={"width": 1920, "height": 1080})
        for name, hash_ in (("board", "#/b/checkout"), ("card", "#/b/checkout/c/4"), ("home", "#/"), ("foryou", "#/for-you")):
            pg.goto(f"{base}/{hash_}")
            pg.wait_for_selector(f'#view[data-route="{hash_}"]')
            pg.wait_for_timeout(900)
            pg.screenshot(path=f"{out}/{name}.png")
        pg.goto(f"{base}/#/b/checkout")
        pg.wait_for_selector('#view[data-route="#/b/checkout"]')
        pg.click("#tb-table")
        pg.wait_for_timeout(700)
        pg.screenshot(path=f"{out}/table.png")
        mock = Path(__file__).resolve().parents[2] / "docs" / "design" / "mockups" / "board.html"
        pg.goto(mock.as_uri())
        pg.wait_for_timeout(2500)
        pg.screenshot(path=f"{out}/mockup.png")
        b.close()
    p.kill()


main(sys.argv[1])
