// The prompt box: the queue, Send, drafts, slash commands and pickers, Stop, and the send line.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, runFns as run, cat, j, assertIn, assertNotIn, between, evalJson, MEMORY_STORAGE, SHARED, CSS,
  renderShell, assertLess,
} from "./load.mjs";

const PURE = between(SCRIPT, "// Pure: the commands whose name or alias starts", "\n// The pop-up the pickers and views draw in.");

const KEYS = between(SCRIPT, "// Pure: whether a key in the prompt box belongs to the list", "\n\nasync function send(mode){");

const runKeys = expr => evalJson(cat(PURE, "\n", KEYS, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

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

describe("SendLine", () => {
  /** The press-hold helpers, say/showSaid, with a stub DOM; `expr` after them. */
  const pressesJs = (expr) => {
    const body = between(SCRIPT, "const pressedIn", "\nfunction drawSessions") + "\n" + between(SCRIPT, "function setText(", "\n");
    return evalJson(cat(
      "const line = {textContent: ''}; const $ = () => line;",
      " let selected = 'a'; const timers = []; const setTimeout = f => timers.push(f);\n", body,
      "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  };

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

describe("Drafts", () => {
  /** The prompt box keeps one unsent draft per session. */
  const runJs = (steps) => {
    const body = between(SCRIPT, "// -- one unsent draft per session", "let ticks = 0;");
    return evalJson(cat(
      "const box = {value: ''}; const $ = () => box; let selected = null, view = 'session';\n",
      MEMORY_STORAGE, body, "\n", steps));
  };

  it("switching parks and restores", () => {
    const got = runJs(cat(
      "const seen = [];",
      "selected = 'a'; syncDraft(); box.value = 'half a thought'; noteDraft();",
      "selected = 'b'; syncDraft(); seen.push(box.value); box.value = 'other'; noteDraft();",
      "selected = 'a'; syncDraft(); seen.push(box.value);",
      "selected = 'b'; syncDraft(); seen.push(box.value);",
      "process.stdout.write(JSON.stringify(seen));"));
    assert.deepEqual(got, ["", "half a thought", "other"]);
  });

  it("sent draft is gone and late clear spares the new box", () => {
    const got = runJs(cat(
      "selected = 'a'; syncDraft(); box.value = 'go'; noteDraft();",
      "selected = 'b'; syncDraft(); box.value = 'typing in b'; noteDraft();",
      "clearPrompt('a');",  // a's send finished after the switch
      "const inB = box.value; selected = 'a'; syncDraft();",
      "process.stdout.write(JSON.stringify([inB, box.value]));"));
    assert.deepEqual(got, ["typing in b", ""]);
  });
});

// Send to a new session (2026-11-22): the Send button's four options, the
// dialog before a worktree is made, and the warnings it carries.
describe("SendToNewSession", () => {
  const ASK = between(SCRIPT, "const SPAWN_TITLE = {", "async function worktreeConfirm(");
  const OUT = between(SCRIPT, "// Pure: the status line once it started.", "// kind: new | fork | resume;");
  const ask = (plan, confirm) => evalJson(cat(SHARED, "\n", ASK, "\n", OUT,
    "\nconst a = spawnAsk(", JSON.stringify(plan), ", ", String(confirm), ");",
    "\nprocess.stdout.write(JSON.stringify(a && {body: a.body, keys: a.buttons.map(b => b[0]), foot: a.foot}));"));
  const base = {placement: "worktree", folder: "C:/p", warning: "", dirty_count: 0, dirty: [], kind: "new",
    where: "window", occupied: true, parent_live: false, mid_turn: false};

  it("asks before a worktree, unless Settings says not to", () => {
    const a = ask(base, true);
    assert.deepEqual(a.keys, ["tree", "here", "cancel"]);
    assertIn("git worktree", a.body);
    assertIn("Settings > Worktrees", a.foot);
    assert.equal(ask(base, false), null);
    assert.equal(ask({...base, placement: "here"}, true), null);
  });

  it("a fork from uncommitted work warns even with the question off", () => {
    const plan = {...base, kind: "fork", warning: "dirty", dirty_count: 14, parent_live: true,
      dirty: ["a.rs", "b.rs"]};
    const a = ask(plan, false);
    assert.deepEqual(a.keys, ["copy", "nocontext", "here", "cancel"]);
    assertIn("14 uncommitted file(s)", a.body);
    assertIn("and 12 more", a.body);
    assertIn("you resolve that yourself", a.body);
    assert.equal(a.foot, "");
  });

  it("resume into a worktree says its edits stay behind; not git says the folder is shared", () => {
    const b = ask({...base, kind: "resume", warning: "behind", dirty_count: 1, dirty: ["x"]}, false);
    assert.deepEqual(b.keys, ["tree", "here", "cancel"]);
    assertIn("stay there", b.body);
    const s = ask({...base, placement: "here", warning: "shared"}, true);
    assert.deepEqual(s.keys, ["here", "cancel"]);
    assertIn("not a git repository", s.body);
    // A repository git refuses (2026-12-03): git's reason, escaped, not "not a git repository".
    const r = ask({...base, placement: "here", warning: "refused",
                   reason: "git refuses //srv/app: <run> git config --global --add safe.directory '//srv/app'"}, true);
    assert.deepEqual(r.keys, ["here", "cancel"]);
    assertIn("is a git repository, but git would not work in it", r.body);
    assertIn("&lt;run&gt; git config --global --add safe.directory", r.body);
    assert.ok(!r.body.includes("not a git repository"), r.body);
  });

  it("mid-turn, it says where the context ends", () => {
    const a = ask({...base, kind: "fork", mid_turn: true, parent_live: true}, true);
    assertIn("last finished turn", a.body);
    assertIn("the tab opens when that turn ends", a.body);
  });

  it("the status line says where it went", () => {
    const run = r => evalJson(cat(ASK, "\n", OUT, "\nprocess.stdout.write(JSON.stringify(spawnOutcome(", JSON.stringify(r), ")));"));
    assert.equal(run({where: "background", placement: "worktree", branch: "worktree-x", bg_id: "1f2e"}),
      "started in the background in a new worktree (worktree-x) · 1f2e");
    assertIn("the tab opens when that turn ends", run({where: "window", first_turn: "headless", placement: "here"}));
    assertIn("opened a new session", run({where: "window", kind: "new", placement: "here"}));
  });

  it("the Send menu has the four options; Background and New / Fork are gone", () => {
    const page = renderShell();
    const menu = page.slice(page.indexOf("id=sendmore"), page.indexOf("</details>", page.indexOf("id=sendmore")));
    for (const k of ["new window", "fork window", "new background", "fork background"]) assertIn(`data-spawn="${k}"`, menu);
    for (const label of [">Send to New Session<", ">Send to New Session with Context<",
      ">Send to New Background Session<", ">Send to New Background Session with Context<"]) assertIn(label, menu);
    assertNotIn("id=bg ", page);
    assertNotIn("id=launch", page);
    assertIn("<input type=checkbox id=nbg>", page);
    assertIn("<div id=spawnbox class=popup hidden>", page);
    assertIn('spawnFrom(e.shiftKey ? "fork" : "new", "background")', SCRIPT);
    assertNotIn('send("background")', SCRIPT);
    assertIn("#spawnbox .sbwarn", CSS);
  });
});

describe("PromptGrip", () => {
  const clamp = (want, now, pane) => evalJson(cat(
    between(SCRIPT, "const PROMPT_MIN", "\n"), "\n", between(SCRIPT, "const promptClamp", "\n"),
    "\nprocess.stdout.write(JSON.stringify(promptClamp(", want, ",", now, ",", pane, ")));"));

  it("the edge sits on top of the prompt area and the box's own corner is gone", () => {
    const html = renderShell();
    assertLess(html.indexOf("<textarea id=prompt"), html.indexOf("<div id=promptgrip"));
    assertLess(html.indexOf("<div id=promptgrip"), html.indexOf("<div id=bar>"));
    assertIn("#promptgrip{position:absolute;left:0;right:0;top:-4px", CSS);
    assertIn("resize:none;min-height:62px", CSS);
    assertNotIn("resize:vertical;min-height:62px", CSS);
  });

  it("the box takes the chat's room but leaves it some", () => {
    assert.equal(clamp(300, 100, 500), 300);   // 200 taken from a 500 chat
    assert.equal(clamp(900, 100, 500), 480);   // the chat keeps 120
    assert.equal(clamp(10, 100, 500), 62);     // never smaller than its minimum
  });

  it("the height is remembered, and double-click puts it back", () => {
    assertIn('localStorage.setItem("imperatorium.promptHeight"', SCRIPT);
    assertIn('grip.addEventListener("dblclick", () => setPromptHeight(0, true));', SCRIPT);
  });
});

describe("SlashList", () => {
  const L = `[{name: "compact"}, {name: "config", aliases: ["settings"]}, {name: "context"}, {name: "co"}, {name: "model"}]`;

  it("matches by name or alias, the exact one first", () => {
    assert.deepEqual(runKeys(`slashMatches(${L}, "co").map(c => c.name)`), ["co", "compact", "config", "context"]);
    assert.deepEqual(runKeys(`slashMatches(${L}, "set").map(c => c.name)`), ["config"]);
    assert.deepEqual(runKeys(`slashMatches(${L}, "", 2).length`), 2);
  });

  it("Tab completes; Enter completes only what is not a whole command yet", () => {
    assert.deepEqual(runKeys(`[slashKey(true, "/com", ["compact"], "Tab"), slashKey(true, "/com", ["compact"], "Enter"),
      slashKey(true, "/compact", ["compact"], "Enter"), slashKey(false, "/com", ["compact"], "Tab"),
      slashKey(true, "/c", [], "Escape"), slashKey(true, "/c", [], "ArrowDown"), slashKey(true, "/c", [], "a")]`),
      [true, true, false, false, "close", "move", false]);
  });

  it("each command says what it does from here", () => {
    assert.deepEqual(runKeys(`["run", "picker", "terminal"].map(how => howTag({how}))`),
      ["runs here", "picker here", "terminal only"]);
  });

  it("a command that prompts the model says it starts a turn", () => {
    assert.equal(runKeys(`howTag({how: "run", turn: true})`), "starts a turn");
  });

  it("is under the prompt box, and completes on a click", () => {
    assertIn("<div id=ask><div id=slashlist role=listbox hidden></div><textarea id=prompt", renderShell());
    assertIn('const o = e.target.closest("[data-sli]");', SCRIPT);
  });
});

describe("SlashPickers", () => {
  const CAT = `{models: [
  {value: "default", displayName: "Default (recommended)", resolvedModel: "claude-opus-5-5", supportedEffortLevels: ["low", "high"]},
  {value: "opus", displayName: "Opus 5.5", resolvedModel: "claude-opus-5-5", supportedEffortLevels: ["low", "high", "max"]},
  {value: "haiku", displayName: "Haiku 5.5", resolvedModel: "claude-haiku-5-5", supportedEffortLevels: ["low", "medium"]}]}`;

  it("finds the session's model by id, alias or name", () => {
    assert.deepEqual(runKeys(`[catalogModel(${CAT}, "claude-haiku-5-5").value, catalogModel(${CAT}, "opus").value,
      catalogModel(${CAT}, "Opus 5.5").value, catalogModel(${CAT}, "nonesuch"), catalogModel(null, "opus")]`),
      ["haiku", "opus", "opus", null, null]);
  });

  it("offers the effort levels the current model takes, else every one", () => {
    assert.deepEqual(runKeys(`[effortLevels(${CAT}, "claude-haiku-5-5"), effortLevels(${CAT}, ""), effortLevels(null, "")]`),
      [["low", "medium"], ["low", "high", "max", "medium"], ["low", "medium", "high", "xhigh", "max"]]);
  });

  it("a picker or a view the dispatcher names opens here instead of a refusal", () => {
    assertIn('if (r.how && r.how !== "terminal"){\n    dropPending(p.id);', SCRIPT);
    // After the caller clears the prompt box, so /add-dir can fill it in.
    assertIn('say("", key(s));\n    queueMicrotask(() => slashHere(s, r.how, r.what, r.name));', SCRIPT);
    assertIn('if (how === "picker") return openPicker(s, what);', SCRIPT);
    assertIn('sendSlash(s, "/" + what + " " + v)', SCRIPT);
  });

  it("New session asks for the model and effort too", () => {
    const page = renderShell();
    assertIn("<label for=nmodel>Model</label><select id=nmodel>", page);
    assertIn("<select id=neffort", page);
    assertIn('spawnFrom("new", bg ? "background" : "window", {session_id: null, cwd: p.path,', SCRIPT);
    // 2026-11-23: no greeting - a background session with no task starts idle.
    // 2026-12-02: and the provider of the model chosen (OpenRouter).
    assertIn('prompt: bg ? text : "", permission_mode: mode, model, effort, provider});', SCRIPT);
  });
});

describe("SlashViews", () => {
  it("reads through the session's mod, window only, and offers Show Window without one", () => {
    assertIn('post("/api/session/op", {session_id: key(s), op, args: args || {}}', SCRIPT);
    assertIn('(r.no_mod ? `<button class=sm data-slshow>Show Window</button>` : "")', SCRIPT);
  });

  it("/config changes one row at a time, as the menu would", () => {
    assertIn('op: "config_set", args: {key: r.key, value}', SCRIPT);
    assertIn('const dis = r.isLocked ? " disabled" : "";', SCRIPT);
  });

  it("a refusal only the terminal can act on carries Show Window", () => {
    assertIn('p.state === "failed" && p.show ? `<button class="ghost tiny" data-showwin', SCRIPT);
    assertIn('if (e.target.closest && e.target.closest("[data-showwin]")){ act("show"); return; }', SCRIPT);
    assertIn("<div id=slashbox class=popup hidden>", renderShell());
    assertIn("#slashlist[hidden]{display:none}", CSS);
  });
});

describe("StopButton", () => {
  it("shows only for a local session in the middle of a turn", () => {
    const got = evalJson(cat(
      "const RUNNING = {busy: 'working', shell: 'running a command'};\n",
      between(SCRIPT, "const canStop =", "\n"),
      "\nprocess.stdout.write(JSON.stringify([canStop({status: 'busy'}), canStop({state: 'working'}),",
      " canStop({status: 'shell'}), canStop({status: 'idle'}), canStop({status: 'busy', remote: true}), canStop(null)]));"));
    assert.deepEqual(got, [true, true, true, false, false, false]);
    assertIn("<button id=stop class=\"ghost danger\" hidden", renderShell());
  });

  it("Esc in the prompt box stops a working turn, and is never sent twice at once", () => {
    assertIn('if (view === "session" && canStop(current())){ e.preventDefault(); stopTurn(); }', SCRIPT);
    assertIn("if (Date.now() - stopAt < 3000) return true;", SCRIPT);
    assertIn('post("/api/stop", {session_id: k})', SCRIPT);
  });
});
