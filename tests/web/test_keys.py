from typing import Any, Callable

from conftest import api

CONTRAST = """(sel) => {
  const lum = (c) => { const [r, g, b] = c.match(/[\\d.]+/g).slice(0, 3).map(Number).map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const bg = (el) => { for (let e = el; e; e = e.parentElement) { const c = getComputedStyle(e).backgroundColor; const a = c.match(/[\\d.]+/g); if (a && (a.length < 4 || Number(a[3]) > 0.9)) return c; } return 'rgb(255,255,255)'; };
  return [...document.querySelectorAll(sel)].filter(e => e.offsetParent && e.textContent.trim()).map(e => {
    const a = lum(getComputedStyle(e).color), b = lum(bg(e));
    return { text: e.textContent.trim().slice(0, 30), ratio: (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) };
  });
}"""


def test_keys_navigate_and_move(page_at: Callable[[str], Any]) -> None:
    """j selects the first card, l moves to the next column, Enter opens the selected card, Esc closes it, and 4 moves the selected card to Final touches."""
    pg = page_at("#/b/checkout")
    pg.keyboard.press("j")
    first = pg.evaluate("document.activeElement.dataset.id")
    assert first and pg.locator(f'.c.sel[data-id="{first}"]').count() == 1
    pg.keyboard.press("l")
    second = pg.evaluate("document.activeElement.dataset.id")
    assert second != first
    pg.keyboard.press("Enter")
    pg.wait_for_selector("#drawer.on")
    assert pg.evaluate("location.hash") == f"#/b/checkout/c/{second}"
    pg.keyboard.press("Escape")
    pg.wait_for_function("() => location.hash === '#/b/checkout'")
    pg.keyboard.press("4")
    pg.wait_for_function(f"() => document.querySelector('.col[data-col=\"final\"] .c[data-id=\"{second}\"]')")
    assert api(page_at.base, f"/api/b/checkout/cards/{second}")[1]["column"] == "final"


def test_palette_jumps_to_card(page_at: Callable[[str], Any]) -> None:
    """Ctrl K opens the palette; typing a query lists matching cards across boards and Enter opens the first."""
    pg = page_at("#/")
    pg.keyboard.press("Control+k")
    pg.wait_for_selector(".pal input")
    pg.keyboard.type("fraud")
    pg.wait_for_selector(".pal .it:has-text('Fraud checks')")
    pg.keyboard.press("Enter")
    pg.wait_for_function("() => location.hash === '#/b/checkout/c/3'")
    pg.wait_for_selector("#drawer.on")


def test_keys_ignored_in_inputs(page_at: Callable[[str], Any]) -> None:
    """Typing j, 4 or g h in the filter field types text and moves nothing."""
    pg = page_at("#/b/checkout")
    before = api(page_at.base, "/api/b/checkout")[1]["cards"]
    pg.click("#filter")
    pg.keyboard.type("j4gh")
    assert pg.input_value("#filter") == "j4gh"
    assert pg.evaluate("location.hash") == "#/b/checkout"
    assert api(page_at.base, "/api/b/checkout")[1]["cards"] == before


def test_help_and_go_keys(page_at: Callable[[str], Any]) -> None:
    """? lists the keys; g u goes to For you and g h home."""
    pg = page_at("#/b/checkout")
    pg.keyboard.press("?")
    pg.wait_for_selector(".help")
    assert "Ctrl K" in pg.inner_text(".help")
    pg.keyboard.press("Escape")
    pg.keyboard.press("g")
    pg.keyboard.press("u")
    pg.wait_for_function("() => location.hash === '#/for-you'")
    pg.keyboard.press("g")
    pg.keyboard.press("h")
    pg.wait_for_function("() => location.hash === '#/'")


def test_reduced_motion_has_no_transitions(page_at: Callable[[str], Any]) -> None:
    """With reduced motion, switching to the table and opening a card start no animation; without it, the columns rise in."""
    pg = page_at("#/b/checkout")
    reduced = pg.evaluate("matchMedia('(prefers-reduced-motion: reduce)').matches")
    pg.click("#tb-table")
    pg.click("#tb-board")
    running = pg.evaluate("document.getAnimations().length")
    if reduced:
        assert running == 0
    else:
        assert running > 0


def test_theme_contrast(page_at: Callable[[str], Any]) -> None:
    """Card text, chips, pills and drawer text reach a 4.5:1 contrast in the theme of the run (light or dark)."""
    pg = page_at("#/b/checkout/c/3")
    pg.wait_for_selector("#drawer.on")
    pg.wait_for_function("() => document.getAnimations().every(a => a.playState !== 'running' || a.effect?.getComputedTiming().iterations === Infinity)")
    low = [r for r in pg.evaluate(CONTRAST, ".c .num, .c .tt, .fv, .st, .who, .ask, #drawer .chip, #drawer .ev, #drawer .tabs button, #drawer .md, .filter input") if r["ratio"] < 4.5]
    assert low == [], low


def test_open_layers_draw_no_card_marks(page_at: Callable[[str], Any]) -> None:
    """The palette's veil, marked open like the drawer and the toast, draws no pseudo-element of its own: the working ring and dot of a card's avatar stay on the card."""
    pg = page_at("#/b/checkout")
    pg.keyboard.press("Control+k")
    pg.wait_for_selector("#veil.on")
    marks = pg.evaluate("['::before', '::after'].map(p => getComputedStyle(document.getElementById('veil'), p).content)")
    assert marks == ["none", "none"], marks
