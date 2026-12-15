// The window's shell: menus, pop-ups, paths, and the project changes view.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, between, evalJson, cat, renderShell, assertIn, assertNotIn, j } from "./load.mjs";

describe("SidebarMenu", () => {
  it("+ new, history and insights are one ☰ menu", () => {
    const page = renderShell();
    assertIn("<details id=sidemenu class=menu>", page);
    const menu = page.slice(page.indexOf("id=sidemenu"), page.indexOf("</details>", page.indexOf("id=sidemenu")));
    for (const want of ["id=new", "data-view=history", "data-view=insights"]) assertIn(want, menu);
    assertNotIn("id=picker", page);
  });

  it("the New Session dialog asks for the project and the permission mode", () => {
    const page = renderShell();
    assertIn("<div id=newbox hidden>", page);
    for (const m of ["default", "acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions"])
      assertIn(`<option value=${m}>`, page);
    // 2026-11-23: no greeting - a background session with no task starts idle.
  });

  it("projects are found by name or folder", () => {
    const got = evalJson(cat(between(SCRIPT, "function projectHits(", "function drawProjects("),
      "\nconst L = [{name: 'laser-ledger', path: 'C:/w/laser-ledger'}, {name: 'gem-trip', path: 'Y:/p/gem-trip'}];",
      "\nprocess.stdout.write(JSON.stringify([projectHits(L, 'laser').map(p => p.name),",
      " projectHits(L, 'y:/p').map(p => p.name), projectHits(L, '').length, projectHits(L, 'gemtrip').length]));"));
    assert.deepEqual(got, [["laser-ledger"], ["gem-trip"], 2, 1]);
  });
});

describe("PathMenu", () => {
  it("a click on a path offers open, its folder, or copy", () => {
    assertIn("<div id=pathmenu class=pathmenu role=menu hidden></div>", renderShell());
  });
});

describe("ShowWindowInView", () => {
  it("Show Window is in the View menu, not a header button", async () => {
    const { renderShell } = await import("./load.mjs");
    const html = renderShell();
    const view = html.slice(html.indexOf("id=viewmenu"), html.indexOf("id=findbar"));
    assertIn("<button id=showbtn data-act=show", view);
    assertIn(">Show Window</button>", view);
  });
});

describe("HistoryInsightsPopups", () => {
  it("History and Insights are pop-ups over the window, not in its place", () => {
    const page = renderShell();
    const main = page.slice(page.indexOf("<div id=main>"), page.indexOf("<div id=histbox"));
    assertNotIn("id=historypane", main);
    assertNotIn("id=insightpane", main);
    for (const box of ["histbox", "insightbox"]) {
      const part = page.slice(page.indexOf(`<div id=${box}`));
      assertIn(`<div id=${box} class=popup hidden>`, page);
      assertIn("data-popclose", part.slice(0, 600));
    }
    // Nothing hides the chat any more.
    assertNotIn('$("#sessionpane").hidden = v !== "session"', SCRIPT);
    assertNotIn('$("#ask").hidden = v !== "session"', SCRIPT);
  });

  /** openPopup against stub boxes: which are shown after `calls`. */
  const shown = (calls) => evalJson(cat(
    "const els = {'#histbox': {hidden: true}, '#insightbox': {hidden: true}, '#projbox': {hidden: true}, '#hookbox': {hidden: true}, '#slashbox': {hidden: true}, '#hq': {focus() {}}, '#cdays': {focus() {}}, '#hfolder': {value: ''}, '#histbias': {hidden: true}};\n",
    "let projFor = null, histBiased = false; const openFleetView = () => {}, leaveFleet = () => {};\n",
    "const $ = s => els[s]; const document = {querySelectorAll: () => []};\n",
    "let searched = 0, loaded = 0; const search = () => searched++, loadInsights = () => loaded++, closeMenus = () => {};\n",
    between(SCRIPT, "const POPUPS =", "\n\nfunction setTab("), "\n", calls,
    "\nprocess.stdout.write(JSON.stringify([!els['#histbox'].hidden, !els['#insightbox'].hidden, searched, loaded]));"));

  it("one at a time, and the session view closes them", () => {
    assert.deepEqual(shown("openPopup('history', true);"), [true, false, 1, 0]);
    assert.deepEqual(shown("openPopup('history', true); openPopup('insights', true);"), [false, true, 1, 1]);
    assert.deepEqual(shown("openPopup('insights', true); setView('session');"), [false, false, 0, 1]);
  });
});

describe("ProjectChanges", () => {
  // Peer request 2026-11-17: every branch and worktree of a project in one
  // pop-up, with the files more than one of them changes first.
  const pure = (code) => evalJson(cat(
    "const key = s => s.sessionId;\n",
    between(SCRIPT, "const normDir =", "\n"), "\n",
    between(SCRIPT, "// Pure: the projects there are sessions on this machine in", "function openProject("),
    "\nprocess.stdout.write(JSON.stringify(", code, "));"));

  const LINES = [
    { kind: "main", path: "C:/w/proj", branch: "main" },
    { kind: "worktree", path: "C:/w/proj/.claude/worktrees/x", branch: "wt-x" },
    { kind: "branch", path: null, branch: "side" },
  ];

  it("each session is in the deepest line whose folder holds its own", () => {
    const list = [
      { sessionId: "a", cwd: "C:\\w\\proj" },
      { sessionId: "b", cwd: "C:\\W\\proj\\.claude\\worktrees\\x\\" },
      { sessionId: "c", cwd: "C:\\w\\proj\\sub" },
      { sessionId: "d", cwd: "C:\\w\\other" },
      { sessionId: "e", cwd: "C:\\w\\proj", remote: true },
      { sessionId: "f", cwd: "C:\\w\\project2" },
    ];
    const got = pure("lineSessions(" + j(LINES) + ", " + j(list) + ").map(l => l.map(key))");
    assert.deepEqual(got, [["a", "c"], ["b"], []]);
  });

  it("the projects on offer are this machine's, by name, from the main checkout when a session is there", () => {
    const got = pure("projectChoices(" + j([
      { project: "proj", worktree: "x", cwd: "C:\\w\\proj\\.claude\\worktrees\\x" },
      { project: "proj", cwd: "C:\\w\\proj" },
      { project: "alpha", worktree: "y", cwd: "C:\\w\\alpha\\.claude\\worktrees\\y" },
      { project: "far", cwd: "/srv/far", remote: true },
    ]) + ")");
    assert.deepEqual(got, [
      { name: "alpha", cwd: "C:\\w\\alpha\\.claude\\worktrees\\y" },
      { name: "proj", cwd: "C:\\w\\proj" },
    ]);
  });

  it("each line says what it is", () => {
    assert.deepEqual(pure(j(LINES) + ".map(lineName)"),
      ["main checkout · main", "wt-x · worktree x", "side · branch, no worktree"]);
  });

  it("a pop-up opened from the ☰ menu and the View menu, read when opened and on Refresh", async () => {
    const { renderShell } = await import("./load.mjs");
    const html = renderShell();
    const side = html.slice(html.indexOf("id=sidemenu"), html.indexOf("</details>", html.indexOf("id=sidemenu")));
    assertIn("data-view=project", side);
    const view = html.slice(html.indexOf("id=viewmenu"), html.indexOf("id=findbar"));
    assertIn("data-view=project", view);
    for (const id of ["<div id=projbox class=popup hidden>", "id=pjpick", "id=pjrefresh", "id=projpane", "data-popclose"]) {
      assertIn(id, html.slice(html.indexOf("<div id=projbox")));
    }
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
