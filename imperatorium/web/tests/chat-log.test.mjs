// The chat log: its window, diffing, find, follow/clear, export, held redraws, peer turns and the diff view's comments.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, between, evalJson, cat, assertIn, assertNotIn, find, j, SHARED, renderShell, CSS } from "./load.mjs";

/** The helpers after "what changed since you last looked", with `expr` JSON-written. */
const glanceJs = (expr) => {
  const body = between(SCRIPT, "// -- what changed since you last looked", "let ticks = 0;");

  return evalJson(cat(
    SHARED,
    " let selected = null;\n", body,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
};

describe("LogWindow", () => {
  /** A long chat draws its newest turns first; recent chats stay in the page. */
  const runJs = (expr) =>
    evalJson(between(SCRIPT, "const LOG_WINDOW", "function setLog") +
             "\nprocess.stdout.write(JSON.stringify(" + expr + "));");

  it("only the newest turns are drawn until asked", () => {
    assert.deepEqual(runJs(cat("[logStart(387, LOG_WINDOW), logStart(20, LOG_WINDOW),",
                               " logStart(387, LOG_WINDOW + LOG_STEP), logStart(387, 387)]")),
                     [327, 0, 127, 0]);
  });

  it("recent conversations are kept newest last", () => {
    const got = runJs(cat("(() => { for (let i = 0; i < CONV_KEEP + 2; i++) rememberConv('s' + i, [], 'g' + i);",
                          " rememberConv('s3', [1], 'new');",
                          " return [convCache.size, [...convCache.keys()][0],",
                          " [...convCache.keys()].pop(), convCache.get('s3').sig]; })()"));
    assert.deepEqual(got, [8, "s2", "s3", "new"]);
  });

  it("the window wires it up", () => {
    for (const needle of ["showCached()", "data-earlier", "want !== selected", "/api/voice/warm"]) {
      assertIn(needle, SCRIPT);
    }
  });

  it("positions in the log ignore the text zoom", () => {
    // The chat text size zooms each turn, and a zoomed element's offsetTop
    // is in zoomed units: prompt jumps and find overshot by the zoom
    // factor (2026-11-12, thousands of px at 15px text). Positions inside
    // the log come from bounding rects, via logY.
    assertNotIn(".offsetTop", SCRIPT);
    assertIn("const at = x => logY(x) - 8", SCRIPT);
    assertIn("logY(m)", SCRIPT);
    const body = between(SCRIPT, "function logY", "// -- jump between your prompts");
    const got = evalJson(cat(
      "const log = {scrollTop: 5000, clientTop: 0, getBoundingClientRect: () => ({top: 120})};",
      "const $ = () => log;", body,
      "process.stdout.write(JSON.stringify(logY({getBoundingClientRect: () => ({top: 400})})));"));
    assert.equal(got, 5280);
  });
});

describe("LogDiff", () => {
  /** The log keeps the elements of turns that did not change (logDiff says
   * which did); patchLog's DOM work is exercised in the browser. */
  const diff = (have, want) =>
    evalJson(between(SCRIPT, "function logDiff", "// What #log holds") +
             `\nprocess.stdout.write(JSON.stringify(logDiff(${j(have)}, ${j(want)})));`);
  const turns = (...pairs) => pairs.map(([i, sig]) => ({ i, sig }));

  it("nothing changed", () => {
    const t = turns([0, "a"], [1, "b"]);
    assert.deepEqual(diff(t, t), { gone: [], fresh: [], changed: [] });
  });

  it("a new turn and a finished one", () => {
    const have = turns([0, "a"], [1, "b"]);
    const want = turns([0, "a"], [1, "b2"], [2, "c"]);
    assert.deepEqual(diff(have, want), { gone: [], fresh: [2], changed: [1] });
  });

  it("showing earlier adds at the front and keeps the rest", () => {
    const have = turns([5, "e"], [6, "f"]);
    const want = turns([3, "c"], [4, "d"], [5, "e"], [6, "f"]);
    assert.deepEqual(diff(have, want), { gone: [], fresh: [3, 4], changed: [] });
  });

  it("a window that slides drops the oldest", () => {
    const have = turns([0, "a"], [1, "b"], [2, "c"]);
    const want = turns([1, "b"], [2, "c"], [3, "d"]);
    assert.deepEqual(diff(have, want), { gone: [0], fresh: [3], changed: [] });
  });

  it("a turn hidden by the display settings is gone", () => {
    const have = turns([0, "a"], [1, "b"]);
    assert.deepEqual(diff(have, turns([1, "b"])), { gone: [0], fresh: [], changed: [] });
  });

  it("the search changes only the turns it marks", () => {
    const have = turns([0, "a"], [1, "b|old"]);
    const want = turns([0, "a"], [1, "b|new"]);
    assert.deepEqual(diff(have, want), { gone: [], fresh: [], changed: [1] });
  });
});

const DIFF = [
  "diff --git a/src/app.py b/src/app.py", "index 1..2 100644", "--- a/src/app.py",
  "+++ b/src/app.py", "@@ -10,4 +10,5 @@ def main():", " keep", "-old", "+new", "+newer",
  " tail", "\\\\ No newline at end of file"].join("\\n");

describe("DiffComments", () => {
  it("lines know their file and number", () => {
    const got = glanceJs(`diffRows('${DIFF}').map(r => [r.cls, r.file || null, r.line || null, r.side || null])`);
    assert.deepEqual(got, [
      ["f", null, null, null], ["", null, null, null], ["", null, null, null],
      ["", null, null, null], ["hh", null, null, null],
      ["", "src/app.py", 10, "new"], ["r", "src/app.py", 11, "old"],
      ["a", "src/app.py", 11, "new"], ["a", "src/app.py", 12, "new"],
      ["", "src/app.py", 13, "new"], ["", null, null, null]]);
  });

  it("comments become one prompt", () => {
    const got = glanceJs(cat(
      "reviewPrompt([{file: 'a.py', line: 3, side: 'new', code: '  x = `1`', text: 'why?'},",
      " {file: 'b.py', line: 9, side: 'old', code: '', text: 'keep this\\nplease'}])"));
    assertIn("- `a.py:3` - `x = '1'`\n  why?", got);
    assertIn("- `b.py (removed line 9)`\n  keep this\n  please", got);
    assert.ok(got.startsWith("Review comments on your uncommitted changes"));
  });
});

describe("FindInChat", () => {
  const ITEMS = `[
 {speaker: 'you', blocks: [{kind: 'text', text: 'please fix the Parser'}]},
 {speaker: 'claude', blocks: [{kind: 'tool', name: 'Bash', summary: 'pytest -q'},
   {kind: 'result', text: 'boom', is_error: true}]},
 {speaker: 'claude', blocks: [{kind: 'thinking', text: 'parser again'},
   {kind: 'tool', name: 'Edit', summary: 'parser.py'}]},
 {speaker: 'claude', blocks: [{kind: 'result', text: 'ok', is_error: false}]}]`;

  it("text tool and failure searches", () => {
    const got = glanceJs(cat(
      "(() => { const it = ", ITEMS, "; return [findHits(it, 'parser', ''), findHits(it, '', ''),",
      " findHits(it, '', 'tool'), findHits(it, 'edit', 'tool'), findHits(it, '', 'fail'),",
      " findHits(it, 'parser', '', (i, b) => b.kind !== 'thinking')]; })()"));
    assert.deepEqual(got, [[0, 2], [], [1, 2], [2], [1], [0, 2]]);
  });

  it("the window wires it up", () => {
    for (const needle of ["id=cfind", "id=cfilter", "markFinds();", "resetFind();", 'data-i="${i}"']) {
      assertIn(needle, renderShell());
    }
  });
});

describe("FindWindow", () => {
  it("the header row has one Find button; the box, the filter and the arrows are in its window", async () => {
    const { renderShell } = await import("./load.mjs");
    const html = renderShell();
    const bar = html.slice(html.indexOf("<div id=findbar>"), html.indexOf("<div id=acts>"));
    const btn = bar.slice(0, bar.indexOf("<div id=findpop"));
    const pop = bar.slice(bar.indexOf("<div id=findpop"));
    assertIn("<button id=findbtn", btn);
    assertIn("Find</button>", btn);
    assertIn("hidden>", pop.slice(0, pop.indexOf(">") + 1));
    for (const id of ["id=cfind", "id=cfilter", "id=cfcount", "id=cfprev", "id=cfnext", "id=cfclose"]) {
      assertNotIn(id, btn);
      assertIn(id, pop);
    }
  });

  it("the button and ctrl+F open it; Esc, its close or the button again close it and clear the find", () => {
    assertIn('$("#findbtn").onclick = () => openFind($("#findpop").hidden);', SCRIPT);
    assertIn('e.preventDefault(); openFind(true); return; }', SCRIPT);
    const fn = between(SCRIPT, "function openFind(on){", "\n}");
    assertIn('if (on){ $("#cfind").focus(); $("#cfind").select(); return; }', fn);
    assertIn("resetFind(); drawLog();", fn);
    assertIn('if (t !== "log" && !$("#findpop").hidden) openFind(false);', SCRIPT);
  });

  it("the window floats under the button and fits a phone", () => {
    assertIn("#findpop{position:absolute;right:0;top:calc(100% + 4px);", CSS);
    assertIn("width:min(380px,calc(100vw - 32px))", CSS);
  });
});

describe("FollowClear", () => {
  // Peer request 2026-11-17: a session cleared with /clear opens its new
  // conversation, with the prompt box ready for the first prompt.
  const cleared = (before, list, selected) => evalJson(cat(
    "const key = s => s.sessionId || s.id;\n",
    between(SCRIPT, "function clearedInto(", "// Pure: the title counts"),
    "\nprocess.stdout.write(JSON.stringify(clearedInto(",
    before ? "new Map(" + j(before) + ")" : "null", ", ", j(list), ", ", j(selected), ")));"));

  it("a new id in a process an old one had is that one, cleared", () => {
    assert.deepEqual(cleared([["a", 7], ["b", 9]], [{ sessionId: "b", pid: 9 }, { sessionId: "c", pid: 7 }], "a"),
      { from: "a", to: "c" });
    // the old one left resumable, without its process, counts too
    assert.deepEqual(cleared([["a", 7]], [{ sessionId: "a" }, { sessionId: "c", pid: 7 }], "x"),
      { from: "a", to: "c" });
  });

  it("nothing on the first list, for a new process, a remote row, or an old one still running", () => {
    assert.equal(cleared(null, [{ sessionId: "c", pid: 7 }], "a"), null);
    assert.equal(cleared([["a", 7]], [{ sessionId: "a", pid: 7 }, { sessionId: "c", pid: 8 }], "a"), null);
    assert.equal(cleared([["a", 7]], [{ sessionId: "c", pid: 7, remote: true }], "a"), null);
    assert.equal(cleared([["a", 7]], [{ sessionId: "a", pid: 7 }, { sessionId: "c", pid: 7 }], "a"), null);
  });

  it("the selected one is followed first", () => {
    assert.deepEqual(cleared([["a", 7], ["b", 9]], [{ sessionId: "d", pid: 7 }, { sessionId: "c", pid: 9 }], "b"),
      { from: "b", to: "c" });
  });

  const follow = (selected, boxText, focused) => evalJson(cat(
    "let selected = ", j(selected), ", view = 'session'; const sessions = [{sessionId: 'c'}];\n",
    "const key = s => s.sessionId; const nameOf = s => s.sessionId; const calls = [];\n",
    "const box = {value: ", j(boxText), ", disabled: false, focus(){ calls.push('focus'); }};\n",
    "const say = {textContent: ''}; const $ = q => q === '#prompt' ? box : say;\n",
    "const document = {activeElement: ", focused ? "box" : "null", "};\n",
    "const pick = k => { selected = k; calls.push('pick ' + k); };\n",
    between(SCRIPT, "function catchCleared(", "function select(id)"),
    "\ncatchCleared({from: 'a', to: 'c'});",
    "process.stdout.write(JSON.stringify([selected, calls, say.textContent]));"));

  it("opens the new one and puts the keys in the prompt box", () => {
    assert.deepEqual(follow("a", "", false), ["c", ["pick c", "focus"], ""]);
    // the one you were on follows even with a draft in the box
    assert.deepEqual(follow("a", "half a thought", true), ["c", ["pick c", "focus"], ""]);
  });

  it("another session's clear is announced, not switched to", () => {
    for (const [text, focused] of [["half a thought", true], ["", false]]){
      const got = follow("b", text, focused);
      assert.deepEqual(got, ["b", [], "c was cleared"]);
    }
  });

  it("a clear goes before the start-time check, which misses it", () => {
    assertIn("if (cleared) catchCleared(cleared);\n  else catchStarted(", SCRIPT);
  });
});

describe("ExportMarkdown", () => {
  // Export as Markdown (2026-11-21, from the survey): View > Export as Markdown
  // saves the conversation - prompts and replies under headings, tool calls as
  // a list (a failed one with its error), thinking and plain results left out.
  const MD = between(SCRIPT, "function convMarkdown(", "\nasync function exportMarkdown(");

  const mdRun = expr => evalJson(cat(SHARED, "\n",
    MD, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  const ITEMS = `[
    {speaker: 'you', blocks: [{kind: 'text', text: 'fix the parser'}]},
    {speaker: 'claude', blocks: [{kind: 'thinking', text: 'hmm'}, {kind: 'text', text: 'Looking.'},
      {kind: 'tool', id: 't1', name: 'Bash', summary: 'pytest  -q'}]},
    {speaker: 'tool', blocks: [{kind: 'result', id: 't1', text: 'boom\\nmore', is_error: true}]},
    {speaker: 'claude', blocks: [{kind: 'tool', id: 't2', name: 'Edit', summary: 'parser.py'}]},
    {speaker: 'tool', blocks: [{kind: 'result', id: 't2', text: 'ok', is_error: false}]},
    {speaker: 'claude', blocks: [{kind: 'text', text: 'Fixed.'}]},
    {speaker: 'system', note: true, blocks: [{kind: 'text', text: 'Compacted'}]}]`;

  it("reads as the conversation did", () => {
    const md = mdRun(`convMarkdown(${ITEMS}, {name: 'die-reader-0d', cwd: 'C:/src/die', id: 'abc'})`);
    assert.equal(md, [
      "# die-reader-0d", "", "`C:/src/die` · session `abc`", "",
      "## You", "", "fix the parser", "",
      "## Claude", "", "Looking.", "",
      "- `Bash` pytest -q - **failed:** boom", "",
      "- `Edit` parser.py", "",
      "Fixed.", "",
      "_Compacted_", ""].join("\n"));
  });

  it("is offered in the View menu and saved under a safe name", () => {
    assertIn('data-act=markdown', renderShell());
    const names = mdRun("[mdName({name: 'a/b: c'}), mdName({name: '***'})]");
    assert.deepEqual(names, ["a-b-c.md", "conversation.md"]);
  });

  it("keeps a reply's order and reads a slash command as one", () => {
    const md = mdRun(`convMarkdown([
      {speaker: 'you', blocks: [{kind: 'text', text: '<command-name>/clear</command-name>\\n <command-message>clear</command-message>\\n <command-args></command-args>'}]},
      {speaker: 'you', blocks: [{kind: 'text', text: 'run it'}]},
      {speaker: 'claude', blocks: [{kind: 'tool', name: 'Bash', summary: 'git log'}, {kind: 'tool', name: 'Read', summary: 'a.txt'},
        {kind: 'text', text: 'It printed one line.'}]}], {name: 'x'})`);
    assert.equal(md, ["# x", "", "## You", "", "`/clear`", "", "run it", "",
      "## Claude", "", "- `Bash` git log", "- `Read` a.txt", "", "It printed one line.", ""].join("\n"));
  });
});

// A prompt the session's mod takes is not said to be in its inbox.
describe("SentVia", () => {
  it("says the mod took it, else the inbox", () => {
    const fn = between(SCRIPT, "function outcome(r){", "\n}\n") + "\n}\n";
    const got = evalJson(cat(fn, "process.stdout.write(JSON.stringify([",
      "outcome({action: 'inject', via: 'mod', session_name: 'die-reader-0d'}),",
      "outcome({action: 'inject', via: 'inbox', session_name: 'die-reader-0d'})]));"));
    assert.equal(got[0], "handed to die-reader-0d's mod - it goes in as your own words once the session is idle");
    assert.equal(got[1], "delivered to the inbox of die-reader-0d - it runs once the session accepts it");
  });

  it("says a slash command ran through the mod, not typed (2026-11-22)", () => {
    const fn = between(SCRIPT, "function outcome(r){", "\n}\n") + "\n}\n";
    const got = evalJson(cat(fn, "process.stdout.write(JSON.stringify([",
      "outcome({action: 'command', via: 'mod', command: '/effort high', session_name: 'tapes-88'}),",
      "outcome({action: 'command', via: 'mod', turn: true, command: '/simplify', session_name: 'tapes-88'}),",
      "outcome({action: 'command', command: '/effort high', session_name: 'tapes-88'})]));"));
    assert.deepEqual(got, ["ran /effort high in tapes-88", "started a turn with /simplify in tapes-88",
      "typed /effort high into tapes-88's terminal"]);
  });
});

describe("HeldRedraws", () => {
  /** The press-hold helpers, say/showSaid, with a stub DOM; `expr` after them. */
  const pressesJs = (expr) => {
    const body = between(SCRIPT, "const pressedIn", "\nfunction drawSessions") + "\n" + between(SCRIPT, "function setText(", "\n");
    return evalJson(cat(
      "const line = {textContent: ''}; const $ = () => line;",
      " let selected = 'a'; const timers = []; const setTimeout = f => timers.push(f);\n", body,
      "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  };

  /** A redraw between press and release would eat the click. */
  it("a redraw waits for the release and then runs once", () => {
    const got = pressesJs(cat(
      "(() => { let n = 0; const draw = () => n++;",
      " pressedIn.add('#sessions');",
      " const a = held('#sessions', draw), b = held('#sessions', draw), other = held('#status', draw);",
      " releasePresses(); const queued = timers.length; timers.forEach(f => f());",
      " return [a, b, other, queued, n, held('#sessions', draw)]; })()"));
    // held twice, once queued; another panel is not held; after the
    // release the draw runs once, and nothing is held any more.
    assert.deepEqual(got, [true, true, false, 1, 1, false]);
  });

  it("set text leaves equal text alone", () => {
    const got = pressesJs(cat(
      "(() => { let writes = 0; const el = {_t: 'x', get textContent(){ return this._t; },",
      " set textContent(v){ writes++; this._t = v; }};",
      " setText(el, 'x'); setText(el, 'y'); return [writes, el.textContent]; })()"));
    assert.deepEqual(got, [1, "y"]);
  });
});

describe("RedrawGuards", () => {
  /** Panels redrawn on a timer replace their content only when it changed. */
  it("timer panels are held while pressed", () => {
    const js = SCRIPT;
    for (const [fn, sel] of [["drawSessions", "#sessions"], ["drawStatus", "#status"]]) {
      const start = find(js, `function ${fn}(){`);
      assertIn(`held("${sel}", ${fn})`, js.slice(start, start + 200), fn);
    }
    const start = find(js, "function drawLog(force){");
    assertIn('held("#log", () => drawLog(force))', js.slice(start, start + 200));
    assertIn('["#sessions", "#status", "#log", "#decide"].forEach(holdPresses)', js);
    // The Decision Bar too: a request list redrawn under a press could put
    // a different request's Allow under the pointer (2026-12-12 review).
    const pend = find(js, "async function drawPending(){");
    assertIn('held("#decide", () => drawPending())', js.slice(pend, pend + 600));
    assertIn('window.addEventListener("pointerup", releasePresses, true)', js);
  });

  it("a ticking age does not count as a change to the session list (2026-12-12)", () => {
    const line = SCRIPT.slice(find(SCRIPT, "const sansAges ="), find(SCRIPT, ";\n", find(SCRIPT, "const sansAges =")) + 1);
    const got = evalJson(cat(line, "\nprocess.stdout.write(JSON.stringify([",
      "sansAges('<div>x · <span class=\"age\" data-since=\"5\">3s</span></div>'),",
      "sansAges('<div>x · <span class=\"age\" data-since=\"5\">4s</span></div>')]));"));
    assert.equal(got[0], got[1]);
    assert.equal(got[0], '<div>x · <span class="age" data-since="5"></span></div>');
    const draw = SCRIPT.slice(find(SCRIPT, "function drawSessions(){"), find(SCRIPT, "\n}\n", find(SCRIPT, "function drawSessions(){")));
    assertIn("const sig = sansAges(html);", draw);
    assertIn("else tickAges($(\"#sessions\"));", draw);
  });

  it("timer panels compare against what they drew", () => {
    const js = SCRIPT;
    for (const el of ["#sessions", "#meter", "#activity", "#curbody"]) {
      assertIn(`if ($("${el}").dataset.sig !== `, js, el);
    }
    assertIn("if (box.dataset.sig !== html){ box.innerHTML = html; box.dataset.sig = html; }", js);
    // innerHTML comes back in the browser's own quoting, so it is never
    // what was drawn: comparing against it redrew every time.
    assertNotIn(".innerHTML !== ", js);
  });
});

describe("PeerTurns", () => {
  const PEER = cat(
    "const teammateParts = () => null;\n",
    between(SCRIPT, "const SPEAKER =", "\n"), "\n",
    between(SCRIPT, "function mateTurn(it){", "\n}\n"), "\n}\n",
    between(SCRIPT, "function peerFrom(it, helperOf){", "\n}\n"), "\n}\n");

  const from = (it, helperOf) => evalJson(cat(PEER, "process.stdout.write(JSON.stringify(peerFrom(", j(it), ", ", j(helperOf || ""), ")));"));

  it("a delivered turn is named by who sent it; the person's are not", () => {
    assert.equal(from({ speaker: "peer", from: "reply from Helper h-7fd359 to request q_54d87ff1 (completed)", blocks: [] }),
      "reply from Helper h-7fd359 to request q_54d87ff1 (completed)");
    assert.equal(from({ speaker: "peer", blocks: [] }), "another session");
    assert.equal(from({ speaker: "you", blocks: [{ kind: "text", text: "hi" }] }), "");
    assert.equal(from({ speaker: "system", note: "task finished", blocks: [] }), "");
  });

  it("in a Helper's own conversation its prompts are the starting session's", () => {
    assert.equal(from({ speaker: "you", blocks: [{ kind: "text", text: "review this" }] }, "ledger"), "from ledger");
    assert.equal(from({ speaker: "claude", blocks: [] }, "ledger"), "");
  });

  it("drawn as its own kind of turn, in its own colour, never as yours", () => {
    const draw = between(SCRIPT, "function drawLog(force){", "\n}\n");
    assertIn('const from = peerFrom(it, helperOf);', draw);
    assertIn('from ? " peer-turn" : it.speaker === "you" ? " you-turn"', draw);
    assertIn('const helperOf = helperStarter(current());', draw);
    assertIn(".turn.peer-turn{background:color-mix(in srgb,var(--peer) 9%,transparent);box-shadow:inset 3px 0 var(--peer);", CSS);
    assertIn(".who.peer{color:var(--peer)", CSS);
    assert.equal((CSS.match(/--peer:#/g) || []).length, 2, "light and dark");
  });

  it("everything that looks for your prompts or Claude's reply tells them apart", () => {
    // A Helper Block may come as either; /copy's last reply is Claude's; the
    // Markdown export names the sender; the copy button says what it copies.
    assertIn('if (!it || (it.speaker !== "you" && it.speaker !== "peer")) return null;', SCRIPT);
    assertIn('it.speaker === "peer" ? (it.from || SPEAKER.peer)', SCRIPT);
    assertIn('if (it.speaker === "peer") return "the message";', SCRIPT);
  });
});
