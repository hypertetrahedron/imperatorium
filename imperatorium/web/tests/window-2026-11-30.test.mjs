// The window changes of 2026-11-30 (user request): the tile whose question
// or permission request is in the Decision Bar is marked, since the bar sits
// under whichever chat is open; a reviewed session can be put back to what
// it was (the tile's ↺, POST /api/unreviewed). Reviewing without input is
// in window-misc.test.mjs (ReviewedTests).
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, between, evalJson, cat, assertIn } from "./load.mjs";

describe("AskingTile", () => {
  const asking = (pending, s) => evalJson(cat(
    "const key = s => s.sessionId || s.id;\n",
    "const pendingNow = ", JSON.stringify(pending), ";\n",
    between(SCRIPT, "function asking(s){", "\n}\n"), "\n}\n",
    "process.stdout.write(JSON.stringify(asking(", JSON.stringify(s), ")));"));

  it("a tile is asking while the bar shows its request", () => {
    assert.equal(asking([{id: "1", session_id: "a"}], {sessionId: "a"}), true);
    assert.equal(asking([{id: "1", session_id: "a"}], {sessionId: "b"}), false);
    assert.equal(asking([], {sessionId: "a"}), false);
    // A request with no session names no tile.
    assert.equal(asking([{id: "1"}], {id: undefined}), false);
  });

  it("the tile, or the node folded over it, carries the mark", () => {
    assertIn('asking(s) ? " asking" : ""', SCRIPT);
    assertIn('const hid = kids.some(s => asking(s) && !shown.includes(s));', SCRIPT);
    assertIn('<div class="fam${shut ? " shut" : ""}${hid ? " asking" : ""}"', SCRIPT);
    assertIn(".s.asking,.fam.asking{background:var(--warnbg);box-shadow:inset 0 0 0 2px var(--warn)}", CSS);
  });

  it("each card names its session, so pointing at it points out the tile", () => {
    assertIn('<div class="dq" data-sk="${esc(i.session_id || "")}">', SCRIPT);
    assertIn('<div class="dq dqq" data-di="${esc(i.id)}" data-sk="${esc(i.session_id || "")}"', SCRIPT);
    assertIn(".s.asking.pointed{", CSS);
  });

  it("a new request redraws the tiles and brings its tile into view", () => {
    const fn = between(SCRIPT, "async function drawPending(){", "\n}\n");
    assertIn("drawSessions();", fn);
    assertIn("showAsker(items.filter(i => !before.has(i.id)));", fn);
  });
});

describe("NotReviewed", () => {
  it("a reviewed tile has ↺, wired to /api/unreviewed", () => {
    assertIn('const unrev = s.reviewed ? `<span data-unreview="${esc(key(s))}"', SCRIPT);
    assertIn('if ((el = t.closest("[data-unreview]"))) return unreview(el.dataset.unreview);', SCRIPT);
    assertIn('post("/api/unreviewed", {session_id: k})', SCRIPT);
  });
});
