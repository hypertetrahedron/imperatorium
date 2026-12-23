// The session list: the project tree, display shapes, provisional and closing sessions, and the close-failed tile.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SHARED, SCRIPT, CSS, MATRIX_SCRIPT, SETTINGS_SCRIPT, ESC, between, find, evalJs, evalJson, j, cat,
  count, renderShell, assertIn, assertNotIn, runFns as run,
} from "./load.mjs";

describe("SessionTree", () => {
  /** A project with several sessions gathers them under one node. */
  const SESSIONS = [
    { name: "hai-proof-5b", short_name: "5b", cwd: "C:/src/hai-proof", project: "hai-proof" },
    { name: "strata-0b", short_name: "0b", cwd: "C:/src/strata", project: "strata" },
    { name: "fizzy-wondering-lark-c9", display_name: "hai-proof-fizzy-wondering-lark",
      short_name: "fizzy-wondering-lark",
      cwd: "C:/src/hai-proof/.claude/worktrees/fizzy-wondering-lark",
      project: "hai-proof", worktree: "fizzy-wondering-lark", attention: true },
  ];

  const build = (group, sessions, { folded = [], waiting = [], then = null } = {}) => {
    const s = SCRIPT;
    return cat(
      "const store = {'imperatorium.folded': ", j(j(folded)), ", 'imperatorium.waithidden': ", j(j(waiting)), "};\n",
      "const localStorage = {getItem: k => store[k] || null, setItem: (k, v) => { store[k] = v; }};\n",
      "const drawSessions = () => {};\n",
      // Timers wait for tick(), so the double-click window needs no real time.
      "let pending = []; const setTimeout = f => { pending.push(f); return f; };",
      " const clearTimeout = f => { pending = pending.filter(g => g !== f); };",
      " const tick = () => { const fs = pending; pending = []; fs.forEach(f => f()); };\n",
      between(s, "const esc =", "\n\n"), "\n", between(s, "const folder =", "\n"), "\n",
      between(s, "const nameOf =", "\n"), "\n", between(s, "// The project a session belongs to", "\nfunction groupOf"), "\n",
      between(s, "function key(", "\n"), "\n",
      between(s, "// -- a Helper's answer in the chat", "\nfunction drawSessions"), "\n",
      "const stateOf = s => [s.attention ? 'd-attn' : 'd-idle', 'x'];\n",
      "const isUnread = s => !!s.unread;\n",
      "const asking = () => false;\n",
      "const tile = (s, short) => '[' + (short && s.short_name || nameOf(s)) + ']';\n",
      "const prefs = {group: ", j(group), "};\n",
      then || "process.stdout.write(tree(" + j(sessions) + "));");
  };
  const runJs = (group, sessions, opts) => evalJs(build(group, sessions, opts));
  const clicks = async (script) => JSON.parse(evalJs(build("state", [], { then: cat(
    script, "; tick(); process.stdout.write(JSON.stringify([[...folded], [...waitHidden]]));") })));

  it("siblings nest under their project by short name", () => {
    const html = runJs("state", SESSIONS);
    assertIn('data-fam="hai-proof"', html);
    assertIn('<span class="car">▾</span><span>hai-proof</span>', html);
    assertIn('<div class="kids">[5b][fizzy-wondering-lark]</div>', html);
    assert.ok(html.endsWith("[strata-0b]"));
  });

  // Since 2026-12-18 a fork keeps its place: the Map draws who started whom.
  it("a fork is not nested under the session it was forked from", () => {
    const row = (id, name, extra) => ({ sessionId: id, name, cwd: "C:/src/strata", project: "strata", ...extra });
    const html = runJs("state", [
      row("c", "child", { work: { forked_from: "p" } }),
      row("o", "other"),
      row("g", "grandchild", { work: { forked_from: "c" } }),
      row("p", "parent"),
      row("x", "orphan", { work: { forked_from: "gone" } }),
      row("l1", "loop-a", { work: { forked_from: "l2" } }),
      row("l2", "loop-b", { work: { forked_from: "l1" } }),
    ]);
    const kids = html.slice(html.indexOf('<div class="kids">') + 18, html.lastIndexOf("</div>"));
    assert.equal(kids, "[child][other][grandchild][parent][orphan][loop-a][loop-b]");
  });

  it("the fork marker names the parent", () => {
    const got = evalJs(cat(
      between(SCRIPT, "const esc =", "\n\n"), "\n",
      between(SCRIPT, "function key(", "\n"), "\n",
      between(SCRIPT, "function pkey(", "\n"), "\n",
      between(SCRIPT, "const nameOf =", "\n"), "\n",
      between(SCRIPT, "function forkMark(", "\nfunction tree("), "\n",
      "const all = [{sessionId: 'p', name: 'the <parent>'}];\n",
      "process.stdout.write(JSON.stringify([forkMark({work: {forked_from: 'p'}}, all),",
      " forkMark({work: {forked_from: 'abcdef1234'}}, all), forkMark({}, all)]));"));
    const [named, bare, none] = JSON.parse(got);
    assertIn('title="forked from the &lt;parent&gt; - click to see it on the Map"', named);
    assertIn('title="forked from abcdef12 - click to see it on the Map"', bare);
    assertIn("role=button", named);
    assert.equal(none, "");
  });

  it("one dot per session on the node", () => {
    const html = runJs("state", SESSIONS);
    const dots = html.slice(html.indexOf('class="dots"'), html.indexOf('<div class="kids">'));
    assert.equal(count(dots, 'class="dot '), 2);
    assertIn("d-attn", dots);
  });

  it("folded node hides everything but its dots", () => {
    const html = runJs("state", SESSIONS, { folded: ["hai-proof"] });
    assertIn('class="fam shut"', html);
    assertNotIn("kids", html);
    assertNotIn("[fizzy-wondering-lark]", html);
    assert.equal(count(html, 'class="dot '), 2);
  });

  it("hiding waiting keeps the others", () => {
    const html = runJs("state", SESSIONS, { waiting: ["hai-proof"] });
    assertIn('<div class="kids">[5b]</div>', html);
    assertIn("waiting hidden", html);
    assert.equal(count(html, 'class="dot '), 2);
  });

  it("folded wins over waiting hidden", () => {
    const html = runJs("state", SESSIONS, { folded: ["hai-proof"], waiting: ["hai-proof"] });
    assertNotIn("kids", html);
    assertNotIn("waiting hidden", html);
  });

  it("a single click folds once the double click window passes", async () => {
    assert.deepEqual(await clicks("famClicked('a')"), [["a"], []]);
  });

  it("a double click hides waiting and does not fold", async () => {
    assert.deepEqual(await clicks("famClicked('a'); famClicked('a')"), [[], ["a"]]);
  });

  it("unfolding shows the waiting ones too", async () => {
    const got = JSON.parse(evalJs(build("state", [], { folded: ["a"], waiting: ["a", "b"], then: cat(
      "famClicked('a'); tick(); process.stdout.write(JSON.stringify(",
      "[[...folded], [...waitHidden], JSON.parse(store['imperatorium.waithidden'])]));") })));
    assert.deepEqual(got, [[], ["b"], ["b"]]);
  });

  it("folding leaves the waiting flag for the unfold to clear", async () => {
    const got = await clicks("waitHidden.add('a'); famClicked('a')");
    assert.deepEqual(got, [["a"], ["a"]]);
  });

  it("clicks on two nodes fold both", async () => {
    assert.deepEqual([...(await clicks("famClicked('a'); famClicked('b')"))[0]].sort(), ["a", "b"]);
  });

  it("a lone session is a plain tile", () => {
    assert.equal(runJs("state", SESSIONS.slice(1, 2)), "[strata-0b]");
  });

  it("grouped by folder a lone session still has no node", () => {
    const html = runJs("folder", SESSIONS);
    assertIn('<div class="kids">[5b][fizzy-wondering-lark]</div>', html);
    assertNotIn('data-fam="strata"', html);
    assert.ok(html.endsWith("[strata-0b]"));
  });

  it("a click opens a tile and it carries its pin close and tasks", () => {
    // Opened by a click only (2026-11-14: no longer by the pointer passing).
    assertIn(".s:not(.on) :is(.m,.stl,.x,.tk){display:none}", CSS);
    assertIn(".s.on .why{display:none}", CSS);
    // 2026-12-13: a closed tile's reason takes only the room left over and
    // shows whole or not at all, never "f…".
    assertIn('`<span class="why" title="${esc(label)}"><span>${esc(label)}</span></span>`', SCRIPT);
    assertIn(".s .why{flex:1 1 0;min-width:0;display:flex;flex-wrap:wrap;", CSS);
    assertIn('.s .why::before{content:"";height:100%}', CSS);
    assertNotIn(":not(:hover) :is(.m", CSS);
    assertNotIn(".s:hover .acts", CSS);
    // 2026-11-16: pin and close in the open tile's first line (its top right
    // corner), and on no closed tile.
    assertIn('open && !s.provisional ? `<span class="acts">${acts}</span>` : ""}</div><div class="stl', SCRIPT);
    assertNotIn('prBadge(s.pr)}</span><span class="acts">', SCRIPT);
  });

  it("tile x closes a running local session rather than archiving", () => {
    for (const needle of ['data-close="${esc(key(s))}"', '(s.remote && !remoteOff) || s.provisional || closing.has(key(s)) ? ""',
                          ': s.pid ? `<span data-close=',
                          'post("/api/close"', "closeSession(el.dataset.close)",
                          "famClicked(el.dataset.fam)"]) {
      assertIn(needle, SCRIPT);
    }
    assertNotIn('archived ? "↩" : "✕"', SCRIPT);
  });

  it("a tile with nothing running can be dismissed", () => {
    // Any tile, archived or not (2026-11-12: a finished background job
    // that was not archived had no way off the list). Not one still
    // working before its process is matched (test_finished.Window).
    for (const needle of ['data-dismiss="${esc(key(s))}"', ': s.state === "working" || RUNNING[s.status] ? ""',
                          'post("/api/dismiss"', "dismissSession(el.dataset.dismiss)"]) {
      assertIn(needle, SCRIPT);
    }
  });

  it("notification switches are in settings not insights", () => {
    assertNotIn("id=notif", renderShell());
    assertNotIn('post("/api/notify"', SCRIPT);
    for (const needle of ['sec.id === "notify" ? notifyExtrasHtml(d)', 'id="desk"',
                          "Notification.requestPermission()", '"imperatorium.desknotify"']) {
      assertIn(needle, SETTINGS_SCRIPT);
    }
    // the main window picks up the switch flipped in the Settings window
    assertIn('e.key === "imperatorium.desknotify"', SCRIPT);
  });

  it("vs code tiles carry their own icon", () => {
    assertIn('s.desktop_app ? APP_ICON : s.ide === "vscode" ? IDE_ICON : ""', SCRIPT);
  });

  it("every page reloads for a new dispatcher", () => {
    assertIn("async function checkBoot(onNew)", SHARED);
    for (const script of [SCRIPT, MATRIX_SCRIPT, SETTINGS_SCRIPT]) {
      assertIn("checkBoot(", script.replace(SHARED, ""));
    }
    // the window keeps its session; Settings never drops unsaved edits
    assertIn('"?session=" + encodeURIComponent(selected)', SCRIPT);
    assertIn("Object.keys(changes()).length) say(", SETTINGS_SCRIPT);
  });

  it("worktree tiles carry the icon", () => {
    assertIn("s.worktree ? WT_ICON", SCRIPT);
  });
});

describe("Shape", () => {
  /** Each kind of text shows in full, folded to one line, or not at all. */
  const TURNS = [
    { speaker: "you", blocks: [{ kind: "text", text: "do the thing" }] },
    { speaker: "claude", blocks: [
      { kind: "thinking", text: "\n  first thought\nsecond" },
      { kind: "text", text: "on it" },
      { kind: "tool", name: "Bash", summary: "ls -la", id: "t1" },
      { kind: "result", text: "boom\nmore", is_error: true, id: "t1" }] },
    { speaker: "system", note: "task finished", blocks: [{ kind: "text", text: "build passed" }] },
  ];

  const runJs = (shape, opened = []) => {
    const a = find(SCRIPT, "function renderBlock(b)");
    const body = between(SCRIPT, "const link =", "// -- end highlighting --") + "\n" +
      SCRIPT.slice(a, find(SCRIPT, "function drawShape"));
    return evalJson(cat(
      "const renderText = t => '[' + t + ']';\n",
      "const teammateParts = () => null;\n",
      "const localStorage = {getItem: () => ", j(j(shape)), "};\n",
      ESC, "\n", body, "\nblockWrap = (it, b, k, html) => html;",
      "\nconst opened = new Set(", j(opened), ");",
      "\nprocess.stdout.write(JSON.stringify(", j(TURNS), ".map((it, i) => shapeBlocks(it, i, opened))));"));
  };

  it("full by default is the old rendering", () => {
    const [you, claude, note] = runJs({});
    assert.equal(you, "[do the thing]");
    assertIn('<div class="think">', claude);
    assertIn("[on it]", claude);
    assertIn('<b>Bash</b> <span class="tc">ls</span> <span class="tf">-la</span>', claude);
    assertIn('class="res err"', claude);
    assertNotIn("<details", claude);
    assert.equal(note, "[build passed]");
  });

  it("hidden drops only its kind", () => {
    const [you, claude, note] = runJs({ thinking: "hidden", result: "hidden", system: "hidden" });
    assert.equal(you, "[do the thing]");
    assertNotIn("think", claude);
    assertNotIn("res", claude);
    assertIn("[on it]", claude);
    assert.equal(note, "");
  });

  it("compact is one line that opens", () => {
    const [you, claude] = runJs({ thinking: "compact", tool: "compact", result: "compact", prompt: "compact" },
                                ["1.2"]);
    assertIn('<details class="cmp" data-k="0.0"><summary><span class="ln">do the thing', you);
    assertIn('<span class="k">thinking</span><span class="ln">first thought</span>', claude);
    assertIn('data-k="1.2" open><summary><span class="k">Bash</span><span class="ln">ls -la', claude);
    assertIn('<span class="k err">error</span><span class="ln">boom</span>', claude);
    // Replies were left at Full.
    assertIn("</details>[on it]<details", claude);
  });

  it("unknown mode falls back to full", () => {
    const [you] = runJs({ prompt: "sideways" });
    assert.equal(you, "[do the thing]");
  });
});

describe("ProvisionalSessions", () => {
  const body = () => cat(
    "function key(s){ return s.sessionId || s.id; }\n",
    between(SCRIPT, "// Pure: whether row `s` is the session provisional `p` became", "function provGone("));
  const run = (code) => evalJson(cat(body(), "\n", code));

  it("a provisional becomes the session with its id, or a background one by its short id", () => {
    const got = run(cat(
      "const p = {match: {id: 'abc-1', bg: null}}, q = {match: {id: null, bg: '1f2e3d4c'}}, n = {match: null};\n",
      "process.stdout.write(JSON.stringify([",
      " provMatches(p, {sessionId: 'abc-1'}), provMatches(p, {sessionId: 'abc-2'}),",
      " provMatches(q, {id: '1f2e3d4c', sessionId: 'zzz'}), provMatches(q, {sessionId: '1f2e3d4c-aaaa'}),",
      " provMatches(q, {sessionId: 'ffff'}), provMatches(n, {sessionId: 'abc-1'}),",
      " provMatches(p, {sessionId: 'abc-1', provisional: true})]));"));
    assert.deepEqual(got, [true, false, true, true, false, false, false]);
  });

  it("each waits, gives way to its session, or is given up on once late", () => {
    const got = run(cat(
      "const a = {sessionId: 'starting-1', match: {id: 's1'}, until: 1000},",
      "      b = {sessionId: 'starting-2', match: {id: 's2'}, until: 1000},",
      "      c = {sessionId: 'starting-3', match: null, until: 0};\n",
      "const r = provSort([a, b, c], [{sessionId: 's1'}], 2000), w = provSort([b], [], 500);\n",
      "process.stdout.write(JSON.stringify([r.keep.map(key), r.found.map(([p, s]) => [key(p), key(s)]),",
      " r.late.map(key), w.keep.map(key)]));"));
    // c is still being started (no answer yet), so it never times out.
    assert.deepEqual(got, [["starting-3"], [["starting-1", "s1"]], ["starting-2"], ["starting-2"]]);
  });

  it("starting a session shows a tile and a loading note, and a failure a dialog", () => {
    const spawn = between(SCRIPT, "async function spawnFrom(", "// A session launched from here is selected");
    for (const needle of ["provAdd({name:", "it is loading.", "provFailed(p, r.error", 'notice("Could not start it"',
                          "p.match = {id: r.session_id || null, bg: r.bg_id || null};", "addNote(sid, loading)"])
      assertIn(needle, spawn);
    // A background session no longer needs a task first.
    assertNotIn("type what the background session should do first", SCRIPT);
    // Only a remote host's start (through /api/dispatch) still has a greeting.
    assertNotIn("Ready when you are.", between(SCRIPT, "const model = $(\"#nmodel\").value", "async function openNew("));
    assertNotIn("Ready when you are.", spawn);
    // The board's list keeps the ones still starting, and drops late ones.
    assertIn("sessions = list.concat(provSweep(list));", SCRIPT);
    assertIn("else if (provisional.some(p => p.until && Date.now() > p.until))", SCRIPT);
    // Nothing is asked of the dispatcher about a session that is not there yet.
    assertIn("if ((current() || {}).provisional){ lastSig = \"\"; logItems = []; drawLog(force); return; }", SCRIPT);
    assertIn("if (!selected || (current() || {}).provisional){ $(\"#status\").hidden = true; return; }", SCRIPT);
  });
});

describe("ClosingSessions", () => {
  it("a closed tile stays off a list fetched before the close, for a while", () => {
    const got = evalJson(cat(
      "function key(s){ return s.sessionId || s.id; }\n",
      between(SCRIPT, "function withoutClosed(", "\n}\n"), "\n}\n",
      "const closed = new Map([['a', 1000]]), list = [{sessionId: 'a'}, {sessionId: 'b'}];\n",
      "process.stdout.write(JSON.stringify([withoutClosed(list, closed, 5000, 15000).map(key),",
      " withoutClosed(list, closed, 20000, 15000).map(key)]));"));
    assert.deepEqual(got, [["b"], ["a", "b"]]);
  });

  it("the ✕ says what it is doing in the chat and removes the tile when done", () => {
    const close = between(SCRIPT, "async function closeSession(", "// A tile's ✕ when nothing is running");
    for (const needle of ['addNote(k, bg ? "Stopping this background session…"', "closing.add(k)",
                          'setNote(n, "Could not close it: "', "removeTile(k,", 'r.how === "stopped" ? "stopped "'])
      assertIn(needle, close);
    assertIn("removeTile(k, \"removed \"", between(SCRIPT, "async function dismissSession(", "const CLOSED_HOLD"));
    // While it closes the tile says so and offers no second ✕.
    assertIn(': closing.has(key(s)) ? ["d-busy", "closing…"] : stateOf(s);', SCRIPT);
    assertIn(": (s.remote && !remoteOff) || s.provisional || closing.has(key(s)) ? \"\"", SCRIPT);
    // A host's session gets a dismiss only once nothing of it runs there (2026-11-24).
    assertIn('const remoteOff = s.remote && !s.pid && ["stopped", "done", "failed"].includes(s.state);', SCRIPT);
  });

  it("a note is drawn at the end of the chat, escaped", () => {
    const got = evalJson(cat(ESC, "\nconst renderText = t => '<div class=\"txt\">' + esc(t) + '</div>';\n",
      between(SCRIPT, "function noteHtml(", "\n}\n"), "\n}\n",
      "process.stdout.write(JSON.stringify([noteHtml({id: 3, text: 'a <b>', state: 'working'}),",
      " noteHtml({id: 4, text: 'no', state: 'failed'})]));"));
    assertIn('class="turn sys wnote working" data-note="3"', got[0]);
    assertIn("working…", got[0]);
    assertIn("a &lt;b&gt;", got[0]);
    assertNotIn("working…", got[1]);
    assertIn("(chatNotes[selected] || []).forEach((n, j) => {", SCRIPT);
  });
});

describe("Closing", () => {
  it("asks only when it would interrupt a turn", () => {
    const [idle, busy] = run(["closeAsk"], cat(
      "[closeAsk({id: 'a', status: 'idle'}), closeAsk({id: 'b', name: 'api', status: 'busy'})]"));
    assert.equal(idle, null);
    assertIn("Close api? It is working right now", busy);
  });
});

describe("CloseFailedTile", () => {
  const KEY = between(SCRIPT, "function key(", "\n") + "\n";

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
