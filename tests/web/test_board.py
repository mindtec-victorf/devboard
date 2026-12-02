from typing import Any, Callable

from conftest import api, drag


def card(base: str, cid: str, board: str = "checkout") -> dict:
    """Returns a card view from the API."""
    return api(base, f"/api/b/{board}/cards/{cid}")[1]


def test_board_columns_365(page_at: Callable[[str], Any]) -> None:
    """Columns are 365 px wide with 12 px gaps, cards are white with a 10 px radius, and the type is Inter."""
    pg = page_at("#/b/checkout")
    widths = pg.eval_on_selector_all("#board .col", "els => els.map(e => e.getBoundingClientRect().width)")
    assert widths == [365] * 5
    gap = pg.eval_on_selector("#board", "e => getComputedStyle(e).columnGap")
    assert gap == "12px"
    radius = pg.eval_on_selector("#board .c", "e => getComputedStyle(e).borderRadius")
    assert radius == "10px"
    assert "Inter" in pg.eval_on_selector("body", "e => getComputedStyle(e).fontFamily")


def test_drag_moves_card(page_at: Callable[[str], Any]) -> None:
    """Dragging card 6 onto In progress moves it there; dragging card 7 above card 3 in that column puts it first with a rank."""
    pg = page_at("#/b/checkout")
    drag(pg, '.c[data-id="6"]', '.col[data-col="doing"] .cards')
    pg.wait_for_function("() => document.querySelector('.col[data-col=\"doing\"] .c[data-id=\"6\"]')")
    assert card(page_at.base, "6")["column"] == "doing"
    pg.wait_for_function("() => document.getAnimations().every(a => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity)")
    first = pg.eval_on_selector('.col[data-col="doing"] .c', "e => e.dataset.id")
    other = "7" if first != "7" else "3"
    drag(pg, f'.c[data-id="{other}"]', f'.col[data-col="doing"] .c[data-id="{first}"]', dy=4)
    pg.wait_for_function(f"() => document.querySelector('.col[data-col=\"doing\"] .c').dataset.id === '{other}'")
    assert card(page_at.base, other)["column"] == "doing"
    assert card(page_at.base, other).get("rank") is not None


def test_filter_field_narrows(page_at: Callable[[str], Any]) -> None:
    """The filter field (focused by /) keeps only matching cards; an unknown key shows the error and keeps the board."""
    pg = page_at("#/b/checkout")
    pg.keyboard.press("/")
    assert pg.evaluate("document.activeElement.id") == "filter"
    pg.keyboard.type("p:high")
    pg.wait_for_function("() => document.querySelectorAll('#board .c').length === 1")
    assert pg.locator("#board .c").get_attribute("data-id") == "3"
    pg.fill("#filter", "foo:bar")
    pg.wait_for_selector(".filter .err")
    assert "unknown filter 'foo'" in pg.inner_text(".filter .err")
    pg.fill("#filter", "")
    pg.wait_for_function("() => document.querySelectorAll('#board .c').length === 7")


def test_status_pill_order(page_at: Callable[[str], Any]) -> None:
    """A claimed card has no pill and a breathing green state dot; a card with a request has no pill and is tinted (.you) with an amber state dot; the 95 % card shows its %, a done card Done, a fresh card To do."""
    pg = page_at("#/b/checkout")
    pill = lambda cid: pg.inner_text(f'.c[data-id="{cid}"] .st')  # noqa: E731
    assert pg.locator('.c[data-id="3"] .st').count() == 0
    assert pg.locator('.c[data-id="3"] .dots i:nth-child(3).g.live').count() == 1
    assert pg.locator('.c.you[data-id="4"]').count() == 1 and pg.locator('.c[data-id="4"] .st').count() == 0
    assert pg.get_attribute('.c[data-id="4"] .dots i:nth-child(3)', "title") == "State: Waiting for you"
    assert pill("2") == "95%"
    assert pill("1") == "Done"
    assert pill("6") == "To do"


def test_add_card_inline(page_at: Callable[[str], Any]) -> None:
    """+ Add a card in In progress opens a title field; Enter creates card 8 in that column."""
    pg = page_at("#/b/checkout")
    pg.click('.col[data-col="doing"] .add')
    pg.keyboard.type("Refund flow")
    pg.keyboard.press("Enter")
    pg.wait_for_selector('.col[data-col="doing"] .c[data-id="8"]')
    assert card(page_at.base, "8")["title"] == "Refund flow"


def test_column_menu_moves_all(page_at: Callable[[str], Any]) -> None:
    """The ··· menu of To do moves every card of the column to Final touches."""
    pg = page_at("#/b/checkout")
    pg.click('.col[data-col="todo"] .dots')
    pg.click('.col[data-col="todo"] .menu button:has-text("Final touches")')
    pg.wait_for_function("() => !document.querySelector('.col[data-col=\"todo\"] .c')")
    assert card(page_at.base, "5")["column"] == "final"
    assert card(page_at.base, "6")["column"] == "final"


def test_redraw_keeps_scroll(page_at: Callable[[str], Any]) -> None:
    """A live update redraws the board without moving its sideways scroll."""
    pg = page_at("#/b/checkout")
    pg.evaluate("document.getElementById('board').scrollLeft = 300")
    left = pg.evaluate("document.getElementById('board').scrollLeft")
    draws = pg.evaluate("Number(document.getElementById('view').dataset.draws)")
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "set", "card": "5", "changes": {"next": "redraw"}}]})
    pg.wait_for_function(f"() => Number(document.getElementById('view').dataset.draws) > {draws}")
    assert pg.evaluate("document.getElementById('board').scrollLeft") == left


def test_card_responsibility(page_at: Callable[[str], Any]) -> None:
    """The lower part of a card: the claimed card 3 shows claude-main's avatar first with the working ring, its overdue date in red, and, once 33h are spent of ~30h, a red full time bar whose tooltip gives both; card 4 stacks the asking agent and you; durations read as hours."""
    pg = page_at("#/b/checkout")
    assert pg.get_attribute('.c[data-id="3"] .avs > :first-child .av', "title") == "claude-main · Working"
    assert pg.locator('.c[data-id="3"] .avs > .held').count() == 1
    assert "d late" in pg.inner_text('.c[data-id="3"] .rdue.r')
    titles = pg.eval_on_selector_all('.c[data-id="4"] .avs .av', "es => es.map(e => e.title)")
    assert titles == ["claude-main", "you"]
    draws = pg.evaluate("Number(document.getElementById('view').dataset.draws)")
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "set", "card": "3", "changes": {"spent": "33h"}}]})
    pg.wait_for_function(f"() => Number(document.getElementById('view').dataset.draws) > {draws}")
    assert pg.get_attribute('.c[data-id="3"] .tbar.over', "title") == "Spent 33h of ~30h estimated · 110%"
    got = pg.evaluate("import('/js/card.js').then(m => ['12h37', '~40h', '2d', '90min', '1,5'].map(m.hours))")
    assert got == [12 + 37 / 60, 40, 16, 1.5, 1.5]


def test_big_board_skips_offscreen_cards(page_at: Callable[[str], Any], home: Any) -> None:
    """A board with more than 150 cards gets the `big` class, its cards use content-visibility auto, and a card far down a column still opens; the demo board stays without it."""
    import json

    from conftest import cli

    pg = page_at("#/b/checkout")
    assert pg.locator("#board.big").count() == 0
    env, tmp = home
    cli(env, "init", "huge", "--title", "Huge")
    spec = tmp / "huge.json"
    spec.write_text(json.dumps({"board": "huge", "ops": [{"op": "add", "card": str(i), "title": f"Card {i}"} for i in range(1, 161)]}))
    cli(env, "apply", str(spec), "--board", "huge")
    pg.goto(pg.url.split("#")[0] + "#/b/huge")
    pg.wait_for_selector('#view[data-route="#/b/huge"] #board.big')
    assert pg.eval_on_selector('.c[data-id="160"]', "e => getComputedStyle(e).contentVisibility") == "auto"
    pg.locator('.c[data-id="160"]').click()
    pg.wait_for_selector("#drawer.on")
