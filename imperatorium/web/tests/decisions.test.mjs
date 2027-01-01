// Questions and permissions: cards, keys, the asking tile, waiting at the terminal, and attention.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, SHARED, CSS, ESC, between, evalJs, j, cat, assertIn, assertNotIn, assertLess, evalJsLater,
  renderShell, find, runFns as run, evalJson,
} from "./load.mjs";

const Q = (header, question, labels, multi) =>
  ({ header, question, multiSelect: !!multi, options: labels.map((label) => ({ label, description: "" })) });

const KEY = between(SCRIPT, "function key(", "\n") + "\n";

describe("QuestionCardPages", () => {
  /** questionHtml for request `i`. */
  const card = (i) => evalJs(cat(ESC, "\n",
    "const folder = c => String(c).split(/[\\\\/]/).pop();\n",
    "const hostTag = () => '';\n",
    between(SCRIPT, "function questionHtml(", "// Pure: what each question of a card"),
    "\nprocess.stdout.write(questionHtml(", j(i), "));"));

  it("several questions show one at a time, with a tab each and a Submit tab", () => {
    const html = card({ id: "p1", cwd: "C:\\w\\proj", questions: [
      Q("Auth", "Which auth?", ["OAuth", "JWT"]), Q("DB", "Which database?", ["Postgres", "SQLite"], true)] });
    assertIn('data-qtab="0"', html);
    assertIn('data-qtab="1"', html);
    assertIn('class="qtab qsubmit" role="tab" data-qtab="2"', html);
    // The first page shows; the second and the review wait.
    assertIn('data-k="0" data-multi=""\n      data-q="Which auth?">', html);
    assertIn('data-q="Which database?" hidden>', html);
    assertIn('<div class="qrev" data-k="2" hidden>', html);
    // Numbered choices for one answer, boxes for any number.
    assertIn('<span class="qn">1.</span>OAuth', html);
    assertIn('<span class="qn">&#9744;</span>Postgres', html);
    assertIn("Submit answers</button>", html);
    assertLess(html.indexOf('data-qstep="-1"'), html.indexOf('data-qtab="0"'));
  });

  it("one question has no tabs", () => {
    const html = card({ id: "p2", cwd: "/w/proj", questions: [Q("Go", "Ship it?", ["Yes", "No"])] });
    assertNotIn("qtabs", html);
    assertNotIn("qrev", html);
    assertIn('<span class="chip">Go</span>', html);
    assertIn("Submit answer</button>", html);
  });

  it("a redraw keeps the page and the choices", () => {
    assertIn("keepQuestions();\n  $(\"#decide\").innerHTML", SCRIPT);
    assertIn("show(kept ? kept.at : 0);", SCRIPT);
  });
});

describe("AskRecordPages", () => {
  /** askHtml for block `b`, answered with `result` (or not yet). */
  const record = (b, result) => evalJs(cat(ESC, "\n",
    "let pendingNow = [];\n",
    "const toolResults = new Map(", j(result == null ? [] : [[b.id, result]]), ");\n",
    between(SHARED, "function answersOf(", "function toolHtml("),
    "\nprocess.stdout.write(askHtml(", j(b), "));"));

  it("several questions page by tab, the answered ones ticked", () => {
    const html = record({ id: "toolu_1", session: "s", questions: [
      Q("Auth", "Which auth?", ["OAuth", "JWT"]), Q("DB", "Which database?", ["Postgres"])] },
      '"Which auth?"="JWT"');
    assertIn('<div class="askq many">', html);
    assertIn('name="aq-toolu_1" id="aq-toolu_1-0" checked>', html);
    assertIn('<label for="aq-toolu_1-0" title="Which auth?">&#9746; Auth</label>', html);
    assertIn('<label for="aq-toolu_1-1" title="Which database?">&#9744; DB</label>', html);
    assert.equal(html.split('<section class="askp">').length - 1, 2);
    assertIn(".askq.many .askp{display:none}", CSS);
    assertIn(".askq input.ar:nth-of-type(4):checked~.askp:nth-of-type(4)", CSS);
  });

  it("one question is shown whole, as before", () => {
    const html = record({ id: "t2", session: "s", questions: [Q("Go", "Ship it?", ["Yes"])] });
    assertIn('<div class="askq">', html);
    assertNotIn("asktabs", html);
  });
});

describe("CentredQuestions", () => {
  it("no question goes through the browser's confirm()", () => {
    assert.equal(/\bconfirm\([^)]/.test(SCRIPT), false);
    for (const want of ['await askYes(bg ? "Stop session" : "Close session"', 'await askYes("Remove session"',
                        'await askYes("Worktree", ask.text, ask.yes', 'await askYes("Worktree", r.error']) {
      assertIn(want, SCRIPT);
    }
  });

  it("only the yes button says yes", async () => {
    const fn = between(SCRIPT, "async function askYes(", "\n}\n") + "\n}\n";
    const ask = answer => evalJsLater(cat(ESC, "\nlet seen;\n",
      "const spawnDialog = (title, a) => { seen = {title, a}; return Promise.resolve(", JSON.stringify(answer), "); };\n",
      fn, "askYes('Close session', 'Close <x>?', 'Close it', 'danger').then(ok => ",
      "process.stdout.write(JSON.stringify({ok, seen})));"));
    const yes = JSON.parse(await ask("yes"));
    assert.equal(yes.ok, true);
    assert.equal(yes.seen.title, "Close session");
    assertIn("Close &lt;x&gt;?", yes.seen.a.body);
    assert.deepEqual(yes.seen.a.buttons, [["yes", "Close it", "danger"], ["cancel", "Cancel", "ghost"]]);
    assert.equal(JSON.parse(await ask("cancel")).ok, false);
  });

  it("the dialog is centred, the other pop-ups keep their place", () => {
    assertIn("#spawnbox{align-items:center;padding-top:0}", CSS);
    assertIn("align-items:flex-start;padding-top:6vh", CSS);
  });
});

describe("PermissionCards", () => {
  /** drawPending with /api/pending answering `items`: the banner's HTML. */
  const banner = (items) => evalJsLater(cat(ESC, "\n",
    "const els = {};\n",
    "const $ = s => (els[s] = els[s] || {hidden: false, innerHTML: '', textContent: '', addEventListener(){}});\n",
    "const document = {querySelectorAll: () => []};\n",
    "const folder = c => String(c).split(/[\\\\/]/).pop();\n",
    "let pendingNow = []; const wireQuestion = () => {}, keepQuestions = () => {};\n",
    "const drawSessions = () => {}, sessions = [], selected = null;\n",
    "const held = () => false, performance = {now: () => 0};\n",
    "const get = async () => ({pending: ", j(items), "});\n",
    between(SCRIPT, "let pendingSig = \"\";", "// An AskUserQuestion parked"),
    "\ndrawPending().then(() => process.stdout.write($('#decide').innerHTML));"));

  it("a remote host's request names the host first", async () => {
    const html = await banner([{ id: "a", cwd: "/home/les/src/die-reader", tool: "Bash",
                                 input: "rm -rf build", host: "developmenthost1" }]);
    assertIn('<span class="dqhost" title="a session on developmenthost1">developmenthost1</span><b>die-reader</b> wants Bash', html);
  });

  it("a local one has no host, and every card can go to the console", async () => {
    const html = await banner([{ id: "b", cwd: "C:\\w\\proj", tool: "Edit", input: "a.rs" }]);
    assertNotIn("dqhost", html);
    assertIn('data-dv="pass" data-di="b"', html);
    assertIn(">Console</button>", html);
  });
});

describe("PermissionCardPlacementTests", () => {
  it("parked requests sit at the foot of the chat", () => {
    const page = renderShell();
    assertLess(page.indexOf("id=log"), page.indexOf("id=decide"));
    assertLess(page.indexOf("id=decide"), page.indexOf("id=ask"));
  });
});

describe("DecisionKeys", () => {
  it("A allows and D denies the first permission request, only when one is there", () => {
    assert.deepEqual(run(["decisionKey"], cat(
      "[decisionKey('a', true), decisionKey('d', true), decisionKey('x', true), decisionKey('a', false)]")),
      ["allow", "deny", null, null]);
  });

  it("A and D never reach a question card's buttons (2026-12-12 review)", () => {
    // Question cards are `dq dqq` and carry data-dv buttons (Submit,
    // Decline); the keys' selector must skip them.
    const line = SCRIPT.slice(find(SCRIPT, "const permissionButton ="), find(SCRIPT, ";\n", find(SCRIPT, "const permissionButton =")) + 1);
    const sel = evalJson(cat(line, "\nprocess.stdout.write(JSON.stringify([permissionButton(), permissionButton('deny')]));"));
    assert.deepEqual(sel, ['#decide .dq:not(.dqq) [data-dv]', '#decide .dq:not(.dqq) [data-dv="deny"]']);
    const keys = SCRIPT.slice(find(SCRIPT, "const verdict = decisionKey("), find(SCRIPT, "return;\n  }", find(SCRIPT, "const verdict = decisionKey(")));
    assertIn("permissionButton(verdict)", keys);
    assertNotIn("#decide .dq [data-dv", SCRIPT);
  });

  it("the stream's pending event reads the requests at once", () => {
    assertIn('es.addEventListener("pending"', SCRIPT);
    assertIn("A allow · D deny", SCRIPT);
  });
});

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

describe("NextWaiting", () => {
  it("goes to blocked sessions first, then failed, then finished, oldest first in each", () => {
    const list = [
      {id: "done-old", attention: true, attention_kind: "complete", attention_since: 1},
      {id: "fail", attention: true, attention_kind: "failure", attention_since: 2},
      {id: "blocked-new", attention: true, attention_since: 9},
      {id: "blocked-old", attention: true, attention_since: 5},
      {id: "quiet"}];
    const order = run(["wantRank", "nextWaiting"], cat(
      "(() => { const l = ", j(list), "; const out = []; let k = null;",
      " for (let i = 0; i < 5; i++){ k = nextWaiting(l, k); out.push(k); } return out; })()"));
    assert.deepEqual(order, ["blocked-old", "blocked-new", "fail", "done-old", "blocked-old"]);
  });
});

describe("NeverPrompted", () => {
  it("a background job with no first message yet reads ready, not blocked", () => {
    const got = run([], cat(
      "[stateOf({kind: 'background', state: 'blocked', status: 'idle', never_prompted: true}),",
      " stateOf({kind: 'background', state: 'blocked', status: 'idle'})]"));
    assert.deepEqual(got[0], ["d-ready", "ready"]);
    assert.deepEqual(got[1], ["d-done", "blocked"]);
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

describe("Attention", () => {
  /** The helpers after "what changed since you last looked", with `expr` JSON-written. */
  const glanceJs = (expr) => {
    const body = between(SCRIPT, "// -- what changed since you last looked", "let ticks = 0;");

    return evalJson(cat(
      SHARED,
      " let selected = null;\n", body,
      "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  };

  it("only sessions that start waiting are announced", () => {
    const got = glanceJs(cat(
      "(() => { const list = [{id: 'a', attention: true}, {id: 'b', attention: true}, {id: 'c'}];",
      " return [newlyWaiting(null, list).length,",
      " newlyWaiting(new Set(['a']), list).map(key)]; })()"));
    assert.deepEqual(got, [0, ["b"]]);
  });

  it("a session that just started is found, to be announced", () => {
    const got = glanceJs(cat(
      "(() => { const now = 2e9, old = {id: 'old', startedAt: (now - 5000) * 1000},",
      " a = {id: 'a', startedAt: (now - 10) * 1000}, b = {id: 'b', startedAt: now - 5},",
      " stale = {id: 'stale', startedAt: (now - 1000) * 1000}, bare = {id: 'bare'};",
      " return [newlyStarted(null, [old, a], now),",
      " newlyStarted(new Set(['old']), [old, a, b], now),",
      " newlyStarted(new Set(['old']), [old, stale, bare], now),",
      " newlyStarted(new Set(['old', 'a']), [old, a], now)]; })()"));
    assert.deepEqual(got, [null, "b", null, null]);
    assertIn("catchStarted(newlyStarted(", SCRIPT);
  });

  it("title counts waiting sessions", () => {
    assert.deepEqual(glanceJs("[titleFor(0), titleFor(3)]"), ["Imperatorium", "(3) Imperatorium"]);
  });

  it("next waiting goes longest wait first and wraps", () => {
    const got = glanceJs(cat(
      "(() => { const l = [{id: 'x'}, {id: 'new', attention: true, attention_since: 50},",
      " {id: 'old', attention: true, attention_since: 10}];",
      " return [nextWaiting(l, 'x'), nextWaiting(l, 'old'), nextWaiting(l, 'new'),",
      " nextWaiting([{id: 'x'}], 'x')]; })()"));
    assert.deepEqual(got, ["old", "new", "old", null]);
  });

  it("the window wires it up", () => {
    const page = renderShell();
    for (const needle of ["id=fav", "id=jumpbox", "id=jq", 'new EventSource("/api/stream")',
                          "openStream();", "gotSessions(", "goWaiting()"]) {
      assertIn(needle, page);
    }
  });
});
