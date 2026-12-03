from typing import Any, Callable

from conftest import api


def test_drawer_tabs(page_at: Callable[[str], Any]) -> None:
    """Card 3 opens in the drawer with General, Messages, Files and History; Files shows the attachment and History the latest events; Esc closes and goes back to the board."""
    pg = page_at("#/b/checkout/c/3")
    pg.wait_for_selector("#drawer.on")
    assert [t.strip() for t in pg.locator("#drawer .tabs button").all_inner_texts()][0] == "General"
    pg.click('#drawer .tabs button[data-tab="files"]')
    pg.wait_for_selector("#drawer .file")
    assert "fraud-checks-prd.md" in pg.inner_text("#drawer .files")
    pg.click('#drawer .tabs button[data-tab="history"]')
    assert pg.locator("#drawer .ev").count() >= 1
    pg.keyboard.press("Escape")
    pg.wait_for_function("() => location.hash === '#/b/checkout'")
    pg.wait_for_selector("#drawer:not(.on)", state="attached")


def test_request_first(page_at: Callable[[str], Any]) -> None:
    """The open request of card 4 is the first thing in General, with the answer box."""
    pg = page_at("#/b/checkout/c/4")
    pg.wait_for_selector("#drawer.on #answer")
    first = pg.locator("#drawer .db .sec").first
    assert "Which domain should the passkey use?" in first.inner_text()


def test_reply_with_pasted_image(page_at: Callable[[str], Any]) -> None:
    """A screenshot pasted into the answer becomes an attachment of the card, and the answer lists its name and hands the card back to the agent."""
    pg = page_at("#/b/checkout/c/4")
    pg.wait_for_selector("#answer")
    pg.click("#answer")
    pg.keyboard.type("Use login.acme.dev")
    pg.evaluate("""() => {
      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='), c => c.charCodeAt(0));
      const dt = new DataTransfer();
      dt.items.add(new File([png], 'shot.png', {type: 'image/png'}));
      document.getElementById('answer').dispatchEvent(new ClipboardEvent('paste', {clipboardData: dt, bubbles: true, cancelable: true}));
    }""")
    pg.wait_for_function("() => document.querySelector('.files-in').textContent.includes('shot.png')")
    pg.click("#send-answer")
    pg.wait_for_function("() => !document.getElementById('answer')")
    c = api(page_at.base, "/api/b/checkout/cards/4")[1]
    assert [f["name"] for f in c["files"]] == ["shot.png"]
    reply = c["messages"][0]["reply"]["text"]
    assert "Use login.acme.dev" in reply and "shot.png" in reply
    assert c.get("assignee") != "user"


def test_history_short_then_all(page_at: Callable[[str], Any]) -> None:
    """History shows the newest 5 events and "Show all (N)" reveals the rest."""
    for i in range(6):
        api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "note", "card": "5", "text": f"step {i}"}]})
    pg = page_at("#/b/checkout/c/5")
    pg.click('#drawer .tabs button[data-tab="history"]')
    assert pg.locator("#drawer .ev").count() == 5
    pg.click("#drawer .more")
    assert pg.locator("#drawer .ev").count() >= 7


def test_stale_edit_reloads(page_at: Callable[[str], Any]) -> None:
    """Editing fields after an agent changed the card is refused: the page says so and shows the agent's version."""
    pg = page_at("#/b/checkout/c/5")
    pg.click("#drawer .sh .a")
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "set", "card": "5", "changes": {"estimate": "50h"}}]})
    pg.fill('#drawer input[name="due"]', "2027-01-31")
    pg.click("#drawer .sh .btn")
    pg.wait_for_function("() => document.getElementById('toast').textContent.includes('changed')")
    c = api(page_at.base, "/api/b/checkout/cards/5")[1]
    assert c["estimate"] == "50h" and c.get("due") != "2027-01-31"


def test_not_now_hides_request(page_at: Callable[[str], Any]) -> None:
    """Not now hides the request for this browser session without writing anything."""
    pg = page_at("#/b/checkout/c/4")
    pg.click("#drawer .qa button:has-text('Not now')")
    assert pg.locator("#answer").count() == 0
    assert api(page_at.base, "/api/b/checkout/cards/4")[1]["requests_open"] == 1

def test_send_to_agent_posts_the_card(page_at: Callable[[str], Any]) -> None:
    """The robot button in the drawer header asks the server for a terminal with the agent on the open card and says where it opened; the request is intercepted, so no terminal starts."""
    pg = page_at("#/b/checkout/c/3")
    seen: list[str] = []

    def fake(route: Any) -> None:
        seen.append(route.request.url)
        route.fulfill(status=202, content_type="application/json", body='{"dir": "/w/acme", "prompt": "x"}')

    pg.route("**/agent", fake)
    pg.wait_for_selector("#drawer.on #to-agent")
    pg.click("#to-agent")
    pg.wait_for_function("() => document.getElementById('toast').textContent.includes('/w/acme')")
    assert seen and seen[0].endswith("/api/b/checkout/cards/3/agent")
