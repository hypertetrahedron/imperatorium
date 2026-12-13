// The Task Map (2026-12-11, user request): a view that shows how
// the sessions, Helpers, Relays and shared evaluators on each task are
// arranged - who started whom, who asked whom - with the card picked in
// detail and a timeline of each card's states.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, CSS, TASKMAP, TASKMAP_CSS, VIEWS, MAP_SCRIPT, ESC, between, renderMap, evalJs, evalJson, j, cat, renderShell, assertIn, assertNotIn, assertLess,
} from "./load.mjs";

const PURE = cat(ESC, "\n", between(SCRIPT, "// -- formatters", "// -- end formatters"), "\n", between(SCRIPT, "const normDir", "\n"), "\n",
  between(TASKMAP, "// -- map: pure", "// -- map: wherever it shows"));

const run = (body) => evalJson(cat(PURE, "\n", body));
const html = (body) => evalJs(cat(PURE, "\n", body));

const NOW = 100000;
// ledger started a reviewer, a test writer and a Relay; billing waits for
// you and asked the shared evaluator; solo works alone.
const DATA = {
  nodes: [
    {id: "S1", kind: "session", name: "ledger", state: "working", session: "S1", started_at: NOW - 2000, cost: 1.2, cwd: "C:\\w\\proj"},
    {id: "S2", kind: "session", name: "billing", state: "needs_you", session: "S2", waiting_minutes: 4, started_at: NOW - 1900},
    {id: "S3", kind: "session", name: "solo", state: "idle", session: "S3", started_at: NOW - 100},
    {id: "h-a", kind: "helper", name: "Helper h-a", state: "complete", parent: "S1", model: "gpt-6.2 sol", access: "read", started_at: NOW - 1500},
    {id: "h-k", kind: "helper", name: "Helper h-k", state: "working", parent: "S1", model: "kimi", access: "write", worktree: "C:\\w\\proj-wt\\h-k", started_at: NOW - 1200, session: "K1"},
    {id: "r-7", kind: "relay", name: "Relay r-7", state: "review", phase: "review", round: 2, rounds: 3, parent: "S1", reviewers: ["gpt", "gemini"],
     check: true, worktree: "C:\\w\\proj-wt\\r-7", started_at: NOW - 1000, task: "export CSV"},
    {id: "h-e", kind: "helper", name: "evaluator", state: "complete", shared: true, fresh: true, parent: "S1",
     forks: [{id: "h-f", request: "q_42", state: "working", from: "billing"}, {id: "h-g", request: "q_37", state: "complete", from: "ledger"}]},
  ],
  requests: [
    {id: "q_42", from: "S2", to: "h-e", state: "running", open: true, text: "review this", created_at: NOW - 100},
    {id: "q_39", from: "S1", to: "S2", state: "completed", open: false, text: "rebase", created_at: NOW - 900},
  ],
  history: {S1: {seen: NOW, runs: [[NOW - 2000, "working"], [NOW - 1500, "needs_you"], [NOW - 1400, "working"]]},
            "h-a": {seen: NOW - 1000, runs: [[NOW - 1500, "working"], [NOW - 1100, "complete"]]}},
  history_s: 7200,
};
const ROWS = [{key: "S1", sid: "S1", state: ["d-busy", "working"], cwd: "C:\\w\\proj", name: "ledger"},
              {key: "S2", sid: "S2", state: ["d-attn", "permission: Bash"], name: "billing"},
              {key: "K1", sid: "K1", state: ["d-attn", "permission: Edit"], name: "h-k's session"}];

describe("TaskMapState", () => {
  it("a session's state is the window's own, with how long it has waited", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[1])}, ["d-attn", "permission: Bash"])))`);
    assert.deepEqual(st, {dot: "d-attn", text: "permission: Bash · 4 min", cat: "needs_you"});
  });
  it("a running Helper at a permission prompt needs you, as a session does", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[4])}, ["d-attn", "permission: Edit"])))`);
    assert.equal(st.cat, "needs_you");
  });
  it("a fresh evaluator says how many of its forks work; idle, it is ready", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[6])}, null)))`);
    assert.deepEqual(st, {dot: "d-busy", text: "1 of 2 forks working", cat: "working"});
    const idle = run(`process.stdout.write(JSON.stringify(mapState(${j({...DATA.nodes[6], forks: []})}, null)))`);
    assert.equal(idle.text, "ready for requests");
  });
  it("a Relay says its round and its step", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[5])}, null)))`);
    assert.equal(st.text, "round 2 of 3 · reviewing");
    assert.equal(st.dot, "d-busy d-review");
  });
});

const MODEL = (opts, open) => `const m = mapModel(${j(DATA)}, ${j(ROWS)}, ${j(opts || {finished: true})}, new Set(${j(open || [])}));`;

describe("TaskMapModel", () => {
  it("a row per session you started, oldest active first; a shared Helper in its starter's row; lone sessions counted", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({tasks: m.tasks.map(t => t.id), kids: m.tasks.map(t => t.kids.map(k => k.id)),
      shared: m.shared.map(n => n.id), orphans: m.orphans.map(n => n.id), counts: m.counts}))`);
    assert.deepEqual(m.tasks, ["S1", "S2"], "ledger is older than billing (billing's request makes it a row)");
    assert.deepEqual(m.kids[0], ["h-e", "h-a", "h-k", "r-7"], "the evaluator ledger started hangs from ledger");
    assert.deepEqual(m.shared, ["h-e"]);
    assert.deepEqual(m.orphans, []);
    assert.deepEqual(m.counts, {tasks: 2, agents: 6, needs: 2, alone: 1});
  });
  it("a Helper whose starter is not on the map goes in the no-starter row", () => {
    const d = {nodes: [{id: "S", kind: "session", name: "s", state: "working", started_at: 1},
      {id: "h-o", kind: "helper", name: "orphan", state: "working", shared: true, parent: "gone"},
      {id: "h-x", kind: "helper", name: "old", state: "complete", parent: "gone"}],
      requests: [{id: "q_1", from: "S", to: "h-o", state: "running", open: true}]};
    const m = run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify({orphans: m.orphans.map(n => n.id), first: lay.bands[0].orphan, col: lay.cards.find(c => c.id === "h-o").col, label: lay.labels[0].text}))`);
    assert.deepEqual(m.orphans, ["h-o"], "a finished Helper with nothing on it is not drawn");
    assert.equal(m.first, true, "the no-starter row comes first");
    assert.equal(m.col, 1, "in column 2, so lines into it still come from the left");
    assert.equal(m.label, "No starter on the map");
  });
  it("finished requests can be left out", () => {
    const m = run(MODEL({finished: false}) + `process.stdout.write(JSON.stringify(m.reqs.map(q => q.id)))`);
    assert.deepEqual(m, ["q_42"]);
  });
  it("Focus fades all but what needs you, what it hangs from and who it waits on", () => {
    const m = run(MODEL({finished: true, focus: true}) + `process.stdout.write(JSON.stringify([...m.by.values()].filter(n => !n.dim).map(n => n.id).sort()))`);
    assert.deepEqual(m, ["K1", "S1", "S2", "h-e", "h-k"].filter(x => x !== "K1"));
  });
  it("more than five children fold into a +N more card until opened", () => {
    const many = {nodes: [{id: "P", kind: "session", name: "p", state: "working"}].concat(
      [1, 2, 3, 4, 5, 6, 7].map(i => ({id: "h-" + i, kind: "helper", name: "h" + i, state: i < 3 ? "complete" : "working", parent: "P", started_at: i}))),
      requests: [{id: "q_1", from: "h-1", to: "P", state: "completed", open: false}]};
    const folded = run(`const m = mapModel(${j(many)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify({vis: m.tasks[0].vis.map(k => k.id), reqs: lay.conns.filter(c => c.q).map(c => [c.q.id, c.a.id])}))`);
    assert.deepEqual(folded.vis, ["h-3", "h-4", "h-5", "h-6", "more:P"], "the ones still working first");
    assert.deepEqual(folded.reqs, [["q_1", "more:P"]], "a request from a folded card is drawn from +N more");
    const opened = run(`const m = mapModel(${j(many)}, [], {}, new Set(["more:P"]));
      process.stdout.write(JSON.stringify(m.tasks[0].vis.length))`);
    assert.equal(opened, 7);
  });
});

describe("TaskMapLayout", () => {
  const LAY = MODEL() + `const lay = mapLayout(m, new Set(["forks:h-e"]));`;
  it("a parent sits level with the middle of its children, one column to their left", () => {
    const p = run(LAY + `const c = id => { const n = lay.cards.find(n => n.id === id); return {x: n.x, y: n.y, h: n.h}; };
      process.stdout.write(JSON.stringify({p: c("S1"), a: c("h-e"), r: c("r-7")}))`);
    assertLess(240 + 72 - 1, p.a.x - p.p.x);
    const mid = (p.a.y + p.a.h / 2 + p.r.y + p.r.h / 2) / 2;
    assert.ok(Math.abs(p.p.y + p.p.h / 2 - mid) < 1, JSON.stringify(p));
  });
  it("no two cards overlap, and no line passes through a card", () => {
    const l = run(LAY + `process.stdout.write(JSON.stringify({cards: lay.cards.concat(lay.net).map(({id, x, y, w, h}) => ({id, x, y, w, h})),
      segs: lay.segs.map(s => [s.a, s.b, s.g])}))`);
    const cs = l.cards;
    for (let i = 0; i < cs.length; i++) for (let k = i + 1; k < cs.length; k++){
      const a = cs[i], b = cs[k];
      assert.ok(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, `${a.id} overlaps ${b.id}`);
    }
    for (const [[x1, y1], [x2, y2], g] of l.segs) for (const c of cs){
      const inX = Math.max(x1, x2) > c.x && Math.min(x1, x2) < c.x + c.w, inY = Math.max(y1, y2) > c.y && Math.min(y1, y2) < c.y + c.h;
      assert.ok(!(inX && inY), `${g} passes through ${c.id}`);
    }
  });
  it("a started line per child, a request arrow per request, the forks under their evaluator", () => {
    const l = run(LAY + `process.stdout.write(JSON.stringify({heads: lay.segs.filter(s => s.head).map(s => s.st), reqs: lay.conns.filter(c => c.q).map(c => [c.q.id, c.type]),
      forks: lay.extras.map(x => x.kind)}))`);
    assert.equal(l.heads.filter(s => s.startsWith("start")).length, 4, "ledger started four");
    assert.deepEqual(l.reqs, [["q_42", "gut"], ["q_39", "loop"]], "billing (column 1) to the evaluator (column 2) runs up the gap between them; ledger to billing (both column 1) loops through a gap between rows");
    assert.deepEqual(l.forks, ["forks", "fork", "fork"]);
  });
  it("every line leaves its initiator on the right and enters its responder on the left", () => {
    const l = run(LAY + `process.stdout.write(JSON.stringify(lay.conns.map(c => {
      const mine = lay.segs.filter(s => s.c === c), first = mine[0], last = mine.filter(s => s.head);
      return {from: c.a.x + c.a.w, x0: first.a[0], ends: last.map(s => s.b[0]), to: (c.kids || [c.b]).map(k => k.x)};
    })))`);
    for (const c of l){
      assert.equal(c.x0, c.from, "out of the right side");
      assert.deepEqual(c.ends.slice().sort(), c.to.slice().sort(), "into the left side");
    }
  });
  it("a line that goes backwards runs through a gap between rows, and a crossing is bridged", () => {
    const l = run(LAY + `const c = lay.conns.find(c => c.q && c.q.id === "q_39"), mine = lay.segs.filter(s => s.c === c);
      process.stdout.write(JSON.stringify({ys: mine.map(s => s.a[1]), bands: lay.bands.map(b => [b.y, b.y + b.h]), crossings: lay.crossings,
        bridged: lay.segs.reduce((n, s) => n + (s.bridges || []).length, 0), d: lay.segs.filter(s => (s.bridges || []).length).map(mapSegPath)}))`);
    const run3 = l.ys[2];
    assert.ok(l.bands.every(([t, b]) => run3 < t || run3 > b), "its run along the row gap is between bands: " + JSON.stringify(l));
    assert.equal(l.bridged, l.crossings);
    for (const d of l.d) assertIn(" A 6 6 0 ", d);
  });
});

describe("TaskMapOverlaps", () => {
  it("cards on two lines of work that change one file overlap; cards on one line do not", () => {
    const got = run(`const nodes = [{id: "a", name: "A", worktree: "C:\\\\w\\\\wt\\\\a"}, {id: "b", name: "B", worktree: "C:/w/wt/b"},
        {id: "c", name: "C", cwd: "C:\\\\w\\\\proj"}, {id: "d", name: "D", cwd: "c:/w/proj/"}];
      const proj = {lines: [{path: "C:/w/proj"}, {path: "C:/w/wt/a"}, {path: "C:/w/wt/b"}],
        overlaps: [{path: "src/csv.rs", in: [{line: 1}, {line: 2}]}, {path: "README.md", in: [{line: 0}, {line: 2}]}]};
      mapOverlaps(nodes, [proj]);
      process.stdout.write(JSON.stringify(nodes.map(n => [n.id, n.overlap.map(o => o.with + ":" + o.files.join(","))])))`);
    assert.deepEqual(got, [["a", ["B:src/csv.rs"]], ["b", ["A:src/csv.rs", "C:README.md", "D:README.md"]], ["c", ["B:README.md"]], ["d", ["B:README.md"]]]);
  });
  it("the card and its details say it", () => {
    const h = html(`const n = {id: "a", kind: "helper", name: "A", st: {dot: "d-busy", text: "working", cat: "working"}, x: 0, y: 0, w: 240, h: 86,
      overlap: [{id: "b", with: "B", files: ["x.rs", "y.rs"]}]};
      process.stdout.write(mapCardHtml(n, null) + "|" + mapDetailHtml(n, {by: new Map(), reqs: []}, () => "14:02"))`);
    assertIn("2 files overlap B", h);
    assertIn("A merge will conflict", h);
  });
});

describe("TaskMapHtml", () => {
  it("names are escaped, cards are buttons, the picked one is marked", () => {
    const h = html(MODEL() + `m.tasks[0].name = "<img src=x>"; const lay = mapLayout(m);
      process.stdout.write(mapHtml(m, lay, "S1", () => "14:02"))`);
    assertNotIn("<img src=x>", h);
    assertIn("&lt;img src=x&gt;", h);
    assertIn('<button class="mcard c-working on" data-mapnode="S1"', h);
    assertIn('class="req open', h);
    assertIn('class="mnetport', h);
    assertNotIn("Shared Helpers", h);
  });
  it("with nothing to draw it says why, and how many work alone", () => {
    const h = html(`const m = mapModel({nodes: [{id: "S", kind: "session", name: "s", state: "idle"}], requests: []}, [], {}, new Set());
      process.stdout.write(mapHtml(m, mapLayout(m), null, () => ""))`);
    assertIn("No task has more than one agent", h);
    assertIn("1 session is working on its own", h);
  });
  it("the details offer what can be done to the card, and its requests", () => {
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(m.by.get("S2"), m, () => "14:02"))`);
    assertIn('data-mapact="open"', h);
    assertIn('data-mapact="stop_turn"', h);
    assertIn('data-mapact="end"', h);
    assertIn("sent to h-e", h.replace(/<[^>]+>/g, ""));
    assertIn("q_39", h);
    const relay = html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("r-7"), m, () => ""))`);
    assertIn('data-mapact="relay_stop"', relay);
    assertNotIn('data-mapact="compact"', relay);
  });
});

describe("TaskMapTimeline", () => {
  it("a bar per run of a state, from the first state seen to now, an axis under them", () => {
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapTimeHtml(lay, ${j(DATA)}, ${NOW}, t => "T" + t))`);
    assertIn('class="tl-working" style="left:0.00%', h);
    assertIn('class="tl-needs_you"', h);
    assertIn('class="tl-complete"', h);
    assertIn("tlaxis", h);
    assertLess(h.indexOf(">ledger<"), h.indexOf(">Helper h-a<"));
  });
});

describe("TaskMapInTheWindow", () => {
  // 2026-12-12 (user request): the Map left the session list for a Map
  // Button beside the Matrix Button; it shows where the chat goes, and Pop
  // out moves it to a window of its own (/map).
  it("the Map Button sits beside the Matrix Button, the view beside Fleet's, its script after the window script", () => {
    const page = renderShell();
    assertNotIn("id=maprow", page);
    assertLess(page.indexOf("id=matrixbtn"), page.indexOf("id=mapbtn"));
    assertLess(page.indexOf("id=mapbtn"), page.indexOf("id=sidemenu"));
    assertIn('aria-label="Map"', page);
    assertIn("<div id=mapview hidden></div>", page);
    assertIn("data-mapopt=focus", TASKMAP);
    assertIn('$("#mapview").innerHTML = mapFrameHtml();', VIEWS);
    assertLess(page.indexOf("function setView("), page.indexOf("function openSysView("));
    assertLess(page.indexOf("function mapFrameHtml("), page.indexOf("function openSysView("));
  });
  it("setView leaves the Map for a session and Fleet leaves it too", () => {
    assertIn('if (v === "matrix" || v === "map") openSysView(v); else leaveSysView();', SCRIPT);
    assertIn('if (typeof leaveSysView === "function") leaveSysView();', SCRIPT);
    assertIn("open = key(s) === selected && view === \"session\"", SCRIPT);
    assertIn('mapHost.shown = () => view === "map";', VIEWS);
  });
  it("a session that starts while the Map or the Chat Matrix shows does not pull the window off it", () => {
    assertIn('if (view === "map" || view === "matrix"){', between(SCRIPT, "function catchStarted(", "\n}\n"));
  });
  it("the Map Button turns amber while something on the Map needs you", () => {
    assertIn('$("#mapbtn").classList.toggle("attn", !!mapNeeds);', VIEWS);
    assertIn("button.tiny.icon.attn{color:var(--warn);border-color:var(--warn)}", CSS);
  });
  it("pops out to /map, which draws the same map and opens a card's conversation in the main window", () => {
    const page = renderMap();
    assertIn("<title>Map</title>", page);
    assertIn("<body class=mappage><div id=mapview></div>", page);
    // End asks first there too.
    assertIn("<div id=spawnbox class=popup hidden>", page);
    new Function(MAP_SCRIPT);
    for (const needle of ['const mapPop = poppedOut("map");', "mapHost.shown = () => true;",
                          "mapHost.openSession = k => mapPop.open(k);", '$("#mapdock").onclick = () => mapPop.dock();',
                          'get("/api/sessions")']) {
      assertIn(needle, MAP_SCRIPT);
    }
    assertIn('map: {el: "#mapview", btn: "#mapbtn", url: "/map"', VIEWS);
  });
  it("End and Stop Relay are outlined, not filled red under red words", () => {
    assertIn(".mbtns button.danger{background:transparent;color:var(--fail);", TASKMAP_CSS);
  });
  it("hides the prompt box while it shows", () => {
    assertIn("#app.sys #headctl,#app.sys #ask", CSS);
  });
});
