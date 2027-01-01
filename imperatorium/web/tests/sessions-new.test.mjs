// Starting sessions: New session, following the one just launched, worktrees, and History.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, runFns as run, cat, j, assertIn, renderShell, between, evalJson, assertNotIn, SHARED, ESC,
} from "./load.mjs";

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

describe("FollowNewSession", () => {
  /** New selects the session it launched once that shows up on the board. */
  const runJs = (steps) => {
    const body = between(SCRIPT, "let following = null;", "// -- queue");
    return evalJson(cat(
      "let sessions = [], selected = 'old', autoPicked = null, recentSel = []; const key = s => s.sessionId;",
      " const say = {textContent: ''}; const $ = () => say; const nameOf = s => s.sessionId;",
      " const calls = []; const showCached = () => calls.push('paint');",
      " const drawSessions = () => {}; const refreshTab = () => {};",
      " const loadStatus = () => {}; const loadProcs = () => {}; let view = 'session'; const setView = v => view = v;\n",
      body, "\n", steps));
  };

  it("selected once it appears", () => {
    const got = runJs(cat(
      "follow('new'); sessions = [{sessionId: 'old'}]; catchFollowed();",
      " const before = selected; sessions.push({sessionId: 'new'}); catchFollowed();",
      " const after = selected; selected = 'old'; catchFollowed();",
      " process.stdout.write(JSON.stringify([before, after, selected, calls.length]));"));
    assert.deepEqual(got, ["old", "new", "old", 1]);
  });

  it("given up once the person picks another session", () => {
    const got = runJs(cat(
      "follow('new'); selected = 'other'; sessions = [{sessionId: 'new'}, {sessionId: 'other'}]; catchFollowed();",
      " process.stdout.write(JSON.stringify([selected, following, calls.length]));"));
    assert.deepEqual(got, ["other", null, 0]);
  });

  it("still followed when the list only fell back to another", () => {
    const got = runJs(cat(
      "follow('new', null); selected = autoPicked = 'other'; sessions = [{sessionId: 'new'}]; catchFollowed();",
      " process.stdout.write(JSON.stringify([selected, following, autoPicked, recentSel]));"));
    assert.deepEqual(got, ["new", null, null, ["new"]]);
  });

  it("a session nobody started from here is announced, not switched to", () => {
    const got = runJs(cat(
      "sessions = [{sessionId: 'old'}, {sessionId: 'helper'}]; catchStarted('helper');",
      " process.stdout.write(JSON.stringify([selected, say.textContent, calls.length]));"));
    assert.deepEqual(got, ["old", "new session helper started", 0]);
  });

  it("given up after the deadline", () => {
    const got = runJs(cat(
      "follow('new'); following.until = Date.now() - 1;",
      " sessions = [{sessionId: 'new'}]; catchFollowed();",
      " process.stdout.write(JSON.stringify([selected, following]));"));
    assert.deepEqual(got, ["old", null]);
  });

  it("the header offers the buttons", () => {
    for (const needle of ["follow(r.session_id, stay)", "catchFollowed();"]) assertIn(needle, SCRIPT);
    // Show Window is in the View menu since 2026-11-17.
    assertIn(">Show Window</button>", renderShell());
    // New+close is gone since 2026-11-22 (/new does it); new sessions start
    // from the Send button's menu.
    for (const needle of ["data-act=new-close", ">New+close<"]) assertNotIn(needle, renderShell());
    assertIn('data-spawn="new window"', renderShell());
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

// Worktree visibility (2026-11-22): which worktree a session is in, from
// the View menu, the Worktrees tab and History.
describe("WorktreeVisibility", () => {
  const HELP = between(SCRIPT, "const managedWorktree =", "\n\n// The project a session belongs to");
  const WHO = between(SCRIPT, "// Who a worktree card says works in it:", "async function finishWorktree(");
  const run = expr => evalJson(cat(SHARED, "\n", HELP, "\n", WHO,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  // Windows paths, quoted for the evaluated code.
  const W = JSON.stringify(String.raw`C:\src\app\.claude\worktrees\fix-it`);
  const X = JSON.stringify(String.raw`C:\r\.claude\worktrees\x`);

  it("knows a managed worktree and names it under its project", () => {
    assert.deepEqual(run(`[managedWorktree(${W}), managedWorktree("C:/src/app"), placeName(${W}), placeName("C:/src/app/"),
      sameDir(${JSON.stringify(String.raw`C:\A\b`)}, "c:/a/B/")]`),
      [{main: "C:/src/app", name: "fix-it"}, null, "app \u00b7 worktree fix-it", "app", true]);
  });

  it("a worktree card names the sessions working in it", () => {
    const got = run(`(globalThis.sessions = [{sessionId: "s1", name: "parser", cwd: ${X}},
      {sessionId: "s2", name: "old", cwd: "C:/r/.claude/worktrees/x", resumable: true}],
      [worktreeWho({agent: true, path: "C:/r/.claude/worktrees/x"}), worktreeWho({agent: true, path: "C:/r/.claude/worktrees/y"}),
       worktreeWho({agent: false, path: "C:/elsewhere"})])`);
    assertIn('data-wpick="s1"', got[0]);
    assertIn(">parser<", got[0]);
    assertNotIn("old", got[0]);
    assert.equal(got[1], "no session running in it");
    assert.equal(got[2], "made by hand - not managed here");
  });

  it("the View menu opens the folder and merges a worktree back; History shows the project", () => {
    const page = renderShell();
    const view = page.slice(page.indexOf("id=viewmenu"), page.indexOf("</details>", page.indexOf("id=viewmenu")));
    assertIn("<button id=editbtn data-act=editor", view);
    assertIn("<button id=mergebtn data-act=mergeback", view);
    assertIn('$("#mergebtn").hidden = !(local && managedWorktree(s.cwd));', SCRIPT);
    assertIn('post("/api/open_path", {path: s.cwd, session_id: key(s), editor: true})', SCRIPT);
    assertIn('if (what === "mergeback") return finishWorktree(s, "merge", s.cwd);', SCRIPT);
    assertIn("${esc(placeName(r.cwd))}", SCRIPT);
    assertNotIn('"background session" : "made by hand', SCRIPT);
  });
});

describe("HistoryFilters", () => {
  const DIRS = cat(
    between(SCRIPT, "const folder =", "\n"), "\n",
    between(SCRIPT, "const managedWorktree =", "\n\n// The project a session belongs to"), "\n",
    between(SCRIPT, "const normDir = p =>", "\n"), "\n");

  const body = () => cat(ESC, "\n", DIRS, between(SCRIPT, "// Pure: the query string for the History search.", "// /resume (and History"));
  const run = (code) => evalJson(cat(body(), "\n", code));

  it("asks for the folder, order and time only when chosen", () => {
    const got = run(cat("process.stdout.write(JSON.stringify([historyQuery('pi tunnel', '', 'modified', ''),",
      " historyQuery('', 'C:\\\\w\\\\app', 'created', '7')]));"));
    assert.deepEqual(got, ["/api/history?q=pi%20tunnel", "/api/history?q=&folder=C%3A%5Cw%5Capp&sort=created&days=7"]);
  });

  it("lists every folder with its count, keeps the chosen one, escaped", () => {
    const got = run(cat("process.stdout.write(JSON.stringify([",
      " folderOptions([{folder: 'C:\\\\w\\\\App', count: 3}, {folder: 'C:\\\\w\\\\<x>', count: 1}], 'c:/w/app/'),",
      " folderOptions([], 'C:\\\\w\\\\new')]));"));
    assertIn('<option value="">all folders</option>', got[0]);
    assertIn(' selected title="C:\\w\\App">App (3)</option>', got[0]);
    assertIn("&lt;x&gt; (1)", got[0]);
    assertIn('value="C:\\w\\new" selected', got[1]);
    assertIn("new (0)", got[1]);
  });

  it("says when a session was active and, on another day, when it started", () => {
    const got = run(cat("const d = new Date(2026, 10, 23, 10, 0).getTime() / 1000;\n",
      "process.stdout.write(JSON.stringify([histWhen({modified: d, created: d - 3600}),",
      " histWhen({modified: d, created: d - 3 * 86400}), histWhen({modified: d})]));"));
    assertNotIn("started", got[0]);
    assertIn(" · started ", got[1]);
    assert.ok(got[2].startsWith("active "));
  });

  it("has the controls, and /resume opens it on the session's folder", () => {
    const page = renderShell();
    for (const id of ["id=hfolder", "id=hsort", "id=hdays", "id=histbias"]) assertIn(id, page);
    for (const v of ["modified", "created", "oldest", "title", "size"]) assertIn(`<option value=${v}>`, page);
    assertIn('if (what === "history") return historyFor(s);', SCRIPT);
    const forS = between(SCRIPT, "function historyFor(", "let histBiased");
    assertIn("(w ? w.main : s.cwd)", forS);   // a worktree session: its project's folder
    assertIn("Show all folders", forS);
    // From the menu it starts on every folder.
    assertIn('if (!histBiased){ $("#hfolder").value = ""; $("#histbias").hidden = true; }', SCRIPT);
    assertIn('["#hfolder", "#hsort", "#hdays"].forEach(sel => $(sel).addEventListener("change", search));', SCRIPT);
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
