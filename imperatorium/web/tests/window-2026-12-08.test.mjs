// 2026-12-08 (user reports): a tile whose ✕ could not close it had no way
// off the list; the status bar showed no model or mode until a session's
// first reply; a session waiting at its terminal (a startup question) looked
// idle in the window.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, ESC, between, evalJs, j, cat, assertIn, assertNotIn } from "./load.mjs";

const KEY = between(SCRIPT, "function key(", "\n") + "\n";

describe("CloseFailedTile", () => {
  const FAILED = between(SCRIPT, "function closeFailedHtml(", "\n}\n") + "\n}\n";
  const failed = (s, why) => evalJs(cat(ESC, "\n", KEY, FAILED,
    "\nprocess.stdout.write(closeFailedHtml(", j(s), ", ", j(why), "));"));

  it("says why on the tile, with Remove anyway", () => {
    const html = failed({ sessionId: "abc", pid: 42 }, "it would not exit (pid 42)");
    assertIn("Could not close: it would not exit (pid 42)", html);
    assertIn('data-force="abc"', html);
    assertIn("Remove anyway", html);
  });

  it("nothing when the close did not fail, or nothing is left running", () => {
    assert.equal(failed({ sessionId: "abc", pid: 42 }, undefined), "");
    assert.equal(failed({ sessionId: "abc" }, "refused"), "");
  });

  it("a failed close no longer goes only to the prompt box's line", () => {
    const close = between(SCRIPT, "async function closeSession(", "\n}\n");
    assertIn("closeFailed.set(k,", close);
    assertNotIn('say("could not close', close);
    assertIn("closeFailedHtml(s, closeFailed.get(key(s)))", between(SCRIPT, "function tile(", "\n}\n"));
    assertIn(".s .w.cf{", CSS);
  });

  it("Remove anyway is a forced dismiss, routed from the list", () => {
    const force = between(SCRIPT, "async function forceRemove(", "\n}\n");
    assertIn('post("/api/dismiss", {session_id: k, force: true})', force);
    assertIn('if ((el = t.closest("[data-force]"))) return forceRemove(el.dataset.force);', SCRIPT);
  });

  it("asks, naming the process left running", () => {
    const ASK = between(SCRIPT, "function forceAsk(", "\n}\n") + "\n}\n";
    const NAME = between(SCRIPT, "const nameOf =", "\n") + "\n";
    const ask = (s) => evalJs(cat(ESC, "\n", NAME, ASK, "\nprocess.stdout.write(forceAsk(", j(s), "));"));
    const local = ask({ sessionId: "abc", name: "proj", pid: 4242 });
    assertIn("pid 4242", local);
    assertIn("taskkill /PID 4242 /T /F", local);
    assertIn("Nothing is ended", local);
    assertIn("whatever runs on devbox is left alone", ask({ sessionId: "abc", name: "proj", remote: true, host: "devbox" }));
  });

  it("an unreachable host's tile gets a ✕ that removes it anyway", () => {
    const tile = between(SCRIPT, "function tile(", "\n}\n");
    assertIn("s.remote && s.unreachable && !s.provisional", tile);
    assertIn('`<span data-force="${esc(key(s))}"', tile);
  });

  it("a close of a session already gone says so", () => {
    assertIn('r.how === "gone"', between(SCRIPT, "async function closeSession(", "\n}\n"));
  });
});

describe("WaitingAtTerminal", () => {
  const TW = between(SCRIPT, "function termWaitHtml(", "// Whether the Decision Bar");
  const wait = (s) => evalJs(cat(ESC, "\n", KEY, TW, "\nprocess.stdout.write(termWaitHtml(", j(s), "));"));

  it("a session that has not reported in says so on its tile, with Show terminal", () => {
    const html = wait({ sessionId: "abc", terminal_wait: { since: 1, hints: [{ kind: "trust", text: "not trusted yet" }] } });
    assertIn("Probably asking whether to trust this folder", html);
    assertIn('data-termfocus="abc"', html);
    assertIn("not trusted yet", html);
    // With nothing predicted it still says why it may be waiting.
    const bare = wait({ sessionId: "abc", terminal_wait: { since: 1, hints: [] } });
    assertIn("No word from it since it started", bare);
    assertIn("how to resume", bare);
    assert.equal(wait({ sessionId: "abc" }), "");
  });

  it("needs you: its dot, its state and its group say so", () => {
    const STATE = between(SCRIPT, "function stateOf(", "\n}\n") + "\n}\n";
    const st = (s) => JSON.parse(evalJs(cat("const RUNNING = {busy: 'working'}; const WAITING = {};\n",
      "function tasksLabel(){ return 'tasks'; }\n", STATE,
      "\nprocess.stdout.write(JSON.stringify(stateOf(", j(s), ")));")));
    assert.deepEqual(st({ status: "idle", terminal_wait: { since: 1 } }), ["d-attn", "waiting at its terminal?"]);
    assert.deepEqual(st({ status: "idle" }), ["d-ready", "ready"]);
    // A permission request or failure it raised says more, and wins.
    assert.equal(st({ status: "idle", terminal_wait: { since: 1 }, attention: true, attention_kind: "failure",
      attention_reason: "login required" })[1], "login required");
  });

  it("is drawn on the tile and routed to the focus API", () => {
    assertIn("termWaitHtml(s)", between(SCRIPT, "function tile(", "\n}\n"));
    assertIn('if ((el = t.closest("[data-termfocus]"))) return showTerminal(el.dataset.termfocus);', SCRIPT);
    assertIn('post("/api/focus", {session_id: k})', between(SCRIPT, "async function showTerminal(", "\n}\n"));
    assertIn(".s .w.tw{", CSS);
  });
});

describe("StartDialogSaysWhatTheTerminalAsks", () => {
  const ASK = between(SCRIPT, "function spawnAsk(", "\n}\n") + "\n}\n";
  const EXP = between(SCRIPT, "function expectHtml(", "\n}\n") + "\n}\n";
  const ask = (p, confirm) => evalJs(cat(ESC, "\n", EXP, ASK, "\nprocess.stdout.write(JSON.stringify(spawnAsk(",
    j(p), ", ", j(confirm), ")));"));

  it("asks before starting when the terminal will stop at a dialog", () => {
    const got = JSON.parse(ask({ placement: "main", folder: "C:/w", where: "window",
      expect: [{ kind: "trust", text: "Claude Code has not been told to trust this folder" }] }, false));
    assertIn("Claude Code will ask in its terminal first.", got.body);
    assertIn("has not been told to trust this folder", got.body);
    assert.deepEqual(got.buttons.map(b => b[0]), ["start", "cancel"]);
  });

  it("a background start is told it has no terminal to answer in", () => {
    const got = JSON.parse(ask({ placement: "main", folder: "C:/w", where: "background",
      expect: [{ kind: "trust", text: "x" }] }, false));
    assertIn("no terminal to answer in", got.body);
  });

  it("nothing expected, nothing asked", () => {
    assert.equal(ask({ placement: "main", folder: "C:/w", expect: [] }, false), "null");
  });

  it("a restart says so in its sheet and after it", () => {
    assertIn("esc(RESTART_ASKS)", between(SCRIPT, "function confirmMode(", "\n}\n"));
    assertIn("esc(RESTART_ASKS)", between(SCRIPT, "function confirmSwitch(", "\n}\n"));
    assertIn("expectNotice(s, r.expect)", between(SCRIPT, "async function changeMode(", "\n}\n"));
    assertIn("expectNotice(s, r.expect)", between(SCRIPT, "async function switchSession(", "\n}\n"));
    const W = between(SCRIPT, "function expectWords(", "\n}\n") + "\n}\n";
    const words = (e) => evalJs(cat(W, "\nprocess.stdout.write(expectWords(", j(e), "));"));
    assert.equal(words([]), "");
    assertIn("answer it there: Trust it.", words([{ kind: "trust", text: "Trust it." }]));
  });
});

describe("StartingTileWaitsAtTerminal", () => {
  const PW = between(SCRIPT, "const PROV_WAIT_MS", "function provFailed(");
  const run = (p, now) => JSON.parse(evalJs(cat(PW, "\nprocess.stdout.write(JSON.stringify(provWaiting(", j(p), ", ", j(now), ")));")));

  it("a window session not listed after 15 s waits at its terminal, with what was predicted", () => {
    const p = { started: 1000, kind: "interactive", expect: [{ kind: "trust", text: "trust it" }] };
    assert.equal(run(p, 10000).terminal_wait, undefined);
    assert.deepEqual(run(p, 17000).terminal_wait, { since: 1, hints: [{ kind: "trust", text: "trust it" }] });
    assert.equal(run({ started: 1000, kind: "background" }, 60000).terminal_wait, undefined);
  });

  it("its tile says so, with no Show terminal (no process yet)", () => {
    assertIn('s.provisional ? (s.terminal_wait ? ["d-attn", "waiting at its terminal?"]', between(SCRIPT, "function tile(", "\n}\n"));
    const TW = between(SCRIPT, "function termWaitHtml(", "// Whether the Decision Bar");
    const html = evalJs(cat(ESC, "\n", KEY, TW, "\nprocess.stdout.write(termWaitHtml(",
      j({ sessionId: "starting-1", provisional: true, terminal_wait: { since: 1, hints: [{ kind: "trust", text: "t" }] } }), "));"));
    assertIn("answer it in its new terminal tab", html);
    assertNotIn("data-termfocus", html);
    assertIn("for (const p of keep) provWaiting(p, Date.now());", SCRIPT);
  });
});
