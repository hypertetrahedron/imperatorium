// The Task Map, 2026-12-12 (user request): idle shared Helpers fold into a
// button; a session another session's command started hangs from it; a
// finished session is faded.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, TASKMAP, TASKMAP_CSS, ESC, between, evalJs, evalJson, j, cat, assertIn, assertNotIn } from "./load.mjs";

const PURE = cat(ESC, "\n", between(SCRIPT, "// -- formatters", "// -- end formatters"), "\n", between(SCRIPT, "const normDir", "\n"), "\n",
  between(TASKMAP, "// -- map: pure", "// -- map: wherever it shows"));
const run = (body) => evalJson(cat(PURE, "\n", body));
const html = (body) => evalJs(cat(PURE, "\n", body));

const NOW = 100000;
const DATA = {
  now: NOW,
  nodes: [
    {id: "S1", kind: "session", name: "imperatorium-56", state: "working", session: "S1", started_at: NOW - 3000},
    {id: "dev/P1", kind: "session", name: "imp-net-probe", state: "finished", session: "P1", host: "dev", started_at: NOW - 600,
     parent: "S1", parent_via: "command", parent_probable: false},
    {id: "dev/P2", kind: "session", name: "imp-net-probe2", state: "working", session: "P2", host: "dev", started_at: NOW - 60,
     parent: "S1", parent_via: "command", parent_probable: true},
    {id: "h-idle", kind: "helper", name: "evaluator", state: "complete", shared: true, parent: "S1"},
    {id: "h-busy", kind: "helper", name: "reviewer", state: "working", shared: true, parent: "S1"},
    {id: "h-asked", kind: "helper", name: "asked", state: "complete", shared: true, parent: "S1"},
  ],
  requests: [{id: "q_1", from: "S1", to: "h-asked", state: "completed", open: false, created_at: NOW - 100}],
};
const ROWS = [{key: "dev/P1", sid: "P1", state: ["d-ready", "idle"], name: "imp-net-probe"}];
const MODEL = (opts, open) => `const m = mapModel(${j(DATA)}, ${j(ROWS)}, ${j(opts || {finished: true})}, new Set(${j(open || [])}));`;

describe("TaskMapIdleSharedHelpers", () => {
  it("an idle shared Helper folds; a working one or one with a request stays", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({shared: m.shared.map(n => n.id), idle: m.idleShared, open: m.idleOpen}))`);
    assert.deepEqual(m, {shared: ["h-busy", "h-asked"], idle: 1, open: false});
    const fin = run(MODEL({finished: false}) + `process.stdout.write(JSON.stringify(m.shared.map(n => n.id)))`);
    assert.deepEqual(fin, ["h-busy"], "an ended request counts only while Finished requests shows it");
  });
  it("the button opens them, and All sessions shows them", () => {
    const opened = run(MODEL({finished: true}, ["idle:shared"]) + `process.stdout.write(JSON.stringify(m.shared.map(n => n.id)))`);
    assert.deepEqual(opened, ["h-idle", "h-busy", "h-asked"]);
    const all = run(MODEL({finished: true, all: true}) + `process.stdout.write(JSON.stringify(m.shared.length))`);
    assert.equal(all, 3);
    const foot = html(MODEL() + `process.stdout.write(mapFootHtml(m, false))`);
    assertIn("data-mapidle", foot);
    assertIn("1 idle shared Helper<", foot);
    const hide = html(MODEL({finished: true}, ["idle:shared"]) + `process.stdout.write(mapFootHtml(m, false))`);
    assertIn("Hide idle shared Helpers", hide);
    assertNotIn("data-mapidle", html(MODEL({finished: true, all: true}) + `process.stdout.write(mapFootHtml(m, true))`));
  });
});

describe("TaskMapStartedByCommand", () => {
  it("the sessions a command started hang from the session that ran it", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({tasks: m.tasks.map(t => t.id), kids: m.tasks[0].kids.map(k => k.id), alone: m.alone.length}))`);
    assert.deepEqual(m.tasks, ["S1"]);
    assert.deepEqual(m.kids, ["h-busy", "h-asked", "dev/P1", "dev/P2"], "the shared Helpers it started hang from it too (the idle one is folded)");
    assert.equal(m.alone, 0, "not on their own any more");
  });
  it("on a dash-dot line, fainter when matched by name and time only", () => {
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="start cmd"', h);
    assertIn('class="start cmd probable"', h);
    assertIn(".medges path.start.cmd", TASKMAP_CSS);
    assertIn("started by command", TASKMAP);
  });
  it("its details say who started it and how", () => {
    const h = html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("dev/P1"), m, () => "14:02"))`).replace(/<[^>]+>/g, " ");
    assertIn("Started by", h);
    assertIn("imperatorium-56, 14:02 (by a command)", h);
    assertNotIn("Forked from", h);
    const p = html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("dev/P2"), m, () => "14:02"))`);
    assertIn("probably, by a command", p);
  });
  it("a finished session is finished whatever its row says, and faded", () => {
    const st = run(MODEL() + `process.stdout.write(JSON.stringify(m.by.get("dev/P1").st))`);
    assert.equal(st.cat, "finished");
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="mcard c-finished" data-mapnode="dev/P1"', h);
    assertIn(".mcard.c-finished", TASKMAP_CSS);
  });
});
