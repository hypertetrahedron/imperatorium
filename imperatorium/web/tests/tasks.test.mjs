// What a session has going: the work at a glance, the tile's task list, the awaited panel and the hook-errors pop-up.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, FORMATTERS, CSS, ESC, between, evalJson, j, cat, assertIn, assertNotIn, NO_STORAGE, evalJs,
  renderShell, assertLess,
} from "./load.mjs";

describe("WorkAtAGlance", () => {
  /** The tile's cache countdown, its signals, and what the open tile adds. */
  const runTileJs = (call) => {
    return evalJson(cat(
      ESC, "\n", FORMATTERS,
      "const stateOf = s => [s.status === 'busy' ? 'd-busy' : 'd-idle', s.status];\n",
      "const isUnread = s => !!s.unread; const heavyWarnings = () => [];\n",
      "const prBadge = pr => '[PR]'; const age = t => 'AGE';\n",
      between(SCRIPT, "const CACHE_SOON", "function tile("),
      "\nprocess.stdout.write(JSON.stringify(", call, "));"));
  };
  const parts = (work, now = 1000, all = false) =>
    runTileJs(`workParts(${j(work)}, ${now}, ${j(all)}).map(p => p.text)`);
  const details = (row, now = 10000, spend = null) =>
    runTileJs(`tileDetails(${j(row)}, ${now}, ${j(spend)}).map(p => p.text)`);
  const signals = (row, now = 1000, open = false) =>
    runTileJs(`tileSignals(${j(row)}, ${now}, ${j(open)})`);

  it("a closed tile counts down only the last ten minutes", () => {
    const far = { cache_expires_at: 1000 + 58 * 60 - 10 };
    assert.deepEqual(parts(far), []);
    assert.deepEqual(parts(far, 1000, true), ["cache 58m"]);
    assert.deepEqual(parts({ cache_expires_at: 1000 + 4 * 60 - 10 }), ["cache 4m"]);
  });

  it("minutes round up and an expired cache shows nothing", () => {
    assert.deepEqual(parts({ cache_expires_at: 1030 }), ["cache 1m"]);
    assert.deepEqual(parts({ cache_expires_at: 900 }, 1000, true), []);
    assert.deepEqual(parts(null), []);
  });

  it("a scheduled turn says when on any tile", () => {
    const w = { alive: true, wakes_at: 1000 + 20 * 60, wakeups: 1 };
    assert.deepEqual(parts(w), ["wakes 20m"]);
    assert.deepEqual(parts({ ...w, wakes_at: 900 }), []);
    assert.deepEqual(parts({ ...w, alive: false }), []);
  });

  it("the cache countdown drains as a bar of its lifetime", () => {
    // An hour's cache with 15 min left: a quarter of the bar; none without a ttl.
    const got = runTileJs(
      `[workParts({cache_expires_at: 1900, cache_ttl: 3600}, 1000, true)[0].fill,` +
      ` workParts({cache_expires_at: 1900}, 1000, true)[0].fill,` +
      ` workHtml({cache_expires_at: 1900, cache_ttl: 3600}, 1000, "badge work", true)]`);
    assert.equal(got[0], 0.25);
    assert.equal(got[1], null);
    assertIn('class="badge work cache drain" style="--fill:25%"', got[2]);
  });

  it("the four counts are gone from the tile and status line", () => {
    assertIn('workHtml(s.work, now, "badge work", false, open ? "cache" : null)', SCRIPT);
    assertNotIn('n.join("/")', SCRIPT);
  });

  const idleOf = (row, now = 10000) => runTileJs(`(idleTime(${j(row)}, ${now}) || {}).text || null`);

  it("the open tile says only what is running (2026-12-07)", () => {
    // Its idle time, context and cost moved to the status bar (user request).
    const got = details({ status: "idle", status_changed_at: 10000 - 720,
                          usage: { context_pct: 45.2 },
                          work: { context_tokens: 230000, alive: true,
                                  agents: 1, shells: 2, monitors: 1, processes: 2 } },
                        10000);
    assert.deepEqual(got, ["3 running"]);
    assert.deepEqual(details({ status: "idle", attention: true, status_changed_at: 10000 - 720 }), []);
    assertNotIn("statusData.spend : null", SCRIPT);
  });

  it("idle time is whole minutes, under one is <1m", () => {
    const idle = (secs) => idleOf({ status: "idle", status_changed_at: 10000 - secs });
    assert.equal(idle(0), "idle <1m");
    assert.equal(idle(59), "idle <1m");
    assert.equal(idle(60), "idle 1m");
    assert.equal(idle(119), "idle 1m");
    assert.equal(idle(3 * 3600 + 5 * 60 + 40), "idle 3h 5m");
  });

  it("a working session says how long and nothing running is left out", () => {
    assert.equal(idleOf({ status: "busy", status_changed_at: 10000 - 180 }), "working 3m");
    assert.equal(idleOf({ status: "busy" }), null);
    assert.deepEqual(details({ status: "busy", status_changed_at: 10000 - 180,
                               work: { alive: true, agents: 0, processes: 0 } }), []);
  });

  it("closed signals appear only when out of the ordinary", () => {
    assert.equal(signals({ usage: { context_pct: 40 },
                           work: { cache_expires_at: 3000 },
                           pr: { state: "open", checks: "passing" } }), "");
    const got = signals({ unread: true, queued: 2, usage: { context_pct: 91 },
                          work: { cache_expires_at: 1200 },
                          attention: true, attention_since: 40,
                          pr: { state: "open", checks: "failing" } });
    const order = [">new<", ">cache 4m<", ">ctx 91%<", ">2 queued<", "[PR]"].map((x) => got.indexOf(x));
    assert.ok(order.every((i) => i >= 0), String(order));
    assert.deepEqual(order, [...order].sort((a, b) => a - b));
    assertNotIn('class="since"', got);   // the open tile's idle time says it
  });

  it("a cold cache is not said on the tile", () => {
    // 2026-11-15 (user request, first asked 2026-11-14): the chat's
    // cold-cache button says it, with the way out; the tile does not.
    assertNotIn('class="badge heavy"', SCRIPT);
    assertNotIn(".badge.heavy", CSS);
    assertNotIn("cold", signals({ work: { context_tokens: 230000, cache_expires_at: 900 } }));
  });

  it("nothing running is said once, in the Tasks header", () => {
    // 2026-11-15 (user request): no "nothing running" row under
    // "Tasks · none running"; with nothing else to list, nothing is under it.
    const items = (l) => evalJson(cat(
      "let idleOpen = false, doneOpen = false;\n",
      "const taskRow = t => '<row ' + t.id + '>';\n",
      between(SCRIPT, "// Pure: the rows under the tile's Tasks header", "function drawTileTasks"),
      "\nprocess.stdout.write(JSON.stringify(taskItems(", j(l), ", 1000)));"));
    const none = { running: [], idle: [], done: [], extra: [] };
    assert.equal(items(none), "");
    assertNotIn("nothing running", SCRIPT);
    assert.equal(items({ ...none, running: [{ id: "a" }] }), "<row a>");
    assertIn("Recently completed (1)", items({ ...none, done: [{ id: "b" }] }));
    assertIn(".s .tk.open .tkl:not(:empty){display:flex}", CSS);
  });

  it("the open tile keeps context and pr for its details line", () => {
    const got = signals({ usage: { context_pct: 91 }, work: { cache_expires_at: 3000 },
                          pr: { state: "open", checks: "failing" } }, 1000, true);
    assertNotIn("ctx", got);
    assertNotIn("[PR]", got);
  });

  it("the open tile's cache countdown is the status bar's (2026-12-07)", () => {
    // User request: moved to the status bar. A closed tile still warns in
    // its last ten minutes; a scheduled wakeup still shows on the open tile.
    const w = { cache_expires_at: 1000 + 4 * 60 - 10, alive: true, wakes_at: 1000 + 20 * 60 };
    const open = signals({ work: w }, 1000, true);
    assertNotIn("cache", open);
    assertIn(">wakes 20m<", open);
    assertIn(">cache 4m<", signals({ work: w }, 1000, false));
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
      ESC,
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
      NO_STORAGE,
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
      ESC,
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
      NO_STORAGE,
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

describe("HookErrorsPopup", () => {
  const body = () => between(SCRIPT, "// -- hook errors --", "function hooksRow(){");
  const run = (code) => evalJson(cat(
    ESC, "\n",
    "const clock = t => 't' + t;\n",
    body(), "\n", code));
  const row = (extra) => JSON.stringify(Object.assign({kind: "hooks", errors: [
    {at: 100, event: "Stop", error: "'lint-hook' is not recognized as an internal or external command", hooks: ["lint-hook"]},
    {at: 200, event: "Stop", error: "Failed with exit code 1: boom", hooks: ["lint-hook", "imperatorium"]},
  ]}, extra || {}));

  it("the errors since the hooks last ran cleanly are the current ones", () => {
    const got = run(cat(
      "const h = ", row(), ";\n",
      "process.stdout.write(JSON.stringify([",
      " hookErrorsNow(h).length,",
      " hookErrorsNow(Object.assign({}, h, {ok_at: 150})).map(e => e.at),",
      " hookErrorsNow(Object.assign({}, h, {ok_at: 250})).length,",
      " hookErrorsNow(null).length]));"));
    assert.deepEqual(got, [2, [200], 0, 0]);
  });

  it("says what kind of failure each is, and plain steps to fix it", () => {
    const got = run(cat(
      "const h = ", row(), ";\n",
      "process.stdout.write(JSON.stringify([",
      " hookKind('bash: foo: command not found').what,",
      " hookKind('Hook timed out after 60s').what,",
      " hookKind('connect ECONNREFUSED 127.0.0.1:8792').what,",
      " hookKind('Failed with exit code 2').what,",
      " hookKind('something odd').what,",
      " hookHelpHtml(h, {cwd: 'C:/w/proj'})]));"));
    assert.equal(got[0], "The hook's program could not be found");
    assert.equal(got[1], "The hook took too long");
    assert.equal(got[2], "The hook could not reach a service");
    assert.equal(got[3], "The hook ran and failed");
    assert.equal(got[4], "The hook reported an error");
    const html = got[5];
    assertIn("<b>The hook&#39;s program could not be found.</b>", html.replace(/'/g, "&#39;"));
    assertIn("<code>/hooks</code>", html);
    assertIn("<code>C:/w/proj</code>", html);
    assertIn("<code>~/.claude/settings.json</code>", html);
    assertIn("<li><code>lint-hook</code></li><li><code>imperatorium</code></li>", html);
    // one of them is its own hook
    assertIn("<code>imperatorium status</code>", html);
    assertNotIn('class="old"', html);
  });

  // 2026-11-21 (reports: "python3 command was not found"): a plugin's hook
  // that runs python3 on a machine without it was read as Imperatorium's.
  it("names the hook a missing program came from, and says it is not ours", () => {
    const got = run(cat(
      "process.stdout.write(JSON.stringify([",
      " missingProgram('/usr/bin/bash: line 1: python3: command not found'),",
      " missingProgram('/bin/sh: 1: python3: not found'),",
      " missingProgram(\"'python3' is not recognized as an internal or external command\"),",
      " missingProgram(\"The term 'C:\\\\x\\\\node.exe' is not recognized\"),",
      " missingProgram('Python was not found; run without arguments to install from the Microsoft Store'),",
      " missingProgram('Failed with exit code 1'),",
      " failingHook('python3: command not found', ['\"C:/p/imperatorium.exe\" hook', 'python3 \"${CLAUDE_PLUGIN_ROOT}/hooks/stop.py\"']),",
      " failingHook('Python was not found', ['python \"x.py\"']),",
      " failingHook('boom', ['python3 x.py']),",
      " hookHelpHtml({kind: 'hooks', errors: [{at: 5, event: 'Stop', error: 'line 1: python3: command not found',",
      "   hooks: ['\"C:/p/imperatorium.exe\" hook', 'python3 \"${CLAUDE_PLUGIN_ROOT}/hooks/stop.py\"']}]}, {})]));"));
    assert.deepEqual(got.slice(0, 6), ["python3", "python3", "python3", "node.exe", "python", null]);
    assert.equal(got[6], 'python3 "${CLAUDE_PLUGIN_ROOT}/hooks/stop.py"');
    assert.equal(got[7], 'python "x.py"');
    assert.equal(got[8], null);
    assertIn("not one of Imperatorium's", got[9]);
    assertIn("(not an Imperatorium hook)", got[9]);
    assertNotIn("Imperatorium's own hook", got[9]);
  });
  it("errors from before a clean run are shown as earlier ones; none at all says so", () => {
    const got = run(cat(
      "process.stdout.write(JSON.stringify([",
      " hookHelpHtml(", row({ok_at: 300}), ", {}),",
      " hookHelpHtml({kind: 'hooks', errors: []}, {}),",
      " hookHelpHtml(", JSON.stringify({kind: "hooks", errors: [{at: 1, event: "Stop", error: "x", hooks: ["npx lint"]}]}), ", {})]));"));
    assertIn("ran without an error at t300", got[0]);
    assertIn('<li class="old">', got[0]);
    assertNotIn("class=hkkind", got[0]);
    assertIn("No hook errors recorded", got[1]);
    assertNotIn("imperatorium status", got[2]);
  });

  it("the chip is a button of its own beside the Tasks header, and it and the row open the pop-up", () => {
    assertIn('<button type=button class="st bad hkchip" data-hookerr', SCRIPT);
    assertIn("hookErrorsNow(hooks).length ?", SCRIPT);
    assertIn('if (t.closest("[data-hookerr]")) return openHookHelp();', SCRIPT);
    assertIn('item.dataset.task === "hooks" ? openHookHelp() : openTask(item.dataset.task)', SCRIPT);
    assertIn('hooks: "#hookbox"', SCRIPT);
    assertIn('!$("#projbox").hidden || !$("#hookbox").hidden || !$("#slashbox").hidden) return;', SCRIPT);
    const html = renderShell();
    assertIn("<div id=hookbox class=popup hidden>", html);
    assertIn("<div id=hookpane class=panel></div>", html);
    assertIn(".s .tkhr .tkh{flex:1;min-width:0}", CSS);
  });
});
