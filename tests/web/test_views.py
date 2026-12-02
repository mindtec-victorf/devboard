from typing import Any, Callable

from conftest import api, cli, drag


def ids(pg: Any, sel: str) -> list[str]:
    """Returns the data-id of every element matching `sel`, in page order."""
    return pg.eval_on_selector_all(sel, "els => els.map(e => e.dataset.id)")


def test_table_sorts(page_at: Callable[[str], Any]) -> None:
    """The table lists the cards; a header click sorts by that column ascending, a second click descending; the choice of view survives a reload."""
    pg = page_at("#/b/checkout")
    pg.click("#tb-table")
    pg.wait_for_selector("#table tr.r")
    assert pg.locator("#table th").all_inner_texts()[:3] == ["#", "Title", "Status"]
    pg.click('#table th button:has-text("Due")')
    due = [d for d in pg.locator("#table tr.r td:nth-child(6)").all_inner_texts() if d != "—"]
    assert due == sorted(due)
    pg.click('#table th button:has-text("Due")')
    due = [d for d in pg.locator("#table tr.r td:nth-child(6)").all_inner_texts() if d != "—"]
    assert due == sorted(due, reverse=True)
    pg.reload()
    pg.wait_for_selector("#table tr.r")


def test_home_groups_and_archived(page_at: Callable[[str], Any]) -> None:
    """Home shows For you first, a group per repository folder with its board, and the archived board only after Show archived."""
    pg = page_at("#/")
    tiles = pg.eval_on_selector_all(".tile", "els => els.map(e => e.dataset.board)")
    assert tiles[0] == "user"
    assert set(tiles[1:]) == {"checkout", "docs-site"}
    groups = pg.locator(".grp").all_inner_texts()
    assert any(g.endswith("acme-checkout") for g in groups) and any(g.endswith("acme-docs") for g in groups)
    pg.click(".showarch")
    pg.wait_for_selector('.tile[data-board="poc"]')
    assert "agents working" in pg.inner_text('.tile[data-board="checkout"]')


def test_home_tile_opens_board(page_at: Callable[[str], Any]) -> None:
    """Clicking a home tile opens that board."""
    pg = page_at("#/")
    pg.click('.tile[data-board="docs-site"]')
    pg.wait_for_function("() => location.hash === '#/b/docs-site'")
    pg.wait_for_selector("#board .col")


def test_for_you_reorder_keeps_source(page_at: Callable[[str], Any], home: Any) -> None:
    """On For you, dragging a card above another in the same column stores the person's order and leaves the source board's order alone."""
    env, _ = home
    cli(env, "set", "5", "--board", "checkout", "--for", "user", "--block", "legal")
    pg = page_at("#/for-you")
    col = '.col[data-col="blocked"]'
    before = ids(pg, f"{col} .c")
    assert len(before) == 2
    a = pg.locator(f'{col} .c[data-id="{before[1]}"]').bounding_box()
    b = pg.locator(f'{col} .c[data-id="{before[0]}"]').bounding_box()
    pg.mouse.move(a["x"] + 30, a["y"] + a["height"] / 2)
    pg.mouse.down()
    pg.mouse.move(b["x"] + 30, b["y"] + 4, steps=10)
    pg.mouse.up()
    pg.wait_for_function(f"() => document.querySelector('{col} .c').dataset.id === '{before[1]}'")
    order = [c["id"] for c in api(page_at.base, "/api/b/user")[1]["cards"]]
    assert order.index(before[1]) < order.index(before[0])
    src = [c["id"] for c in api(page_at.base, "/api/b/checkout")[1]["cards"]]
    assert src == sorted(src, key=int)


def test_for_you_deliver_claimed_asks(page_at: Callable[[str], Any], home: Any) -> None:
    """Dropping a card an agent holds on For you Done asks first; Cancel keeps it, Deliver moves the source card to done and ends the claim."""
    env, _ = home
    cli(env, "claim", "4", "--board", "checkout", "--as", "codex-tests")
    pg = page_at("#/for-you")
    def drop() -> None:
        """Drags card checkout:4 onto Done and waits up to 5 s for the delivery dialog, dragging a second time when it does not show."""
        for _ in range(2):
            drag(pg, '.c[data-id="checkout:4"]', '.col[data-col="done"] .cards')
            try:
                pg.wait_for_selector(".dialog", timeout=5000)
                return
            except Exception:
                continue

    drop()
    pg.wait_for_selector(".dialog")
    assert "codex-tests" in pg.inner_text(".dialog")
    pg.click(".dialog button:has-text('Cancel')")
    assert api(page_at.base, "/api/b/checkout/cards/4")[1]["column"] != "done"
    drop()
    pg.wait_for_selector(".dialog")
    pg.click(".dialog button:has-text('Deliver')")
    pg.wait_for_function("() => !document.querySelector('.c[data-id=\"checkout:4\"]')")
    c = api(page_at.base, "/api/b/checkout/cards/4")[1]
    assert c["column"] == "done" and c["claimed_by"] is None


def test_home_group_names(page_at: Callable[[str], Any], home: Any) -> None:
    """Home groups are named by the repository folder's last name, and by the whole path when two groups share that name."""
    pg = page_at("#/")
    assert sorted(pg.locator(".grp").all_inner_texts()) == ["acme-checkout", "acme-docs"]
    env, tmp = home
    (tmp / "other" / "acme-docs").mkdir(parents=True)
    cli(env, "init", "docs-2", "--title", "Docs again", "--repo", str(tmp / "other" / "acme-docs"))
    pg.reload()
    pg.wait_for_selector('.tile[data-board="docs-2"]')
    names = pg.locator(".grp").all_inner_texts()
    assert "acme-checkout" in names
    assert len([n for n in names if n.endswith("acme-docs")]) == 2 and all(n != "acme-docs" for n in names if n.endswith("acme-docs"))


def test_first_run_panel_creates_a_board(page_at: Callable[[str], Any], server: str) -> None:
    """With no active board the home shows the welcome panel with this server's MCP address; creating "Café Novo" from it opens the new board cafe-novo, and the panel is gone from the home afterwards."""
    pg = page_at("#/")
    assert pg.locator(".welcome").count() == 0
    for b in ("checkout", "docs-site"):
        assert api(server, f"/api/boards/{b}/archive", {"archived": True})[0] == 200
    pg.reload()
    pg.wait_for_selector(".welcome")
    assert f"{server.rstrip('/')}/mcp" in pg.inner_text(".welcome")
    pg.fill(".wl-form input", "Café Novo")
    pg.click(".wl-form button")
    pg.wait_for_selector('#view[data-route="#/b/cafe-novo"]')
    assert api(server, "/api/b/cafe-novo")[1]["board"]["title"] == "Café Novo"
    pg.goto(server.rstrip("/") + "/#/")
    pg.wait_for_selector('.tile[data-board="cafe-novo"]')
    assert pg.locator(".welcome").count() == 0


def test_home_manual_group(page_at: Callable[[str], Any], server: str) -> None:
    """A right click on a board tile asks for its group: saving "Clientes" moves it under a Clientes heading (and the API row reports it); Automatic puts it back under its repository folder."""
    pg = page_at("#/")
    pg.click('.tile[data-board="docs-site"]', button="right")
    pg.wait_for_selector("#veil.on .dialog.group")
    pg.fill("#veil .dialog.group input", "Clientes")
    pg.click('#veil .dialog.group .acts button >> nth=2')
    pg.wait_for_function("() => [...document.querySelectorAll('.grp')].some((g) => g.textContent === 'Clientes')")
    assert "Clientes" in pg.locator(".grp").all_inner_texts()
    assert next(r for r in api(server, "/api/boards")[1] if r["id"] == "docs-site")["group_label"] == "Clientes"
    pg.click('.tile[data-board="docs-site"]', button="right")
    pg.wait_for_selector("#veil.on .dialog.group")
    pg.locator("#veil .dialog.group .acts button").nth(1).click()
    pg.wait_for_function("() => [...document.querySelectorAll('.grp')].every((g) => g.textContent !== 'Clientes')")
    assert sorted(pg.locator(".grp").all_inner_texts()) == ["acme-checkout", "acme-docs"]
