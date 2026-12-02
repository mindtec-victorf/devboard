from typing import Any, Callable


def test_shell_routes(page_at: Callable[[str], Any]) -> None:
    """Each route shows its root: home, a board with five columns, a card drawer over its board, and For you."""
    pg = page_at("#/")
    assert pg.locator("#home").is_visible()
    page_at("#/b/checkout")
    assert pg.locator("#board .col").count() == 5
    page_at("#/b/checkout/c/3")
    pg.wait_for_selector("#drawer.on")
    assert pg.locator("#board").is_visible()
    page_at("#/for-you")
    assert pg.locator("#board.foryou").is_visible()


def test_title_and_font(page_at: Callable[[str], Any]) -> None:
    """The page uses the embedded Inter font and names the board in the tab title."""
    pg = page_at("#/b/checkout")
    assert "Acme Checkout" in pg.title()
    pg.evaluate("document.fonts.ready")
    assert pg.evaluate("document.fonts.check('14px Inter')")
