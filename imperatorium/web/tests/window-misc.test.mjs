// The window's press-hold redraw guards, task rows, awaited panel, reviewed
// logic, log diff and teammate messages (the window script).
// Ported from test_ui.py: SendLine, HeldRedraws, RedrawGuards, TileTasks,
// AwaitedPanel, ReviewedTests, PermissionCardPlacementTests, WorkPulseTests,
// LogDiff, TeammateMessages.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, CSS, ESC, between, tail, find, evalJs, evalJsLater, evalJson, j, cat, renderShell, renderMatrix,
  runRenderer as run, assertIn, assertNotIn, assertLess,
} from "./load.mjs";

/** The press-hold helpers, say/showSaid, with a stub DOM; `expr` after them. */
const pressesJs = (expr) => {
  const body = between(SCRIPT, "const pressedIn", "\nfunction drawSessions") + "\n" + between(SCRIPT, "function setText(", "\n");
  return evalJson(cat(
    "const line = {textContent: ''}; const $ = () => line;",
    " let selected = 'a'; const timers = []; const setTimeout = f => timers.push(f);\n", body,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
};

describe("SendLine", () => {
  /** The line under the prompt box belongs to the session it is about. */
  it("switching hides it and switching back shows it", () => {
    const got = pressesJs(cat(
      "(() => { say('refused: no inbox'); const a = line.textContent;",
      " selected = 'b'; showSaid(); const b = line.textContent;",
      " selected = 'a'; showSaid(); return [a, b, line.textContent]; })()"));
    assert.deepEqual(got, ["refused: no inbox", "", "refused: no inbox"]);
  });

  it("a reply after a switch is kept for its session", () => {
    const got = pressesJs(cat(
      "(() => { say('sending…', 'a'); selected = 'b'; showSaid();",
      " say('refused', 'a'); const onB = line.textContent;",
      " selected = 'a'; showSaid(); return [onB, line.textContent]; })()"));
    assert.deepEqual(got, ["", "refused"]);
  });
});

describe("HeldRedraws", () => {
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

describe("TileTasks", () => {
  /** The folded list of what a session has going, at the foot of its tile. */
  const runJs = (code) =>
    evalJson(cat(
      "const RUNNING = {busy: 1, shell: 1};\n",
      "function age(t){ return t ? Math.round(Date.now()/1000 - t) + 's' : ''; }\n",
      "const clock = () => '14:07', timeZone = 'local';\n",
      between(SCRIPT, "const TASK_MARK", "function foldTasks("), "\n", code));

  it("the list and its summary", () => {
    const got = runJs(cat(
      "const s = {status: 'busy', doing: 'Bash pytest', doing_since: 1, work: {processes: 2}};",
      "const l = taskList(s, [{id: 'b1', kind: 'shell', label: 'npm run dev'},",
      "                      {id: 'a1', kind: 'agent', label: 'explore'},",
      "                      {id: 'b0', kind: 'shell', label: 'old', done: true, ended: 1},",
      "                      {id: 'mcp', kind: 'mcp', label: 'chrome'}]);",
      "process.stdout.write(JSON.stringify([l.running.map(t => [t.id, t.kind]),",
      " l.done.map(t => t.id), l.extra.map(t => t.id), l.mcp && l.mcp.id,",
      " taskSummary(l.running), taskSummary([])]));"));
    const [running, done, extra, mcp, summary, empty] = got;
    assert.deepEqual(running, [["tool", "tool"], ["b1", "shell"], ["a1", "agent"], ["processes", "process"]]);
    // What ended stays out of the running list, under its own row.
    assert.deepEqual(done, ["b0"]);
    // MCP servers are the tile's own line, not one of its tasks (2026-11-16).
    assert.deepEqual(extra, []);
    assert.equal(mcp, "mcp");
    // Every running row is counted, the processes row by how many it is.
    assert.equal(summary, "1 tool call · 1 shell · 1 subagent · 2 processes");
    assert.equal(empty, "none running");
  });

  it("an artifact watch is listed, not counted as running", () => {
    // 2026-11-28: Claude Code's live subscription on a published artifact
    // read as "waiting on 1 monitor".
    const got = runJs(cat(
      "const esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/\"/g, '&quot;');",
      "let taskView = null, idleOpen = false, doneOpen = false;",
      between(SCRIPT, "function taskRow(", "// -- hook errors"),
      "const l = taskList({status: 'idle', artifact_watches: [{id: 's7', url: 'https://claude.ai/artifact/abc'}]}, []);",
      "let watchesOpen = true;",
      between(SCRIPT, "function watchesHtml(", "const taskShown"),
      "process.stdout.write(JSON.stringify([l.running.length, l.extra.length, l.watches.map(t => [t.kind, t.label]),",
      " taskSummary(l.running), taskItems(l, 100), watchesHtml(l.watches, 100), watchesHtml([], 100)]));"));
    const [running, extra, watches, summary, items, html, none] = got;
    assert.equal(running, 0);
    // Not among the tasks: under a Watches line of its own (2026-11-28).
    assert.equal(extra, 0);
    assert.equal(items, "");
    assert.deepEqual(watches, [["watch", "https://claude.ai/artifact/abc"]]);
    assert.equal(summary, "none running");
    assertIn("Watches · 1", html);
    assertIn("data-watches-toggle", html);
    // It opens the artifact, not the task view (it has no output to show).
    assertIn('data-watch="https://claude.ai/artifact/abc"', html);
    assertNotIn("data-task=", html);
    // No watches, no line.
    assert.equal(none, "");
  });

  it("the Watches line is drawn only while there are watches", () => {
    const draw = (watches) => evalJson(cat(ESC, "\n",
      "const RUNNING = {busy: 1, shell: 1}; const age = () => '';\n",
      "const localStorage = {getItem: () => null, setItem() {}};\n",
      "const box = {classList: {toggle() {}}, dataset: {}, innerHTML: ''};\n",
      "const wt = {open: null, classList: {toggle(c, on) { wt.open = on; }}, dataset: {}, innerHTML: ''};\n",
      "const document = {querySelector: q => q.includes('.sc') ? sc : q.includes('.wt') ? wt : box}; const sc = {classList: {toggle() {}}, dataset: {}, innerHTML: ''};\n",
      "let selected = 'a', procFor = 'a', procTasks = [];\n",
      "const current = () => ({status: 'idle', artifact_watches: ", j(watches), "});\n",
      between(SCRIPT, "let tasksOpen = false", "const taskShown"),
      "\nwatchesOpen = true; drawTileTasks(); process.stdout.write(JSON.stringify([wt.innerHTML, wt.open, box.innerHTML]));"));
    const [html, open, tasks] = draw([{ id: "s1", url: "https://claude.ai/artifact/a" },
                                      { id: "s2", url: "https://claude.ai/artifact/b" }]);
    assertIn("Watches · 2", html);
    assertLess(html.indexOf("artifact/a"), html.indexOf("artifact/b"));
    assert.equal(open, true);
    assertNotIn("artifact/a", tasks);
    assert.equal(draw([])[0], "");
    assertIn('<div class="tk"></div><div class="wt"></div>', SCRIPT);
    assertIn(".s .wt:empty{display:none}", CSS);
  });

  it("work only the Stop hook reports is named and counted", () => {
    // 2026-11-28: an MCP task was counted ("waiting on tasks") but never listed.
    const got = runJs(cat(
      "const esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/\"/g, '&quot;');",
      "let taskView = null, idleOpen = false, doneOpen = false;",
      between(SCRIPT, "function taskRow(", "// -- hook errors"),
      "const l = taskList({status: 'idle', other_tasks: [{id: 'm1', type: 'MCP task', description: 'export'}]}, []);",
      "process.stdout.write(JSON.stringify([l.running.map(t => [t.kind, t.label]), taskSummary(l.running), taskItems(l, 100)]));"));
    const [running, summary, html] = got;
    assert.deepEqual(running, [["other", "MCP task · export"]]);
    assert.equal(summary, "1 task");
    assertIn("MCP task · export", html);
    // It has no output to open.
    assertNotIn("data-task=", html);
  });

  it("only processes is not none running", () => {
    const got = runJs(cat(
      "const l = taskList({status: 'idle', work: {processes: 1}}, []);",
      "process.stdout.write(JSON.stringify(taskSummary(l.running, l.idle)));"));
    assert.equal(got, "1 process");
  });

  it("idle teammates are listed not counted as running", () => {
    const got = runJs(cat(
      "const l = taskList({status: 'idle'}, [{id: 'w1', kind: 'agent', label: 'wait', idle: true},",
      "                                    {id: 'w2', kind: 'agent', label: 'wait'}]);",
      "process.stdout.write(JSON.stringify([l.running.map(t => t.id), l.idle.map(t => t.id),",
      " taskSummary(l.running)]));"));
    assert.deepEqual(got, [["w2"], ["w1"], "1 subagent"]);
  });

  /** drawTileTasks into a stub tile: the list's HTML, Idle Agents folded or open. */
  const drawn = (tasks, idleOpen) =>
    evalJs(cat(ESC, "\n",
      "const RUNNING = {busy: 1, shell: 1}; const age = () => '';\n",
      "const localStorage = {getItem: () => null, setItem() {}};\n",
      "const box = {classList: {toggle() {}}, dataset: {}, innerHTML: ''};\n",
      "const wt = {classList: {toggle() {}}, dataset: {}, innerHTML: ''};\n",
      "const document = {querySelector: q => q.includes('.sc') ? sc : q.includes('.wt') ? wt : box}; const sc = {classList: {toggle() {}}, dataset: {}, innerHTML: ''};\n",
      "let selected = 'a', procFor = 'a', procTasks = ", j(tasks), ";\n",
      "const current = () => ({status: 'idle'});\n",
      between(SCRIPT, "let tasksOpen = false", "const taskShown"),
      "\nidleOpen = ", j(idleOpen), "; drawTileTasks(); process.stdout.write(box.innerHTML);"));
  const TEAM = [
    { id: "w1", kind: "agent", label: "reviewer", idle: true },
    { id: "w2", kind: "agent", label: "tester", idle: true },
    { id: "a1", kind: "agent", label: "builder", current: { name: "Bash", summary: "cargo test" } },
    { id: "d1", kind: "shell", label: "old", done: true, ended: 1 },
  ];

  it("idle agents fold under their own row, between the tasks and what ended", () => {
    const html = drawn(TEAM, false);
    assertIn("Idle Agents (2)", html);
    assertLess(html.indexOf('data-task="a1"'), html.indexOf("Idle Agents"));
    assertLess(html.indexOf("Idle Agents"), html.indexOf("Recently completed"));
    // Folded: the idle ones are not listed.
    assertNotIn('data-task="w1"', html);
    const open = drawn(TEAM, true);
    assertLess(open.indexOf("Idle Agents"), open.indexOf('data-task="w1"'));
    assertLess(open.indexOf('data-task="w2"'), open.indexOf("Recently completed"));
  });

  it("an agent that works again is back among the tasks", () => {
    const busy = TEAM.map((t) => (t.id === "w1" ? { ...t, idle: false } : t));
    const html = drawn(busy, false);
    assertIn("Idle Agents (1)", html);
    assertLess(html.indexOf('data-task="w1"'), html.indexOf("Idle Agents"));
    assertIn("Tasks · 2 subagents", html);
  });

  it("MCP servers are not a task row, nor a line of the tile", () => {
    // 2026-11-16 (user request): they read as one of the tasks. 2026-12-07
    // (user request): the tile's MCP Line became the status bar's MCP Chip.
    const mcp = { id: "mcp", kind: "mcp", label: "chrome, docs", servers: ["chrome", "docs"] };
    const html = drawn([...TEAM, mcp], false);
    assertNotIn('data-task="mcp"', html);
    assertNotIn("mcpl", SCRIPT);
    assertNotIn(".mcpl", CSS);
  });

  it("no idle agents, no Idle Agents row", () => {
    assertNotIn("Idle Agents", drawn(TEAM.filter((t) => !t.idle), true));
  });

  it("a subagent's own call is not listed beneath it", () => {
    const html = drawn(TEAM, true);
    assertNotIn("cargo test", html);
    assertNotIn("↳", html);
  });

  it("an idle session has no tool call and times read right", () => {
    const got = runJs(cat(
      "const now = Date.now()/1000;",
      "const l = taskList({status: 'idle', doing: 'Bash ls'}, []);",
      "process.stdout.write(JSON.stringify([l.running.length,",
      " taskWhen({kind: 'wakeup', fires_at: now + 600}, now),",
      " taskWhen({kind: 'wakeup', fires_at: now - 5}, now),",
      " taskWhen({kind: 'shell', done: true, ended: now - 30}, now)]));"));
    assert.deepEqual(got, [0, "14:07 · in 600s", "due", "30s ago"]);
  });
});

describe("AwaitedPanel", () => {
  /** The strip of task output under the chat is gone (2026-11-15): the
   * tile's task list has it, and an item opens in place of the chat. */
  it("nothing sits between the chat and the prompt but the task view", () => {
    const page = renderShell();
    assertIn("<div id=log></div><div id=taskview hidden><div id=tvhead></div><pre id=tvtext></pre></div>" +
             "<div id=changes", page);
    for (const gone of ["id=procs", "id=proctabs", "id=proctext", "id=procgrip"]) assertNotIn(gone, page);
    for (const gone of ["#procs", "#proctabs", "procView", "procsHeight"]) assertNotIn(gone, SCRIPT + CSS);
  });
});

/** The window's reviewed logic, with the page around it stubbed: `steps` is
 * run against it, `wait(ms)` moves the clock and fires the timers due; the
 * session ids posted to /api/reviewed, and "-id" for /api/unreviewed. */
const reviewedRun = (steps) => {
  const sec = between(SCRIPT, "// -- reviewed --", "function showNewest");
  return evalJson(cat(`
let posted = [], now = 1e6, timers = [];
Date.now = () => now;
globalThis.setTimeout = (f, ms) => { timers.push({f, at: now + (ms || 0)}); return timers.length; };
globalThis.clearTimeout = () => {};
const wait = ms => {
  const end = now + ms;
  for (;;) {
    const due = timers.filter(t => t.at <= end).sort((a, b) => a.at - b.at)[0];
    if (!due) break;
    timers = timers.filter(t => t !== due);
    now = Math.max(now, due.at); due.f();
  }
  now = end;
};
let focused = true;
const document = {hidden: false, hasFocus: () => focused};
let view = "session", tab = "log", atEnd = true, pendingNow = [];
let row = {sessionId: "a", attention: true, attention_since: 1, status: "idle"};
const other = {sessionId: "b", attention: false, status: "idle"};
let sel = row;
const sessions = [row, other];
const current = () => sel, key = s => s.sessionId, $ = () => ({});
const logAtEnd = () => atEnd, drawSessions = () => {}, say = () => {}, titleFor = () => "", drawFavicon = () => {};
const post = (u, b) => { posted.push(u === "/api/unreviewed" ? "-" + b.session_id : b.session_id); return Promise.resolve({ok: false}); };
`, sec, "\nlogFresh = 'a';\n", steps, "\nprocess.stdout.write(JSON.stringify(posted));"));
};

describe("ReviewedTests", () => {
  /** Looking is enough (2026-11-30): a finished session's chat on screen,
   * read to the end, in the focused window, for REVIEW_MS. */
  it("shown to the end for a moment reviews, with no click or key", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1600);"), ["a"]);
    assertNotIn("touched", between(SCRIPT, "// -- reviewed --", "function showNewest"));
    assertNotIn("addEventListener(t, touched", SCRIPT);
  });

  it("not before the moment is up", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1000);"), []);
  });

  it("a quick pass over it does not review", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(500); sel = other; maybeReviewed(); wait(3000);"), []);
  });

  it("away from the end, a hidden window or one without the focus does not", () => {
    for (const c of ["atEnd = false", "document.hidden = true", "focused = false", "tab = 'changes'", "logFresh = null"]) {
      assert.deepEqual(reviewedRun(c + "; maybeReviewed(); wait(5000);"), [], c);
    }
  });

  it("leaving the end starts the moment again", () => {
    const steps = "maybeReviewed(); wait(1000); atEnd = false; maybeReviewed(); wait(1000); " +
                  "atEnd = true; maybeReviewed(); wait(1000);";
    assert.deepEqual(reviewedRun(steps), []);
    assert.deepEqual(reviewedRun(steps + " wait(600);"), ["a"]);
  });

  it("once per wait", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1600); maybeReviewed(); wait(1600);"), ["a"]);
  });

  it("work in progress is not reviewed", () => {
    // The dispatcher says (registry.in_progress, sent as `in_progress`);
    // the window adds only the permission card it is showing.
    for (const busy of ["row.in_progress = true", 'pendingNow = [{session_id: "a"}]']) {
      assert.deepEqual(reviewedRun(busy + "; maybeReviewed(); wait(5000);"), [], busy);
    }
    assertNotIn('["busy", "shell", "waiting"].includes', SCRIPT);
  });

  /** Not reviewed (2026-11-30): the session goes back, and stays back while
   * you are still on it; opening another lets it go. */
  it("marked not reviewed, it is held until another session is opened", () => {
    assert.deepEqual(reviewedRun("unreview('a'); maybeReviewed(); wait(5000);"), ["-a"]);
    assert.deepEqual(reviewedRun("unreview('a'); wait(5000); sel = other; maybeReviewed(); " +
                                 "sel = row; maybeReviewed(); wait(1600);"), ["-a", "a"]);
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

describe("WorkPulseTests", () => {
  /** The state dots and a task's fresh-output dot pulse, in both windows; a
   * running task's kind mark is plain text (2026-11-16). */
  const RULE = ".dot.d-busy,.dot.d-idle,.s .tki .live{animation:pulse";

  it("both pages pulse work in progress", () => {
    for (const page of [renderShell(), renderMatrix()]) {
      assertIn(RULE, page);
      assertIn("@keyframes pulse", page);
      assertIn("prefers-reduced-motion", page);
      assertNotIn(".tki.run .k{animation", page);
      assertNotIn(".s .tki.run .k,", page);
    }
  });

  it("running task rows are marked but not wakeups or finished ones", () => {
    const start = find(SCRIPT, "function taskRow(");
    const fn = SCRIPT.slice(start, find(SCRIPT, "function drawTileTasks", start));
    const got = evalJson(cat(ESC, `
let taskView = null;
const TASK_MARK = {}, STATUS_WORD = {}, taskWhen = () => "";
const SCHED_MARK = {}, schedWhen = () => "", schedLines = () => [];
`, fn, `
const row = (t, running) => /class="tki([^"]*)"/.exec(taskRow(t, 0, false, running))[1];
process.stdout.write(JSON.stringify([
  row({id: "a", kind: "shell"}, true), row({id: "b", kind: "wakeup"}, true),
  row({id: "c", kind: "shell", done: true}), row({id: "d", kind: "mcp"})]));`));
    // A scheduled job is drawn as one (2026-12-14), never as running.
    assert.deepEqual(got, [" run", " sched", " done", ""]);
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

describe("TeammateMessages", () => {
  /** A teammate's report, shown as the terminal shows it. */
  const WRAP = cat("Another Claude session sent a message:\n%s\n\nThis came from another Claude session ",
                   "— not typed by your user, but very likely working on their behalf.");
  const wrap = (inner) => WRAP.replace("%s", () => inner);

  it("an idle notification reads as finished", () => {
    const text = wrap(cat('<teammate-message teammate_id="waiter-1" color="blue">\n',
      '{"type":"idle_notification","from":"waiter-1","timestamp":"2026-11-15T02:03:00.024Z",',
      '"idleReason":"available","result":"The wait finished and I sent `OK`."}\n',
      "</teammate-message>"));
    const [parts, line, html] = run(
      `[teammateParts(${j(text)}), teammateLine(teammateParts(${j(text)})), teammateHtml(teammateParts(${j(text)}))]`);
    assert.deepEqual(parts.map((p) => [p.name, p.verb, p.text]),
                     [["waiter-1", "finished", "The wait finished and I sent `OK`."]]);
    assert.equal(line, "@waiter-1 finished: The wait finished and I sent `OK`.");
    assertIn("Teammate <span class=at>@waiter-1</span> finished", html);
    assertIn("<code>OK</code>", html);
    assertNotIn("idle_notification", html);
    assertNotIn("This came from", html);
  });

  it("plain messages and several in one turn", () => {
    const text = wrap(cat('<teammate-message teammate_id="a" color="green" summary="Status update">\n',
      "Two of three done.\n</teammate-message>\n\n",
      '<teammate-message teammate_id="b" color="yellow">\n',
      '{"type":"idle_notification","result":"OK"}\n</teammate-message>'));
    const parts = run(`teammateParts(${j(text)})`);
    assert.deepEqual(parts.map((p) => [p.name, p.summary, p.verb, p.text]),
                     [["a", "Status update", "", "Two of three done."], ["b", "", "finished", "OK"]]);
  });

  it("other text is left alone", () => {
    assert.equal(run(`teammateParts(${j("hello")})`), null);
    const mixed = 'Please look at this: <teammate-message teammate_id="x">hi</teammate-message>';
    assert.equal(run(`teammateParts(${j(mixed)})`), null);
  });
});
