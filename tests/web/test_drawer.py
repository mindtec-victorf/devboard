from typing import Any, Callable

from conftest import api


def test_drawer_tabs(page_at: Callable[[str], Any]) -> None:
    """Card 3 opens in the drawer on Conversation, which starts with the description post; Files shows the attachment; Esc closes and goes back to the board."""
    pg = page_at("#/b/checkout/c/3")
    pg.wait_for_selector("#drawer.on")
    assert [t.strip() for t in pg.locator("#drawer .tabs button").all_inner_texts()][0].startswith("Conversation")
    assert pg.locator("#drawer .db .op").count() == 1
    assert pg.locator("#drawer .ev").count() >= 1
    pg.click('#drawer .tabs button[data-tab="files"]')
    pg.wait_for_selector("#drawer .file")
    assert "fraud-checks-prd.md" in pg.inner_text("#drawer .files")
    pg.keyboard.press("Escape")
    pg.wait_for_function("() => location.hash === '#/b/checkout'")
    pg.wait_for_selector("#drawer:not(.on)", state="attached")


def test_request_highlighted(page_at: Callable[[str], Any]) -> None:
    """The open request of card 4 is a highlighted bubble that holds the answer box."""
    pg = page_at("#/b/checkout/c/4")
    pg.wait_for_selector("#drawer.on .msg.ask #answer")
    assert "Which domain should the passkey use?" in pg.inner_text("#drawer .msg.ask")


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


def test_timeline_newest_then_all(page_at: Callable[[str], Any]) -> None:
    """The conversation shows the newest 40 items and "Show N earlier" reveals the rest."""
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "note", "card": "5", "text": f"step {i}"} for i in range(45)]})
    pg = page_at("#/b/checkout/c/5")
    pg.wait_for_selector("#drawer.on .ev")
    assert pg.locator("#drawer .ev, #drawer .msg").count() == 40
    pg.click("#drawer .more")
    assert pg.locator("#drawer .ev, #drawer .msg").count() >= 45


def test_stale_edit_reloads(page_at: Callable[[str], Any]) -> None:
    """Editing a field chip after an agent changed the card is refused: the page says so and shows the agent's version."""
    pg = page_at("#/b/checkout/c/5")
    pg.click("#drawer .chips button:has-text('Due')")
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "set", "card": "5", "changes": {"estimate": "50h"}}]})
    pg.fill('#drawer input[name="due"]', "2027-01-31")
    pg.wait_for_function("() => document.getElementById('toast').textContent.includes('changed')")
    c = api(page_at.base, "/api/b/checkout/cards/5")[1]
    assert c["estimate"] == "50h" and c.get("due") != "2027-01-31"


def test_chip_edit_saves(page_at: Callable[[str], Any]) -> None:
    """A field chip edits in place: Enter saves the new value."""
    pg = page_at("#/b/checkout/c/5")
    want = (api(page_at.base, "/api/b/checkout/cards/5")[1].get("priority") or 0) % 3 + 1
    pg.click("#drawer .chips button:has-text('Priority')")
    pg.fill('#drawer input[name="priority"]', str(want))
    pg.press('#drawer input[name="priority"]', "Enter")
    pg.wait_for_function("() => [...document.querySelectorAll('#drawer .chip')].some(c => c.textContent.startsWith('Priority:'))")
    assert api(page_at.base, "/api/b/checkout/cards/5")[1]["priority"] == want


def test_markdown_and_quote(page_at: Callable[[str], Any]) -> None:
    """Messages render bold, links and lists as elements and never as HTML; Quote puts the message on top of the box and the sent message starts with it."""
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": [{"op": "message", "card": "5", "by": "claude", "text": "**ok** see [docs](https://e.com)\n\n- one\n- two\n\n<img src=x onerror=alert(1)>"}]})
    pg = page_at("#/b/checkout/c/5")
    bub = pg.locator("#drawer .msg").last
    bub.wait_for()
    assert bub.locator(".md b").inner_text() == "ok"
    assert bub.locator('.md a[href="https://e.com"]').count() == 1
    assert bub.locator(".md ul li").count() == 2
    assert bub.locator("img").count() == 0
    bub.locator(".q").click()
    pg.wait_for_selector("#drawer .compose .quote")
    pg.fill("#compose", "agreed")
    pg.click("#drawer .compose .btn")
    pg.wait_for_function("() => !document.querySelector('#drawer .compose .quote')")
    last = api(page_at.base, "/api/b/checkout/cards/5")[1]["messages"][-1]["text"]
    assert last.startswith("> **") and "**ok** see" in last and last.endswith("agreed")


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


def test_thread_folds_and_replies(page_at: Callable[[str], Any]) -> None:
    """A message with more than two answers shows its thread folded as "3 replies" and opens on click; Reply adds an answer to the thread."""
    ops = [{"op": "message", "card": "5", "text": "plan?"}] + [{"op": "reply", "card": "5", "n": 1, "text": f"r{i}"} for i in range(3)]
    api(page_at.base, "/api/ops", {"board": "checkout", "ops": ops})
    pg = page_at("#/b/checkout/c/5")
    bub = pg.locator('#drawer .msg[data-n="1"]')
    bub.locator(".tlink").wait_for()
    assert "3 replies" in bub.locator(".tlink").inner_text()
    bub.locator(".tlink").click()
    assert pg.locator('#drawer .msg[data-n="1"] .thr .rep').count() == 3
    pg.locator('#drawer .msg[data-n="1"] .rq').click()
    pg.fill("#reply-box", "r3")
    pg.click("#send-reply")
    pg.wait_for_function("() => document.querySelectorAll('#drawer .msg[data-n=\"1\"] .thr .rep').length === 4")
    assert [r["text"] for r in api(page_at.base, "/api/b/checkout/cards/5")[1]["messages"][0]["replies"]] == ["r0", "r1", "r2", "r3"]
