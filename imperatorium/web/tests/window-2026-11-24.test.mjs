// The window changes of 2026-11-24, from the persona runs'
// recommendations (personas/findings/2026-11-24-all.md): the queue, Send on
// remote sessions, n, the Decision Bar's keys, New session's task box and
// empty state, host badges and the Host Line, worktree questions, History's
// preview, closing, and the cache countdown.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, SHARED, CSS, find, evalJson, cat, j, assertIn, assertNotIn, renderShell } from "./load.mjs";

/** A top-level `function name(...) {...}` of the window's script. */
const fn = (name) => {
  const i = find(SCRIPT, "function " + name + "(");
  return SCRIPT.slice(i, find(SCRIPT, "\n}\n", i)) + "\n}\n";
};
const STUBS = cat(
  "const plural = (n, word) => n + ' ' + word + (n === 1 ? '' : 's');\n");
/** Runs `expr` with SHARED, the stubs and the named functions defined. */
const run = (names, expr) => evalJson(cat(SHARED, STUBS, ...names.map(fn),
  "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

describe("PromptBox", () => {
  it("is cleared after a send only while it still holds what was sent", () => {
    assert.deepEqual(run(["promptStill"], cat(
      "[promptStill('hello ', 'hello'), promptStill('hello and more', 'hello'),",
      " promptStill('', 'hello'), promptStill('  ', 'x')]")), [true, false, null, null]);
    for (const site of ["clearPrompt(key(s), text); say(r.waiting", "if (fromBox && text) clearPrompt(k, text);"])
      assertIn(site, SCRIPT);
  });
});

describe("QueueList", () => {
  const items = [{id: "a", prompt: "first"}, {id: "b", prompt: "<second>"}, {id: "c", prompt: "third", error: "busy"}];

  it("numbers the prompts in sending order, each with earlier, later and cancel", () => {
    const html = run(["queuedHtml"], `queuedHtml(${j(items)})`);
    assertIn("1. first", html);
    assertIn("2. &lt;second&gt;", html);
    assertIn("3. third - last try: busy", html);
    assertIn('data-qmv="a" data-by="-1" title="send it earlier" disabled', html);
    assertIn('data-qmv="c" data-by="1" title="send it later" disabled', html);
    assertNotIn('data-qmv="b" data-by="-1" title="send it earlier" disabled', html);
    assertIn('data-uq="b"', html);
  });

  it("a lone prompt has only cancel", () => {
    const html = run(["queuedHtml"], `queuedHtml(${j(items.slice(0, 1))})`);
    assertNotIn("data-qmv", html);
    assertIn('data-uq="a"', html);
  });

  it("each change redraws at once and a refusal is said", () => {
    assertIn('"/api/queue/move"', SCRIPT);
    assertIn("that prompt is no longer queued", SCRIPT);
    assertIn("await drawQueued(current());", SCRIPT);
  });
});

describe("SendButton", () => {
  const st = (s) => run(["sendState"], `sendState(${j(s)})`);

  it("sends to a remote session it can reach", () => {
    assert.deepEqual(st({id: "r", remote: true, host: "gpu1", dispatchable: true}), {off: false, why: ""});
  });

  it("says why it cannot", () => {
    assert.equal(st(null).off, true);
    assertIn("still starting", st({id: "p", provisional: true}).why);
    assertIn("not reachable yet on gpu1", st({id: "r", remote: true, host: "gpu1"}).why);
    assertIn("gpu1 is not answering", st({id: "r", remote: true, host: "gpu1", unreachable: true, dispatchable: true}).why);
  });

  it("a local session is never held back for want of a socket", () => {
    assert.equal(st({id: "l", dispatchable: false}).off, false);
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

describe("NewSession", () => {
  it("asks for a task when it starts in the background or on a host", () => {
    assert.deepEqual(run(["taskBoxShown", "newTask"], cat(
      "[taskBoxShown(true, false), taskBoxShown(false, true), taskBoxShown(false, false),",
      " newTask('  fix it '), newTask(null)]")), [true, true, false, "fix it", ""]);
    const page = renderShell();
    assertIn("id=ntask", page);
    assertIn('$("#ntask").value = $("#prompt").value.trim();', SCRIPT);
  });

  it("with no project folders it says where to add one", () => {
    const [empty, typed, some] = run(["noProjectsHtml"], cat(
      "[noProjectsHtml('', []), noProjectsHtml('zz', []), noProjectsHtml('', ['C:/code'])]"));
    assertIn("No project folders yet", empty);
    assertIn("data-setroots", empty);
    assertIn("no match", typed);
    assertIn("no match", some);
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

describe("RemoteMachines", () => {
  it("a session whose machine stops answering says so, with Retry now", () => {
    const [state, html] = run(["unreachableHtml"], cat(
      "[stateOf({unreachable: true, status: 'idle'}),",
      " unreachableHtml({host: 'gpu1', unreachable_error: 'ssh: connect refused', next_try: 1090}, 1000)]"));
    assert.deepEqual(state, ["d-done", "not answering"]);
    assertIn("gpu1 is not answering", html);
    assertIn("next try in", html);
    assertIn("data-retry", html);
    assertIn('title="ssh: connect refused"', html);
  });

  it("the Host Line names each machine that is not answering", () => {
    const status = {gpu1: {fails: 2, error: "refused", polled_at: 900, next_attempt: 1020}, pi: {fails: 0}};
    const html = run(["age", "hostLineHtml"], `hostLineHtml({status: ${j(status)}}, 1000)`);
    assertIn("<b>gpu1</b> is not answering", html);
    assertNotIn("<b>pi</b>", html);
    assertIn("data-retry", html);
    assert.equal(run(["age", "hostLineHtml"], `hostLineHtml({status: {pi: {fails: 0}}}, 1000)`), "");
    assertIn("id=hostline", renderShell());
  });

  it("the Host Line names a host whose tunnel does not reach here (2026-12-09)", () => {
    const d = {status: {pi: {fails: 0}}, hosts: [
      {name: "pi", label: "raspberrypi", tunnel_status: {up: false, error: "127.0.0.1:8792 on pi takes connections but never answers"}},
      {name: "gpu1", tunnel_status: {up: true, error: null}}]};
    const html = run(["age", "hostLineHtml"], `hostLineHtml(${j(d)}, 1000)`);
    assertIn("<b>raspberrypi</b>: its sessions cannot reach this machine", html);
    assertIn("never answers", html);
    assertNotIn("gpu1", html);
    // Still checking (no error yet): nothing said.
    d.hosts[0].tunnel_status = {up: false, error: null, checking: true};
    assert.equal(run(["age", "hostLineHtml"], `hostLineHtml(${j(d)}, 1000)`), "");
  });

  it("every remote tile names its machine, and the list groups by machine", () => {
    assertIn('s.host && prefs.group !== "host" ? hb("", "on " + s.host, s.host) : ""', SCRIPT);
    // 2026-12-13: beside the name, not inside its ellipsis; only a long
    // badge may shorten.
    assertIn('const hb = (cls, tip, text) => `<span class="hb${cls}${text.length > 5 ? " cut" : ""}" title="${esc(tip)}">${esc(text)}</span>`;', SCRIPT);
    assertIn(".s .hb.cut{flex:0 4 auto;min-width:4em}", CSS);
    assertNotIn(".s .n .hb", CSS);
    assertIn('if (prefs.group === "host") return s.host || HERE_GROUP;', SCRIPT);
    assertIn("<option value=host>by machine</option>", renderShell());
  });
});

describe("Worktrees", () => {
  const ask = (action, info) => run(["worktreeAsk"], `worktreeAsk(${j(action)}, ${j(info)})`);

  it("a discard says what it loses, once", () => {
    const lose = ask("discard", {ahead: 2, dirty: true, base: "main"});
    assertIn("Its 2 commits not in main and uncommitted changes will be lost.", lose.text);
    assert.equal(lose.force, true);
    const clean = ask("discard", {ahead: 0, dirty: false, base: "main"});
    assert.equal(clean.text, "Remove this worktree and delete its branch?");
    assert.equal(clean.force, false);
  });

  it("merge and remove is one question", () => {
    assertIn("then remove the worktree", ask("mergeremove", {base: "main"}).text);
    assertIn('data-wa="mergeremove"', SCRIPT);
    assertIn('data-pja="mergeremove"', SCRIPT);
  });
});

describe("HistoryPreview", () => {
  it("shows what was said, tool calls counted, without resuming", () => {
    const items = [
      {speaker: "you", blocks: [{kind: "text", text: "fix the <login> test"}]},
      {speaker: "tools", blocks: [{kind: "tool", name: "Bash"}, {kind: "tool", name: "Edit"}]},
      {speaker: "claude", blocks: [{kind: "text", text: "done"}]}];
    const html = run(["previewHtml"], `previewHtml(${j(items)})`);
    assertIn("<b>you</b> fix the &lt;login&gt; test", html);
    assertIn("2 tool calls", html);
    assertIn("<b>Claude</b> done", html);
    assert.ok(html.indexOf("2 tool calls") < html.indexOf("<b>Claude</b>"));
    assertIn("nothing said in it", run(["previewHtml"], "previewHtml([])"));
  });

  it("History closes once a resume starts", () => {
    assertIn('if (r && r.ok){ openPopup("history", false); say(spawnOutcome(r)); }', SCRIPT);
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

describe("PopupsAndPanels", () => {
  it("Esc closes the open pop-up wherever focus is", () => {
    assertIn("function openPopupName()", SCRIPT);
    assertIn("e.preventDefault(); e.stopImmediatePropagation();", SCRIPT);
  });

  it("the Changes tab drops another session's diff on a switch", () => {
    assertIn("if (changesFor !== key(s)){", SCRIPT);
  });

  it("Insights has one range for both cards", () => {
    const page = renderShell();
    for (const id of ["cdays", "days"])
      assertIn(`<option value=90>last 90 days</option>`, page.slice(page.indexOf(`<select id=${id}`)).slice(0, 400));
    assertIn('$("#cdays").value = $("#days").value; loadInsights();', SCRIPT);
  });
});

describe("Polling", () => {
  it("the task list is asked for every tick only while something runs", () => {
    const due = (s, same, shown, tick) => run(["procsDue"], `procsDue(${j(s)}, ${j(same)}, ${j(shown)}, ${j(tick)})`);
    assert.equal(due({tasks: {}}, false, 0, 1), true);          // a session just opened
    assert.equal(due({tasks: {}}, true, 0, 1), false);          // nothing running: skipped
    assert.equal(due({tasks: {}}, true, 0, 4), true);           // but every 4th tick
    assert.equal(due({tasks: {shells: 1}}, true, 0, 1), true);  // a shell running
    assert.equal(due({status: "busy"}, true, 0, 1), true);
    assert.equal(due({tasks: {}}, true, 2, 1), true);           // tasks still shown
  });
});

// imperatorium-c9 (2026-11-24): a session started from an administrator
// terminal could be neither stopped nor closed from the window, and nothing
// said why. It is marked "admin" now, and Stop on a session whose turn is
// over but whose background shell runs opens that shell's task view.
describe("sessions that run as administrator, and Stop with only a shell left", () => {
  const tip = SCRIPT.slice(find(SCRIPT, "const ADMIN_TIP"), find(SCRIPT, ";\n", find(SCRIPT, "const ADMIN_TIP")) + 2);
  const head = (s) => evalJson(cat(SHARED, STUBS, tip, "\n", fn("headSub"),
    "\nprocess.stdout.write(JSON.stringify(headSub(", j(s), ", '')));"));

  it("puts an admin badge in the Session Subtitle of an elevated session only", () => {
    const admin = head({cwd: "C:/src/imperatorium", elevated: true});
    assertIn('<span class="hadm" title="runs as administrator: Imperatorium cannot type into its terminal', admin);
    assertIn(">admin</span>", admin);
    assertNotIn("hadm", head({cwd: "C:/src/imperatorium"}));
  });

  it("marks the tile, and Stop opens the task view it names", () => {
    assertIn('s.elevated ? `<span class="hb adm" title="${esc(ADMIN_TIP)}">admin</span>` : ""', SCRIPT);
    assertIn("if (r.background && r.task && selected === k) openTask(r.task);", SCRIPT);
  });
});
