// A flow constellation in the session list and where the chat goes
// (conview.js, 2026-12-22): opened, then prompted, as a session is; each
// agent's answer under the run's task; a finished agent's conversation read.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, between, evalJson, cat, j, renderShell, assertIn, mapRun, mapModelJs, NOW } from "./load.mjs";

const PURE = between(SCRIPT, "// How long a finished flow keeps its row.", "\nfunction drawConRows(){");
const STUBS = "const esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/\"/g, '&quot;');\n" +
  "const renderText = t => '<p>' + esc(t) + '</p>';\nconst SPEAKER = {you: 'you'};\n";
const run = expr => evalJson(cat(STUBS, PURE, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

const FLOW = {id: "c-1a2b3c", name: "council", mode: "flow", state: "waiting", started_at: 1000,
  members: {first: {label: "Opus 5.5"}, second: {label: "Sonnet 5.5"}, chair: {label: "Opus 5.5"}}};

describe("Constellation rows", () => {
  it("lists flows waiting, running or over within six hours, newest run first; never a led one or one closed", () => {
    const now = 100000;
    const list = [
      {...FLOW, id: "c-aaaaaa", state: "waiting", started_at: now - 50},
      {...FLOW, id: "c-bbbbbb", state: "running", run_started_at: now - 10},
      {...FLOW, id: "c-cccccc", state: "done", ended_at: now - 7 * 3600},
      {...FLOW, id: "c-dddddd", state: "done", ended_at: now - 3600},
      {...FLOW, id: "c-eeeeee", state: "running", mode: "led"},
      {...FLOW, id: "c-ffffff", state: "done", ended_at: now - 60, dismissed: true},
    ];
    assert.deepEqual(run(`conRows(${j(list)}, ${now}).map(c => c.id)`), ["c-bbbbbb", "c-aaaaaa", "c-dddddd"]);
  });
  it("says where it stands: waiting for its task asks for you; running names who works", () => {
    assert.deepEqual(run(`conStateOf(${j(FLOW)})`), {dot: "d-ready", text: "waiting for its task", attn: true});
    const busy = {...FLOW, state: "running", members: {first: {state: "running"}, second: {state: "done"}, chair: {}}};
    assert.equal(run(`conStateOf(${j(busy)}).text`), "first working");
    assert.equal(run(`conStateOf(${j({...FLOW, state: "approved"})}).dot`), "d-comp");
    const row = run(`conRowHtml(${j(FLOW)}, true)`);
    assertIn('class="conrow on attn"', row);
    assertIn("no task yet", row);
  });
});

describe("Constellation view", () => {
  it("one waiting says so and names its agents", () => {
    const h = run(`conLogHtml(${j(FLOW)})`);
    assertIn("is waiting for its task", h);
    assertIn("first (Opus 5.5), second (Sonnet 5.5), chair (Opus 5.5)", h);
  });
  it("each run is your turn, then each agent's answer - the last open - then how it ended", () => {
    const c = {...FLOW, state: "running", task: "and the cache?", members: {...FLOW.members, first: {label: "Opus 5.5", session: "s-first", state: "running"}},
      runs: [{task: "why does it miss?", state: "done", steps: [
        {kind: "parallel", member: "first", answer: "it is cold", state: "done"},
        {kind: "parallel", member: "second", answer: "a stale key", state: "done"},
        {kind: "step", member: "chair", answer: "both: **merge**", state: "done"}]}],
      steps: [{kind: "parallel", member: "first", answer: "warm it", state: "done"}]};
    const h = run(`conLogHtml(${j(c)})`);
    assert.ok(h.indexOf("why does it miss?") < h.indexOf("it is cold") && h.indexOf("both: **merge**") < h.indexOf("and the cache?"), "in order");
    assertIn("you · run 1", h);
    assertIn("run 1: done", h);
    assert.equal((h.match(/<details class="turn constep" open>/g) || []).length, 2, "the last answer of each run is open");
    assertIn('data-conread="s-first"', h);
    assertIn("first working", h.slice(h.lastIndexOf("conline")), "the run under way says who works");
  });
  it("a review and a check say how they went", () => {
    assert.equal(run(`conStepWords({kind: "review", round: 2, approved: false})`), "review (round 2): asked for changes");
    assert.equal(run(`conStepWords({kind: "check", round: 1, ok: true})`), "the check (round 1) passed");
  });
  it("its bar stops a running one, closes one that is over, and opens a finished agent's conversation", () => {
    const over = run(`conBarHtml(${j({...FLOW, state: "done", members: {first: {label: "Opus", session: "s1", state: "done"}, chair: {}}})})`);
    assertIn('data-conact=dismiss', over);
    assertIn('data-conread="s1"', over);
    assertIn('title="Opus 5.5 - not started yet"', run(`conBarHtml(${j(FLOW)})`));
    assertIn("data-conact=stop", run(`conBarHtml(${j({...FLOW, state: "running"})})`));
    assertIn("data-conact=resume", run(`conReadBarHtml({sid: "s1", back: "c-1"})`));
  });
});

describe("Constellation view in the window", () => {
  it("has its rows under Fleet and its pane where the chat goes; the prompt box gives it its task", () => {
    const html = renderShell();
    assert.ok(html.indexOf("id=fleetrow") < html.indexOf("<div id=conrows>") && html.indexOf("<div id=conrows>") < html.indexOf("<div id=sessions>"));
    assertIn("<div id=conview hidden><div id=conbar></div><div id=conlog></div></div>", html);
    assertIn('if (view === "constellation"){ if (mode !== "background") conSend(); return; }', SCRIPT);
    assertIn('post("/api/constellation/task", {id, task: text})', SCRIPT);
    assertIn("#app.conv #queue,", CSS, "Queue and the other ways to send do not apply");
  });
});

describe("Constellations on the Map", () => {
  // A flow's agents hang from its card (the dispatcher says so in `parent`);
  // one not started yet stands as a card too, and all show while it does.
  const DATA = {now: NOW, requests: [], nodes: [
    {id: "S1", kind: "session", name: "ledger", state: "working", session: "S1", started_at: NOW - 100},
    {id: "c-1", kind: "constellation", name: "council", state: "working", raw_state: "running", parent: "S1", working: ["first"], members: [], started_at: NOW - 50},
    {id: "h-1", kind: "helper", name: "first", member: "first", constellation: "c-1", state: "working", parent: "c-1", session: "HS1", started_at: NOW - 40},
    {id: "c-1:chair", kind: "helper", name: "chair", member: "chair", constellation: "c-1", pending: true, state: "waiting", parent: "c-1", started_at: NOW - 50},
    {id: "h-2", kind: "helper", name: "second", member: "second", constellation: "c-1", state: "complete", parent: "c-1", session: "HS2", started_at: NOW - 40, ended_at: NOW - 30},
  ]};
  it("each agent is a card under the flow's card, the waiting ones shown with it", () => {
    const got = mapRun(mapModelJs(DATA) + `process.stdout.write(JSON.stringify([
      m.by.get("c-1").vis.map(k => k.id), m.by.get("c-1:chair").st.text, m.by.get("c-1:chair").active, mapKindWord(m.by.get("h-1"))]))`);
    assert.deepEqual(got[0], ["c-1:chair", "h-1", "h-2"]);
    assert.equal(got[1], "not started yet");
    assert.equal(got[2], true);
    assert.equal(got[3], "MEMBER");
  });
  it("a finished agent with no row opens its conversation read; the flow's card opens its view", () => {
    const got = mapRun(mapModelJs(DATA) + `process.stdout.write(JSON.stringify([mapOpens(m.by.get("h-2")), mapOpens(m.by.get("c-1")), mapOpens(m.by.get("c-1:chair"))]))`);
    assert.deepEqual(got, ["read", "constellation", ""]);
    const det = mapRun(mapModelJs(DATA) + `process.stdout.write(JSON.stringify(mapDetailHtml(m.by.get("h-2"), m, () => "")))`);
    assertIn('data-mapact="read"', det);
  });
});
