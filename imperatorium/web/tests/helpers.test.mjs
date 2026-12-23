// Helpers: their tiles, task rows, answers in the chat, Stop All and the Relay Plan Card.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, between, evalJson, cat, j } from "./load.mjs";

describe("Helper tiles", () => {
  const MARK = between(SCRIPT, "// Pure: the \"forked from\" marker", "\nfunction tree(");

  const runMark = expr => evalJson(cat(
    "const key = s => s.key;\nconst pkey = s => s.key;\nconst nameOf = s => s.name || s.key;\nconst esc = x => String(x);\n",
    MARK, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  // Since 2026-12-18 the list no longer nests it: the Map draws who started
  // whom, and its mark shows the Helper's card there.
  it("a Helper's own session is marked with who started it, and the mark shows its card on the Map", () => {
    const list = [{key: "h1", name: "repo-fe", helper: {id: "h-0a1b2c", parent: "p1", label: "GPT-6.2 Sol (OpenRouter)", title: "review"}},
                  {key: "p1", name: "main"}, {key: "x", name: "other"}];
    const mark = runMark(`forkMark(${j(list[0])}, ${j(list)})`);
    assert.match(mark, /helper/);
    assert.match(mark, /a Helper main started: GPT-6.2 Sol \(OpenRouter\) - review - click to see it on the Map/);
    assert.match(mark, /data-mapof="h-0a1b2c"/);
    assert.equal(runMark(`forkMark({key: "y"}, [])`), "");
  });
});

describe("Helper task rows", () => {
  const TASKS = between(SCRIPT, "const TASK_MARK = ", "\n// Pure: the rows under the tile's Tasks header") +
    "\n" + between(SCRIPT, "function taskActions(t){", "\nfunction drawTaskView");

  const runTasks = expr => evalJson(cat(
    "const esc = x => String(x);\nconst age = t => 'a while';\nconst RUNNING = {busy: 1};\n",
    "let taskView = null, tvArm = '';\n",
    "const localStorage = {getItem: () => null, setItem: () => {}};\nconst drawTileTasks = () => {};\nconst current = () => null;\n",
    TASKS, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  const running = {id: "helper:h-1", kind: "helper", helper: "h-1", label: "GPT-6.2 Sol · review", started: 1};
  // 2026-12-18: a Helper is a card of its own on the Map, not a task row.
  it("is not one of the tile's tasks: the Map draws it", () => {
    const l = runTasks(`taskList({status: "idle"}, [${j(running)}, ${j({...running, id: "helper:h-2", done: true, status: "completed"})}])`);
    assert.equal(l.running.length, 0);
    assert.equal(l.done.length, 0);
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
    const relay = turn("[Imperatorium Relay r-0a1b2c · approved · 2 rounds · $0.40]\nTask: add export");
    assert.deepEqual(runFold(`helperHead(${j(relay)})`), {kind: "Relay", id: "r-0a1b2c", label: "", state: "approved", title: "2 rounds", cost: "$0.40"});
    assert.match(runFold(`helperTurnHtml({}, helperHead(${j(relay)}), "", 1, false)`), /class="who helper">Relay<\/span>[\s\S]*class="hs">approved/);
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

describe("Stop All", () => {
  const SAID = between(SCRIPT, "function stopAllSaid(r){", "\nasync function stopAll(){");
  const runSaid = expr => evalJson(cat(SAID, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  it("says what it stopped and what it could not", () => {
    assert.equal(runSaid(`stopAllSaid({ok: true, turn: "stopped", helpers: ["h-1"], relays: [], tasks: [{id: "b1", ok: true}, {id: "a2", label: "review", ok: false, error: "no mod"}]})`),
      "stopped the turn, 1 Helper, 1 of 2 background tasks - not stopped: review (no mod)");
    assert.equal(runSaid(`stopAllSaid({ok: true, turn: "", helpers: [], relays: [], tasks: []})`), "no turn running, no background tasks");
    assert.equal(runSaid(`stopAllSaid({ok: false, error: "no such session"})`), "no such session");
  });
});

describe("The Relay Plan Card", () => {
  const CARD = between(SCRIPT, "const mayBeRelay =", "\n// Asks, and starts it if wanted");
  const runCard = expr => evalJson(cat("const esc = x => String(x).replace(/</g, '&lt;');\nconst nameOf = s => s.name;\n", CARD,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  it("asks the dispatcher only about a sentence that may be a Relay", () => {
    assert.deepEqual(runCard(`[
      mayBeRelay("implement the new feature using claude opus 5.5 and then review with gpt-6.2 sol"),
      mayBeRelay("add tests, then have it reviewed by kimi"),
      mayBeRelay("fix the bug"), mayBeRelay("review this with care"), mayBeRelay("/review then with x")]`),
      [true, true, false, false, false]);
    assert.deepEqual(runCard(`[
      needsPlanner("get kimi to build the CSV export and have gpt-6.2 sol look it over"),
      needsPlanner("build it with opus, gemini should review"),
      needsPlanner("have this plan reviewed by gpt-6.2 sol"),
      needsPlanner("compare opus and gpt on speed")]`), [true, true, false, false]);
  });
  it("says what would run, and offers Start only when both models were found", () => {
    const ok = {ok: true, relay: {task: "add export", rounds: 2,
      implement: {asked: "opus", model: "opus", label: "Opus 5.5 (Claude)", provider: "claude"},
      reviewers: [{asked: "gpt-6.2 sol", model: "openai/gpt-6.2-sol", label: "GPT-6.2 Sol (OpenRouter)", provider: "openrouter"}]}};
    const c = runCard(`relayCard(${j(ok)}, {name: "gem-trip"})`);
    assert.match(c.body, /<b>Task:<\/b> add export/);
    assert.match(c.body, /<b>Builds:<\/b> <b>Opus 5.5 \(Claude\)<\/b> - in a new worktree from gem-trip's branch/);
    assert.match(c.body, /<b>Reviews:<\/b> <b>GPT-6.2 Sol \(OpenRouter\)<\/b>/);
    assert.deepEqual(c.buttons.map(b => b[0]), ["relay", "send", "cancel"]);
    const noImpl = runCard(`relayCard(${j({...ok, relay: {...ok.relay, implement: null}})}, {name: "x", model: "claude-sonnet-5-5"})`);
    assert.match(noImpl.body, /<b>Builds:<\/b> <b>claude-sonnet-5-5<\/b>/, "the session's own model");
    const two = runCard(`relayCard(${j({...ok, relay: {...ok.relay, check: "npm test", reviewers: [...ok.relay.reviewers, {model: "g", label: "Gemini 4 Neon (OpenRouter)"}]}})}, {name: "x"})`);
    assert.match(two.body, /GPT-6.2 Sol \(OpenRouter\)<\/b> and <b>Gemini 4 Neon \(OpenRouter\)<\/b> - in parallel; approved only when every one approves/);
    assert.match(two.body, /<b>Check:<\/b> <code>npm test<\/code>/);
    const planned = runCard(`relayCard(${j({...ok, relay: {...ok.relay, plan: {model: "g", label: "GLM 5.4 (OpenRouter)"}}})}, {name: "x"})`);
    assert.match(planned.body, /<b>Plans first:<\/b> <b>GLM 5.4 \(OpenRouter\)<\/b>/);
    const noted = runCard(`relayCard(${j({...ok, relay: {...ok.relay, reviewers: [{...ok.relay.reviewers[0], note: "found 3/3 planted bugs"}]}})}, {name: "x"})`);
    assert.match(noted.body, /GPT-6.2 Sol \(OpenRouter\)<\/b> <span class=sbmute>\(found 3\/3 planted bugs\)<\/span>/);
    const bad = runCard(`relayCard(${j({ok: false, error: "no model called \"gpt-9\"", relay: {...ok.relay, reviewers: ["gpt-9"]}})}, {name: "x"})`);
    assert.match(bad.body, /class=sbwarn>no model called/);
    assert.deepEqual(bad.buttons.map(b => b[0]), ["send", "cancel"], "nothing to start");
  });
});

describe("Constellations from the window", () => {
  const PHRASE = between(SCRIPT, "// Pure: {name, task} a message asks for, or null.", "\nasync function maybeConstellation(");
  const SAID = between(SCRIPT, "// Pure: what the window says once one started.", "\n\nasync function send(");
  const OPTS = between(SCRIPT, "// Pure: the Constellation list's options.", "\nasync function startConstellation(");
  const run = expr => evalJson(cat("const esc = x => String(x).replace(/</g, '&lt;');\n", PHRASE, "\n", SAID, "\n", OPTS,
    "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  it("a message ending 'with constellation NAME' starts that one, its task the rest", () => {
    assert.deepEqual(run(`[
      constellationAsked("add CSV export with constellation build-review"),
      constellationAsked("add CSV export, using the build-test-review constellation."),
      constellationAsked("add CSV export with the new parser"),
      constellationAsked("/compact with constellation x")]`),
      [{name: "build-review", task: "add CSV export"}, {name: "build-test-review", task: "add CSV export,"}, null, null]);
  });
  it("says who started, and where a led one's lead opens", () => {
    assert.equal(run(`constellationStarted({id: "c-1", name: "br", mode: "flow", members: [{name: "coder"}, {name: "reviewer"}]})`),
      "constellation c-1 (br) started: coder, reviewer - its outcome comes back into this session, and its row under Fleet shows each agent's answer");
    assert.match(run(`constellationStarted({id: "c-2", name: "btr", mode: "led", members: []})`), /lead opens in a new terminal tab/);
  });
  it("New session lists a project's constellations, one that does not read disabled", () => {
    const html = run(`constellationOptions([{name: "br", path: "C:/p/br.yaml", description: "build and review", mode: "flow"},
                                            {file: "bad", path: "C:/p/bad.yaml", error: "version 2 is not supported"}])`);
    assert.match(html, /<option value="">None - one session<\/option>/);
    assert.match(html, /<option value="C:\/p\/br.yaml" title="build and review">br<\/option>/);
    assert.match(html, /<option disabled>bad \(does not read: version 2 is not supported\)<\/option>/);
  });
  it("says what the chosen constellation is, and whether it needs a task", () => {
    assert.equal(run(`constellationNote({name: "btr", mode: "led", description: "A lead splits it.", members: ["lead", "coder", "tester"]})`),
      "A lead splits it. (a lead session and 2 agents) - its file sets their models");
    assert.equal(run(`constellationNote({name: "br", mode: "flow", members: ["coder", "reviewer"]})`),
      "fixed steps: coder, reviewer - its file sets their models");
    assert.equal(run(`constellationNote(undefined)`), "");
    assert.match(run(`constellationNote({mode: "flow", members: ["coder"], built_in: true})`), /built in; imperatorium constellation new copies it/);
    assert.match(run(`constellationOptions([{name: "council", path: "council", mode: "flow", built_in: true}])`),
      /<option value="council" title="flow">council \(built in\)<\/option>/);
    // A flow may open with none and wait (2026-12-22).
    assert.match(run(`constellationTaskHint({mode: "flow"})`), /opens and waits for your first message/);
    assert.match(run(`constellationTaskHint({mode: "led"})`), /lead starts and waits/);
    assert.match(run(`constellationTaskHint(undefined)`), /starts idle/);
  });
});