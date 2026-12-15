// 2026-12-14 (user request): a button beside Settings switches whether
// Imperatorium drives the Stream Deck. Off, the surface lets the deck go,
// so Elgato's own software can have it.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, between, evalJson, j, cat, assertIn, assertLess, renderShell } from "./load.mjs";

const LOOK = between(SCRIPT, "function deckLook(d){", "\n}\n") + "\n}\n";
const look = (d) => evalJson(cat(LOOK, "process.stdout.write(JSON.stringify(deckLook(", j(d), ")));"));

describe("DeckButton", () => {
  it("hidden when no surface runs and the switch is on - nothing to switch", () => {
    assert.deepEqual(look({ ok: true, enabled: true, running: false }), { hidden: true });
    assert.deepEqual(look(null), { hidden: true });
    assert.deepEqual(look({ ok: false }), { hidden: true });
  });

  it("on and holding a deck: lit, naming it", () => {
    const l = look({ ok: true, enabled: true, running: true, connected: true, device: "Mk2", keys: 15 });
    assert.equal(l.hidden, false);
    assert.equal(l.on, true);
    assert.equal(l.dim, false);
    assertIn("drives the Stream Deck (Mk2, 15 keys). Click to let it go", l.title);
  });

  it("on with no deck plugged in: dimmed, and says so", () => {
    const l = look({ ok: true, enabled: true, running: true, connected: false });
    assert.equal(l.on, true);
    assert.equal(l.dim, true);
    assertIn("none is connected", l.title);
  });

  it("off: shown struck through even with no surface, so it can be turned back on", () => {
    for (const running of [true, false]) {
      const l = look({ ok: true, enabled: false, running });
      assert.equal(l.hidden, false);
      assert.equal(l.on, false);
      assertIn("Elgato's software can have it. Click to drive it again", l.title);
    }
    assertIn("#deckbtn .slash{display:none}", CSS);
    assertIn("#deckbtn.off .slash{display:inline}", CSS);
  });

  it("sits right after the Settings button", () => {
    const html = renderShell();
    assertLess(html.indexOf('id=setbtn'), html.indexOf('id=deckbtn'));
    assert.equal(html.slice(html.indexOf("id=setbtn"), html.indexOf("id=deckbtn")).match(/<button/g).length, 1,
      "no other button between them");
    assertIn('<button id=deckbtn class="tiny icon" hidden aria-pressed=false aria-label="Stream Deck">', html);
  });

  it("a click saves the switch the way Settings does, and asks again", () => {
    const click = between(SCRIPT, '$("#deckbtn").onclick = async () => {', "\n};\n");
    assertIn('post("/api/settings", {changes: {"streamdeck.enabled": on}})', click);
    assertIn("const on = !deckNow.enabled;", click);
    assertIn("showDeck();", click);
    assertIn('whileVisible(10000, showDeck, true);', SCRIPT);
    assertIn('get("/api/streamdeck")', SCRIPT);
  });
});
