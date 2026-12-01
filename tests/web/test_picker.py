from typing import Any, Callable

from conftest import api

PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="


def wall(pg: Any) -> str:
    """Returns the background image of the visible wall layer."""
    return pg.evaluate("[...document.querySelectorAll('.wall')].find(w => w.style.opacity === '1')?.style.backgroundImage || ''")


def test_picker_gradient_survives_reload(page_at: Callable[[str], Any]) -> None:
    """Background opens the picker; a gradient becomes the board's background, shows behind the board and is still there after a reload; no search box shows without a Pexels key."""
    pg = page_at("#/b/checkout")
    pg.click("button.pill:has-text('Background')")
    pg.wait_for_selector("#picker.on")
    assert pg.locator("#picker .pq").count() == 0
    pg.click('#picker button[aria-label="Gradient sea"]')
    pg.wait_for_function("() => [...document.querySelectorAll('.wall')].some(w => w.style.opacity === '1' && w.style.backgroundImage.includes('15, 76, 92'))")
    assert api(page_at.base, "/api/b/checkout")[1]["board"]["background"] == {"kind": "gradient", "id": "sea"}
    pg.reload()
    pg.wait_for_selector('#view[data-route="#/b/checkout"]')
    pg.wait_for_function("() => [...document.querySelectorAll('.wall')].some(w => w.style.opacity === '1' && w.style.backgroundImage.includes('15, 76, 92'))")


def test_picker_upload_shows_after_load(page_at: Callable[[str], Any]) -> None:
    """An uploaded image becomes the background once it has loaded."""
    pg = page_at("#/b/checkout")
    pg.click("button.pill:has-text('Background')")
    pg.wait_for_selector("#picker.on")
    with pg.expect_file_chooser() as fc:
        pg.click("#picker .up")
    import base64
    import tempfile
    from pathlib import Path

    f = Path(tempfile.mkdtemp()) / "sky.png"
    f.write_bytes(base64.b64decode(PNG))
    fc.value.set_files(str(f))
    pg.wait_for_function("() => [...document.querySelectorAll('.wall')].some(w => w.style.opacity === '1' && w.style.backgroundImage.includes('/api/b/checkout/background'))")
    assert api(page_at.base, "/api/b/checkout")[1]["board"]["background"]["kind"] == "upload"


def test_builtin_photos(page_at: Callable[[str], Any]) -> None:
    """A board with no background shows a built-in photo; the picker lists the 8 photos, and picking one shows it with its credit line."""
    pg = page_at("#/b/docs-site")
    pg.wait_for_function("() => [...document.querySelectorAll('.wall')].some(w => w.style.opacity === '1' && w.style.backgroundImage.includes('/backgrounds/p'))")
    pg.click("button.pill:has-text('Background')")
    pg.wait_for_selector("#picker.on")
    photos = pg.locator('#picker .pg button[aria-label^="Photo by"]')
    assert photos.count() == 8
    photos.nth(5).click()
    pg.wait_for_function("() => document.getElementById('credit').textContent.includes('Roberto_Nickson')")
    assert api(page_at.base, "/api/b/docs-site")[1]["board"]["background"] == {"kind": "builtin", "id": "p2559941"}


def test_offline_shows_gradient(page_at: Callable[[str], Any], home: Any) -> None:
    """When a photo cannot be downloaded, the board shows its gradient and no credit."""
    _, tmp = home
    for f in (tmp / "photos").glob("*.jpg"):
        f.unlink()
    pg = page_at("#/b/docs-site")
    pg.wait_for_function("() => [...document.querySelectorAll('.wall')].some(w => w.style.opacity === '1' && w.style.backgroundImage.startsWith('linear-gradient'))")
    assert pg.inner_text("#credit") == ""
