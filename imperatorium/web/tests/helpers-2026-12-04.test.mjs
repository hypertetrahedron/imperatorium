// Helpers in the window (2026-12-04, docs/research-multi-model.md): a
// Helper's own session sits under the session that started it, marked as a
// Helper; the session's Helpers are rows of its tile's task list, counted
// as running, saying when one waits for you, with Stop.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, between, evalJson, cat } from "./load.mjs";

const j = JSON.stringify;
const ORDER = between(SCRIPT, "function forkOrder(", "\nfunction drawSessions");
const runOrder = expr => evalJson(cat(
  "const key = s => s.key;\nconst nameOf = s => s.name || s.key;\nconst esc = x => String(x);\n",
  "const tile = (s, short, d) => '';\nconst stateOf = s => ['d-idle', 'x'];\nconst isUnread = s => false;\n",
  "const asking = () => false;\nconst prefs = {};\n",
  ORDER, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

const TASKS = between(SCRIPT, "const TASK_MARK = ", "\n// Pure: the rows under the tile's Tasks header") +
  "\n" + between(SCRIPT, "function taskActions(t){", "\nfunction drawTaskView");
const runTasks = expr => evalJson(cat(
  "const esc = x => String(x);\nconst age = t => 'a while';\nconst RUNNING = {busy: 1};\n",
  "let taskView = null, tvArm = '';\n",
  "const localStorage = {getItem: () => null, setItem: () => {}};\nconst drawTileTasks = () => {};\nconst current = () => null;\n",
  TASKS, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

describe("Helper tiles", () => {
  it("a Helper's own session nests under the session that started it", () => {
    const list = [{key: "h1", name: "repo-fe", helper: {parent: "p1", label: "GPT-6.2 Sol (OpenRouter)", title: "review"}},
                  {key: "p1", name: "main"}, {key: "x", name: "other"}];
    assert.deepEqual(runOrder(`forkOrder(${j(list)}).map(([s, d]) => [s.key, d])`), [["p1", 0], ["h1", 1], ["x", 0]]);
    const mark = runOrder(`forkMark(${j(list[0])}, ${j(list)})`);
    assert.match(mark, /helper/);
    assert.match(mark, /a Helper main started: GPT-6.2 Sol \(OpenRouter\) - review/);
    assert.equal(runOrder(`forkMark({key: "y"}, [])`), "");
  });
});

describe("Helper task rows", () => {
  const running = {id: "helper:h-1", kind: "helper", helper: "h-1", label: "GPT-6.2 Sol · review", started: 1};
  it("counts as running and is said as a Helper", () => {
    const l = runTasks(`taskList({status: "idle"}, [${j(running)}, ${j({...running, id: "helper:h-2", done: true, status: "completed"})}])`);
    assert.equal(l.running.length, 1);
    assert.equal(l.done.length, 1);
    assert.equal(runTasks(`taskSummary(${j([running, running])})`), "2 Helpers");
  });
  it("says when it waits for you, and offers Stop only while it runs", () => {
    const asks = {...running, waiting_for_person: ["PowerShell: python test_calc.py"]};
    assert.match(runTasks(`taskRow(${j(asks)}, 2, false, true)`), /asks you/);
    assert.match(runTasks(`taskActions(${j(running)})`), /data-tvact="hstop"/);
    assert.doesNotMatch(runTasks(`taskActions(${j({...running, done: true, text: "answer"})})`), /hstop/);
  });
});
