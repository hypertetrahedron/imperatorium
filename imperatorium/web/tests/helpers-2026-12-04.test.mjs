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

describe("A Helper's answer in the chat", () => {
  const FOLD = between(SCRIPT, "function helperHead(it){", "\n// Pure: the \"forked from\" marker");
  const runFold = expr => evalJson(cat("const esc = x => String(x).replace(/</g, '&lt;');\n", FOLD,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  const turn = text => ({speaker: "you", via: "inbox", blocks: [{kind: "text", text}]});
  it("reads the header the dispatcher writes", () => {
    const t = turn("[Imperatorium Helper h-0a1b2c \u00b7 OpenAI: GPT-6.2 Sol (OpenRouter) \u00b7 done \u00b7 $0.12 \u00b7 review of the plan]\nThis is another model's answer...");
    assert.deepEqual(runFold(`helperHead(${j(t)})`),
      {id: "h-0a1b2c", label: "OpenAI: GPT-6.2 Sol (OpenRouter)", state: "done", cost: "$0.12", title: "review of the plan"});
    const noCost = turn("[Imperatorium Helper h-0a1b2c \u00b7 Haiku 5.5 (Claude) \u00b7 failed]\nThe Helper did not finish");
    assert.deepEqual(runFold(`helperHead(${j(noCost)})`), {id: "h-0a1b2c", label: "Haiku 5.5 (Claude)", state: "failed", title: ""});
    const viaMod = turn("[Delivered by Imperatorium, the session dispatcher on this machine - there is no sending session behind it.]\n\n" + t.blocks[0].text);
    assert.equal(runFold(`helperHead(${j(viaMod)})`).id, "h-0a1b2c", "after the delivery note");
    assert.equal(runFold(`helperHead(${j(turn("have this plan reviewed by gpt"))})`), null);
    assert.equal(runFold(`helperHead(${j({...t, speaker: "claude"})})`), null, "only a delivered prompt");
  });
  it("is folded, with the header in view", () => {
    const html = runFold(`helperTurnHtml({}, {id: "h-1", label: "Kimi <K2>", state: "over_budget", cost: "$2.01", title: "tests"}, "<p>body</p>", 7, false)`);
    assert.match(html, /^<div class="turn helper-turn" data-i="7"><details class=hlp><summary>/);
    assert.match(html, /<b>Kimi &lt;K2><\/b>/);
    assert.match(html, /class="hs bad">over_budget/);
    assert.match(html, /<\/summary><p>body<\/p><\/details>/);
  });
});
