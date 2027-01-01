// The Task Map: state, model, layout, HTML, timeline, the Network area, what is active, and started-by-command.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, CSS, TASKMAP, TASKMAP_CSS, VIEWS, MAP_SCRIPT, between, renderMap, j, cat, renderShell,
  assertIn, assertNotIn, assertLess, mapRun as run, mapHtml as html, mapModelJs, NOW,
} from "./load.mjs";

// ledger started a reviewer, a test writer and a Relay; billing waits for
// you and asked the shared evaluator; solo is idle. The reviewer finished
// 18 minutes ago, so it is not active (60 s by default).
const DATA = {
  now: NOW,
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

const MODEL = (opts, open) => mapModelJs(DATA, ROWS, opts, open);

// ledger started a Helper and reached build01 over ssh (open now) and
// github.com (an hour's git push, named only); the Helper reached an
// address; solo, on its own, reached the web; everyone talks to Claude.
const NET_DATA = {
  now: NOW,
  nodes: [
    {id: "S1", kind: "session", name: "ledger", state: "working", session: "S1", started_at: NOW - 2000},
    {id: "h-a", kind: "helper", name: "Helper h-a", state: "working", parent: "S1", started_at: NOW - 1500, session: "HA"},
    {id: "S3", kind: "session", name: "solo", state: "idle", session: "S3", started_at: NOW - 100},
    {id: "S4", kind: "session", name: "quiet", state: "idle", session: "S4", started_at: NOW - 50},
    {id: "h-e", kind: "helper", name: "evaluator", state: "complete", shared: true, parent: "S1"},
  ],
  requests: [],
  network: {
    resources: [
      {id: "net:build01", kind: "resource", group: "ssh", name: "build01", ports: [22], addrs: ["10.0.0.5"], live: true, last: NOW, nodes: 1, exe: ["ssh"]},
      {id: "net:github.com", kind: "resource", group: "git", name: "github.com", ports: [22], addrs: [], live: false, last: NOW - 1200, nodes: 1, exe: []},
      {id: "net:docs.example", kind: "resource", group: "web", name: "docs.example", ports: [], addrs: [], live: false, last: NOW - 30, nodes: 1, exe: []},
      {id: "net:ip:93.184.216.34", kind: "resource", group: "address", name: "93.184.216.34", ports: [443], addrs: ["93.184.216.34"], live: true, last: NOW, nodes: 1, exe: ["python"]},
      {id: "net:claude", kind: "resource", group: "claude", name: "Claude Code", ports: [443], addrs: ["160.79.104.10"], live: true, last: NOW, nodes: 2, exe: ["claude"]},
    ],
    links: [
      {from: "S1", to: "net:build01", live: true, last: NOW, via: ["ssh", "ssh connection"], confirmed: true, ports: [22]},
      {from: "S1", to: "net:github.com", live: false, last: NOW - 1200, via: ["git push"], confirmed: false, ports: [22]},
      {from: "S1", to: "net:claude", live: true, last: NOW, via: ["claude connection"], confirmed: true, ports: [443]},
      {from: "h-a", to: "net:ip:93.184.216.34", live: true, last: NOW, via: ["python connection"], confirmed: true, ports: [443]},
      {from: "S3", to: "net:docs.example", live: false, last: NOW - 30, via: ["WebFetch"], confirmed: false, ports: []},
      {from: "S3", to: "net:claude", live: true, last: NOW, via: ["claude connection"], confirmed: true, ports: [443]},
      {from: "gone", to: "net:build01", live: false, last: NOW - 100, via: ["ssh"], confirmed: false, ports: []},
    ],
  },
};

const NET_MODEL = (opts) => mapModelJs(NET_DATA, [], opts);

const CMD_DATA = {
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

const CMD_ROWS = [{key: "dev/P1", sid: "P1", state: ["d-ready", "idle"], name: "imp-net-probe"}];

const CMD_MODEL = (opts, open) => mapModelJs(CMD_DATA, CMD_ROWS, opts, open);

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
  it("a flow constellation says who is working; its card lists its agents and stops as one", () => {
    const c = {id: "c-1a2b3c", kind: "constellation", name: "build-review", task: "export CSV", state: "working", raw_state: "running",
               working: ["coder"], members: [{name: "coder", model: "Opus", access: "write"}, {name: "reviewer", model: "Haiku", access: "read"}],
               steps: [{kind: "step", member: "coder"}], parent: "S1", cost: 0.4, started_at: NOW - 50};
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(c)}, null)))`);
    assert.equal(st.text, "coder working");
    const done = run(`process.stdout.write(JSON.stringify(mapState(${j({...c, state: "complete", raw_state: "approved", working: []})}, null)))`);
    assert.equal(done.text, "approved");
    const data = {...DATA, nodes: DATA.nodes.concat([c])};
    const card = html(mapModelJs(data, ROWS) + `const n = m.by.get("c-1a2b3c"); n.st = mapState(n, null); n.x = 0; n.y = 0; n.w = 200; n.h = mapCardH(n); process.stdout.write(mapCardHtml(n, null, false))`);
    assertIn("CONSTELLATION", card);
    assertIn('<span class="cur">coder</span>', card);
    const det = html(mapModelJs(data, ROWS) + `process.stdout.write(mapDetailHtml(m.by.get("c-1a2b3c"), m, () => ""))`);
    assertIn('data-mapact="constellation_stop"', det);
    assertIn("coder (Opus, write)", det);
  });
  it("a led constellation's members and lead say so", () => {
    const member = run(`process.stdout.write(JSON.stringify([mapKindWord(${j({kind: "helper", constellation: "c-1", member: "coder"})}), mapKindWord(${j({kind: "session", constellation: "c-1"})})]))`);
    assert.deepEqual(member, ["MEMBER", "LEAD"]);
  });
  it("a Relay says its round and its step", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[5])}, null)))`);
    assert.equal(st.text, "round 2 of 3 · reviewing");
    assert.equal(st.dot, "d-busy d-review");
  });
});

describe("TaskMapModel", () => {
  it("a row per active session you started, oldest first; a shared Helper in its starter's row; the inactive counted", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({tasks: m.tasks.map(t => t.id), kids: m.tasks.map(t => t.kids.map(k => k.id)),
      vis: m.tasks[0].vis.map(k => k.id), shared: m.shared.map(n => n.id), orphans: m.orphans.map(n => n.id), idle: m.idleRoots.map(n => n.id), counts: m.counts}))`);
    assert.deepEqual(m.tasks, ["S1", "S2"], "ledger is older than billing");
    assert.deepEqual(m.kids[0], ["h-e", "h-a", "h-k", "r-7"], "the evaluator ledger started hangs from ledger");
    assert.deepEqual(m.vis, ["h-e", "h-k", "r-7", "idle:S1"], "the reviewer, done 18 min ago, folds into +1 inactive");
    assert.deepEqual(m.shared, ["h-e"]);
    assert.deepEqual(m.orphans, []);
    assert.deepEqual(m.idle, ["S3"], "solo is idle: not a row");
    assert.deepEqual(m.counts, {tasks: 2, agents: 6, needs: 2, idle: 1});
  });
  it("a Helper whose starter is not on the map goes in the no-starter row", () => {
    const d = {nodes: [{id: "S", kind: "session", name: "s", state: "working", started_at: 1},
      {id: "h-o", kind: "helper", name: "orphan", state: "working", shared: true, parent: "gone"},
      {id: "h-x", kind: "helper", name: "old", state: "complete", parent: "gone"}],
      requests: [{id: "q_1", from: "S", to: "h-o", state: "running", open: true}]};
    const m = run(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify({orphans: m.orphans.map(n => n.id), first: lay.bands[0].orphan, col: lay.cards.find(c => c.id === "h-o").col, label: lay.labels[0].text}))`);
    assert.deepEqual(m.orphans, ["h-o"], "a finished Helper with nothing on it is not drawn");
    assert.equal(m.first, true, "the no-starter row comes first");
    assert.equal(m.col, 1, "in column 2, so lines into it still come from the left");
    assert.equal(m.label, "No starter on the map");
  });
  it("a request shows while open or ended within the window; Show inactive shows the hour's", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify(m.reqs.map(q => q.id)))`);
    assert.deepEqual(m, ["q_42"], "q_39 ended 15 min ago");
    const all = run(MODEL({inactive: true}) + `process.stdout.write(JSON.stringify(m.reqs.map(q => q.id)))`);
    assert.deepEqual(all, ["q_42", "q_39"]);
    const d = JSON.parse(JSON.stringify(DATA));
    d.requests[1].ended_at = NOW - 20;
    const just = run(mapModelJs(d, ROWS) + `process.stdout.write(JSON.stringify(m.reqs.map(q => q.id)))`);
    assert.deepEqual(just, ["q_42", "q_39"], "ended 20 s ago: still shown");
  });
  it("Focus fades all but what needs you, what it hangs from and who it waits on", () => {
    const m = run(MODEL({finished: true, focus: true}) + `process.stdout.write(JSON.stringify([...m.by.values()].filter(n => !n.dim).map(n => n.id).sort()))`);
    assert.deepEqual(m, ["K1", "S1", "S2", "h-e", "h-k"].filter(x => x !== "K1"));
  });
  it("more than five children fold into a +N more card until opened", () => {
    const many = {now: NOW, nodes: [{id: "P", kind: "session", name: "p", state: "working"}].concat(
      [1, 2, 3, 4, 5, 6, 7].map(i => ({id: "h-" + i, kind: "helper", name: "h" + i, state: i < 3 ? "complete" : "working", parent: "P", started_at: i}))),
      requests: [{id: "q_1", from: "h-1", to: "P", state: "completed", open: false}]};
    const folded = run(`const m = mapModel(${j(many)}, [], {inactive: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify({vis: m.tasks[0].vis.map(k => k.id), reqs: lay.conns.filter(c => c.q).map(c => [c.q.id, c.a.id])}))`);
    assert.deepEqual(folded.vis, ["h-3", "h-4", "h-5", "h-6", "more:P"], "the ones still working first");
    assert.deepEqual(folded.reqs, [["q_1", "more:P"]], "a request from a folded card is drawn from +N more");
    const opened = run(`const m = mapModel(${j(many)}, [], {inactive: true}, new Set(["more:P"]));
      process.stdout.write(JSON.stringify(m.tasks[0].vis.length))`);
    assert.equal(opened, 7);
  });
});

describe("TaskMapLayout", () => {
  // Everything shown, as Show inactive does: the routing's own cases.
  const LAY = MODEL({inactive: true}) + `const lay = mapLayout(m, new Set(["forks:h-e"]));`;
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
  it("with nothing to draw it says why, and how many are inactive", () => {
    const h = html(`const m = mapModel({now: ${NOW}, nodes: [{id: "S", kind: "session", name: "s", state: "idle"}], requests: []}, [], {}, new Set());
      process.stdout.write(mapHtml(m, mapLayout(m), null, () => ""))`);
    assertIn("Nothing has been active in the last 60 s", h);
    assertIn("1 inactive: <b>Show inactive</b> shows them", h);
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

describe("TaskMapTimeline", () => {
  it("a bar per run of a state, from the first state seen to now, an axis under them", () => {
    const h = html(MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapTimeHtml(lay, ${j(DATA)}, ${NOW}, t => "T" + t))`);
    assertIn('class="tl-working" style="left:0.00%', h);
    assertIn('class="tl-needs_you"', h);
    assertIn('class="tl-complete"', h);
    assertIn("tlaxis", h);
    assertLess(h.indexOf(">ledger<"), h.indexOf(">Helper h-a<"));
    assertNotIn("tlkey", h, "no legend (2026-12-15, user feedback)");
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
    // No new session someone else started pulls the window anywhere (2027-01-01).
    const body = between(SCRIPT, "function catchStarted(", "\n}\n");
    assertNotIn("pick(", body);
    assertNotIn("select(", body);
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
    for (const needle of ['const mapPop = poppedOut("map", id => mapPick(id));', "mapHost.shown = () => true;",
                          "mapHost.openSession = k => mapPop.open(k);", "mapHost.openTask = (k, id) => mapPop.open(k, id);", '$("#mapview").innerHTML = mapFrameHtml();',
                          'get("/api/sessions")']) {
      assertIn(needle, MAP_SCRIPT);
    }
    assertIn('map: {el: "#mapview", btn: "#mapbtn", url: "/map"', VIEWS);
    assertNotIn("mapdock", MAP_SCRIPT, "no Back to main window (2026-12-15, user request)");
    assertNotIn("dock(){", MAP_SCRIPT);
  });
  it("End and Stop Relay are outlined, not filled red under red words", () => {
    assertIn(".mbtns button.danger{background:transparent;color:var(--fail);", TASKMAP_CSS);
  });
  it("hides the prompt box while it shows", () => {
    assertIn("#app.sys #headctl,#app.sys #ask", CSS);
  });
});

describe("TaskMapNetworkModel", () => {
  it("the hosts the cards on the map reach, Claude Code's own traffic left out; a session that reached one lately is a row", () => {
    const m = run(NET_MODEL() + `process.stdout.write(JSON.stringify({res: m.net.resources.map(r => [r.id, r.active]), links: m.net.links.map(l => l.from + ">" + l.to),
      tasks: m.tasks.map(n => n.id), counts: m.counts}))`);
    assert.deepEqual(m.res, [["net:build01", true], ["net:github.com", false], ["net:docs.example", true], ["net:ip:93.184.216.34", true]],
      "github.com, 20 min ago, stays for its row's +N more");
    assert.ok(!m.links.some(l => l.endsWith("net:claude")), JSON.stringify(m.links));
    assert.ok(!m.links.some(l => l.startsWith("gone>")), "a link from no card on the map is left out");
    assert.deepEqual(m.tasks, ["S1", "S3"], "solo reached the web 30 s ago: it is a row; quiet is not");
    assert.deepEqual(m.counts, {tasks: 2, agents: 4, needs: 0, idle: 1}, "the idle evaluator is folded under ledger, quiet counted");
  });
  it("Claude Code traffic shows it; Network off hides the hosts", () => {
    const withClaude = run(NET_MODEL({claude: true}) + `process.stdout.write(JSON.stringify(m.net.resources.map(r => [r.id, r.count])))`);
    assert.deepEqual(withClaude.find(r => r[0] === "net:claude"), ["net:claude", 2]);
    const off = run(NET_MODEL({network: false}) + `process.stdout.write(JSON.stringify({res: m.net.resources.length, tasks: m.tasks.map(n => n.id)}))`);
    assert.deepEqual(off, {res: 0, tasks: ["S1"]});
  });
});

describe("TaskMapNetworkLayout", () => {
  it("each row's hosts are pills at its end; what no card of the row used lately folds into +N more", () => {
    const l = run(NET_MODEL() + `const lay = mapLayout(m); process.stdout.write(JSON.stringify({pills: lay.net.map(r => [r.id, r.x, r.y, r.also, r.count]),
      rows: lay.bands.map(b => [b.y, b.y + b.h]), right: Math.max(...lay.cards.map(c => c.x + c.w))}))`);
    assert.deepEqual(l.pills.map(p => p[0]), ["net:build01", "net:ip:93.184.216.34", "hostmore:S1", "net:docs.example"]);
    assert.equal(l.pills[2][4], 1, "github.com");
    for (const p of l.pills) assertLess(l.right, p[1]);
    const rowOf = y => l.rows.findIndex(([t, b]) => y > t && y < b);
    assert.deepEqual(l.pills.map(p => rowOf(p[2])), [0, 0, 0, 1], "ledger's row has three, solo's one");
    const all = run(NET_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(JSON.stringify(lay.net.map(r => [r.id, r.idle])))`);
    assert.deepEqual(all.slice(0, 3), [["net:build01", false], ["net:github.com", true], ["net:ip:93.184.216.34", false]], "Show inactive: all of them, the inactive faded");
  });
  it("a row's addresses go newest first, by when it first reached each; other kinds keep their order", () => {
    // 2026-12-15 (user request): sorted by address they told nothing.
    const d = JSON.parse(JSON.stringify(NET_DATA));
    d.network.resources.splice(4, 0,
      {id: "net:ip:1.1.1.1", kind: "resource", group: "address", name: "1.1.1.1", ports: [443], addrs: ["1.1.1.1"], live: false, last: NOW - 60, nodes: 1, exe: []},
      {id: "net:ip:8.8.8.8", kind: "resource", group: "address", name: "8.8.8.8", ports: [443], addrs: ["8.8.8.8"], live: false, last: NOW - 600, nodes: 1, exe: []});
    d.network.links.find(l => l.to === "net:ip:93.184.216.34").first = NOW - 900;
    d.network.links.push({from: "S1", to: "net:ip:1.1.1.1", live: false, first: NOW - 2000, last: NOW - 60, via: ["curl connection"], confirmed: true, ports: [443]},
                         {from: "h-a", to: "net:ip:8.8.8.8", live: false, first: NOW - 600, last: NOW - 600, via: ["curl connection"], confirmed: true, ports: [443]});
    const l = run(`const m = mapModel(${j(d)}, [], {inactive: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.map(r => r.id)))`);
    assert.deepEqual(l.slice(0, 5), ["net:build01", "net:github.com", "net:ip:8.8.8.8", "net:ip:93.184.216.34", "net:ip:1.1.1.1"]);
  });
  it("a host reached from two rows says so", () => {
    const d = JSON.parse(JSON.stringify(NET_DATA));
    d.network.links.push({from: "S3", to: "net:build01", live: false, last: NOW - 5, via: ["ssh"], confirmed: false, ports: []});
    const l = run(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.filter(r => r.id === "net:build01").map(r => r.also)))`);
    assert.deepEqual(l, [1, 1]);
    const h = html(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn("in 2 rows", h);
  });
  it("each row's copy of a host shows its own cards' use: open in one row, not open in another (2026-12-23)", () => {
    // User request: a host open in one row pulsed in every row it was in,
    // though every card in the others was idle.
    const d = JSON.parse(JSON.stringify(NET_DATA));
    d.network.links.push({from: "S3", to: "net:build01", live: false, last: NOW - 5, via: ["ssh"], confirmed: false, ports: []});
    const l = run(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.filter(r => r.id === "net:build01").map(r => [r.ri, r.live, r.last])))`);
    assert.deepEqual(l.map(x => x.slice(1)), [[true, NOW], [false, NOW - 5]], "ledger's row has it open; solo's used it 5 s ago");
    const h = html(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    const pills = h.match(/<button class="mcard mnet g-ssh[^"]*"[\s\S]*?<\/button>/g) || [];
    assert.equal(pills.length, 2);
    assertIn("live", pills[0].split('"')[1]);
    assertIn('class="dot d-busy"', pills[0]);
    assertNotIn("live", pills[1].split('"')[1]);
    assertNotIn("d-busy", pills[1]);
    assertIn("just now · in 2 rows", pills[1]);
  });
});

describe("TaskMapActiveWindow", () => {
  // 2026-12-19 (user design): one window, map.active_seconds (60 by
  // default; /api/map gives it as active_s), for cards, hosts and pills.
  const ids = (d, opts) => run(`const m = mapModel(${j(d)}, [], ${j(opts || {})}, new Set());
    process.stdout.write(JSON.stringify({act: m.net.resources.filter(r => r.active).map(r => r.id), tasks: m.tasks.map(n => n.id), s: m.activeS}))`);
  it("a host is active while open or reached within the window", () => {
    const got = ids(NET_DATA);
    assert.deepEqual(got.act, ["net:build01", "net:docs.example", "net:ip:93.184.216.34"], "github.com, 20 min ago, is not");
    assert.equal(got.s, 60);
    const tight = ids(Object.assign({}, NET_DATA, {active_s: 25}));
    assert.deepEqual(tight.act, ["net:build01", "net:ip:93.184.216.34"], "docs.example, 30 s ago, is out at 25 s");
    assert.deepEqual(tight.tasks, ["S1"], "solo used nothing lately: not a row");
  });
  it("Network is on or off; what was stored before, Active and Last hour, is on", () => {
    const got = run(`process.stdout.write(JSON.stringify([true, "active", "hour", undefined, "on", false, "off"].map(v => mapNetMode(v))))`);
    assert.deepEqual(got, ["on", "on", "on", "on", "on", "off", "off"]);
    assert.deepEqual(ids(NET_DATA, {network: "off"}).act, []);
    assertNotIn("mapNetWords", TASKMAP);
  });
});

describe("TaskMapHostFold", () => {
  // 2026-12-15 (user request): a row past MAP_MAX_HOSTS (8) shows 7 and a
  // "+N more" pill; open, all and a pill to fold them again.
  const many = () => {
    const d = JSON.parse(JSON.stringify(NET_DATA));
    for (let i = 0; i < 10; i++){
      const id = "net:ip:10.1.0." + i;
      d.network.resources.splice(4, 0, {id, kind: "resource", group: "address", name: "10.1.0." + i, ports: [443], addrs: [], live: false, last: NOW - i, nodes: 1, exe: []});
      d.network.links.push({from: "S1", to: id, live: false, first: NOW - 2000 + i, last: NOW - i, via: ["curl connection"], confirmed: true, ports: [443]});
    }
    return d;
  };
  const pills = (d, open) => run(`const m = mapModel(${j(d)}, [], {}, new Set()); const lay = mapLayout(m, new Set(${j(open || [])}));
    process.stdout.write(JSON.stringify(lay.net.map(r => r.group === "more" ? ["more", r.count, r.open, r.row] : r.id)))`);
  it("folds past eight, keeping what is open now and the latest reached, with what is not active", () => {
    const got = pills(many());
    const row0 = got.slice(0, got.findIndex(p => Array.isArray(p)) + 1);
    assert.equal(row0.length, 8, JSON.stringify(got));
    assert.deepEqual(row0[7], ["more", 6, false, "S1"], "five of the twelve active, and github.com");
    assert.ok(row0.includes("net:build01") && row0.includes("net:ip:93.184.216.34"), "open now: kept");
    assert.ok(row0.includes("net:ip:10.1.0.0") && !row0.includes("net:ip:10.1.0.9"), "latest kept, oldest folded");
    assert.ok(got.includes("net:docs.example"), "solo's row is not folded");
  });
  it("opened, the row shows them all and a pill to fold them", () => {
    const got = pills(many(), ["hosts:S1"]);
    const more = got.find(p => Array.isArray(p));
    assert.deepEqual(more, ["more", 0, true, "S1"]);
    assert.equal(got.filter(p => typeof p === "string" && p.startsWith("net:ip:10.1.0.")).length, 10);
  });
  it("the pill is a button that names the count, escaped like the rest", () => {
    const h = html(`const m = mapModel(${j(many())}, [], {}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('data-maphosts="S1"', h);
    assertIn("+6 more hosts", h);
  });
});

describe("TaskMapNetworkHtml", () => {
  it("the pills are drawn; names are escaped; picking a host lights up who reached it", () => {
    const h = html(NET_MODEL({inactive: true}) + `m.net.resources[2].name = "<b>x</b>"; const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, "net:build01", () => "14:02"))`);
    assertIn('data-mapnode="net:build01"', h);
    assertIn("open now", h);
    assertIn("20 min ago", h);
    assertNotIn("<b>x</b>", h);
    assertIn("&lt;b&gt;x&lt;/b&gt;", h);
    assertIn('class="mcard mnet g-ssh live on"', h);
    assertIn('data-mapnode="S1"', h);
    assert.ok(/class="mcard c-[a-z_]+ far" data-mapnode="h-a"/.test(h), "the Helper that reached no build01 is faded");
    assert.ok(!/class="[^"]*far[^"]*" data-mapnode="S1"/.test(h), "ledger reached it: not faded");
  });
  it("a card says how many hosts it reaches, and a dot marks where each of its lines leaves", () => {
    const h = html(NET_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => "") + "@" + lay.conns.length)`);
    const [page, n] = h.split("@");
    assertIn("2 hosts", page);
    assertIn("1 host", page);
    assert.equal((page.match(/class="mnetport/g) || []).length, Number(n));
  });
  it("a resource's details say who reached it and how it is known", () => {
    const h = html(NET_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === "net:github.com"), m, () => "14:02"))`);
    assertIn("Reached by", h);
    assertIn("ledger", h);
    assertIn("git push · named only, no connection seen", h);
    const addr = html(NET_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === "net:ip:93.184.216.34"), m, () => ""))`);
    assertIn("no tool call named", addr);
    assertIn("python", addr);
    assertNotIn("data-mapact", addr);
  });
  it("a card's details list the hosts it reaches", () => {
    const h = html(NET_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("S1"), m, () => "14:02"))`);
    assertIn(">Network<", h);
    assertLess(h.indexOf("build01"), h.indexOf("github.com"));
    assertIn("ssh, ssh connection", h);
    const none = html(NET_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("h-e"), m, () => ""))`);
    assertNotIn(">Network<", none);
  });
});

describe("TaskMapInactiveFold", () => {
  // 2026-12-19 (user design): what is not active folds under what started
  // it, whole rows into a count in the Map Bar; map.inactive "hide" leaves
  // them off. Idle shared Helpers fold as anything else does.
  const VIS = `process.stdout.write(JSON.stringify(m.tasks[0].vis.map(k => k.kind === "more" ? [k.id, k.count, !!k.open] : k.id)))`;
  it("the inactive children fold into +N inactive under their starter; opened, they show, faded", () => {
    assert.deepEqual(run(CMD_MODEL() + VIS), ["h-busy", "dev/P2", ["idle:S1", 3, false]],
      "the idle evaluator, the one asked a while ago and the finished probe");
    const opened = run(CMD_MODEL({}, ["idle:S1"]) + VIS);
    assert.deepEqual(opened, ["h-idle", "h-busy", "h-asked", "dev/P1", "dev/P2", ["idle:S1", 3, true]]);
    const h = html(CMD_MODEL({}, ["idle:S1"]) + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="mcard c-idle idle" data-mapnode="h-idle"', h);
    assertIn('data-mapidle="S1" aria-expanded=true', h);
    assertIn("Fold 3 inactive", h);
    assertIn("+3 inactive", html(CMD_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`));
  });
  it("Show inactive shows everything; hide leaves the inactive off and counts nothing", () => {
    assert.deepEqual(run(CMD_MODEL({inactive: true}) + VIS), ["h-idle", "h-busy", "h-asked", "dev/P1", "dev/P2"]);
    const hide = mapModelJs(Object.assign({}, CMD_DATA, {inactive: "hide"}), CMD_ROWS);
    assert.deepEqual(run(hide + VIS), ["h-busy", "dev/P2"]);
    assert.deepEqual(run(hide + `process.stdout.write(JSON.stringify(m.shown.map(n => n.id)))`), ["S1", "h-busy", "dev/P2"]);
  });
  it("whole rows not active are a count in the Map Bar that shows them", () => {
    const d = JSON.parse(JSON.stringify(CMD_DATA));
    d.nodes.push({id: "S9", kind: "session", name: "old", state: "idle", session: "S9", started_at: NOW - 5000});
    const foot = html(mapModelJs(d, CMD_ROWS) + `process.stdout.write(mapFootHtml(m))`);
    assertIn("data-mapopt=inactive", foot);
    assertIn("1 inactive session<", foot);
    assert.equal(html(mapModelJs(d, CMD_ROWS, {inactive: true}) + `process.stdout.write(mapFootHtml(m))`), "");
    assert.equal(html(mapModelJs(Object.assign(d, {inactive: "hide"}), CMD_ROWS) + `process.stdout.write(mapFootHtml(m))`), "");
  });
});

describe("TaskMapActive", () => {
  const hist = (runs, seen) => ({seen: seen == null ? NOW : seen, runs});
  it("a history's last active moment: the end of its last active run", () => {
    const got = run(`process.stdout.write(JSON.stringify([
      mapActiveAt(${j(hist([[NOW - 300, "working"], [NOW - 200, "idle"], [NOW - 100, "needs_you"], [NOW - 40, "complete"]]))}),
      mapActiveAt(${j(hist([[NOW - 300, "idle"], [NOW - 100, "review"]], NOW - 5))}),
      mapActiveAt(${j(hist([[NOW - 300, "idle"]]))}), mapActiveAt(undefined)]))`);
    assert.deepEqual(got, [NOW - 40, NOW - 5, null, null]);
  });
  const one = (node, extra) => Object.assign({now: NOW, requests: []}, extra, {nodes: [Object.assign({id: "S", kind: "session", name: "s", session: "S", started_at: 1}, node)]});
  const state = (d, opts) => run(mapModelJs(d, [], opts) + `const n = m.by.get("S"); process.stdout.write(JSON.stringify([m.tasks.length, n.active, n.quiet]))`);
  it("a card is active while busy, or within the window by its history; quieter once it is not busy", () => {
    assert.deepEqual(state(one({state: "working"})), [1, true, false]);
    assert.deepEqual(state(one({state: "idle"}, {history: {S: hist([[NOW - 500, "working"], [NOW - 30, "idle"]])}})), [1, true, true]);
    assert.deepEqual(state(one({state: "idle"}, {history: {S: hist([[NOW - 500, "working"], [NOW - 90, "idle"]])}})), [0, false, false]);
    assert.deepEqual(state(one({state: "idle"}, {active_s: 120, history: {S: hist([[NOW - 500, "working"], [NOW - 90, "idle"]])}})), [1, true, true]);
  });
  it("what needs you is always active, however long it has waited", () => {
    assert.deepEqual(state(one({state: "needs_you", waiting_minutes: 90})), [1, true, false]);
  });
  it("a parent is active while anything it started is, so none is left without its starter", () => {
    const d = one({state: "idle"});
    d.nodes.push({id: "h-1", kind: "helper", name: "h", state: "working", parent: "S"},
                 {id: "h-2", kind: "helper", name: "g", state: "complete", parent: "h-1"});
    d.nodes.push({id: "P", kind: "session", name: "p", state: "idle", session: "P", started_at: 2},
                 {id: "h-3", kind: "helper", name: "k", state: "working", parent: "h-4"},
                 {id: "h-4", kind: "helper", name: "mid", state: "complete", parent: "P"});
    const got = run(mapModelJs(d) + `process.stdout.write(JSON.stringify([m.tasks.map(t => t.id), m.by.get("P").quiet, m.by.get("h-4").active, m.by.get("h-2").active]))`);
    assert.deepEqual(got, [["S", "P"], true, true, false], "a grandchild at work keeps its parent and grandparent on the map");
  });
  it("a scheduled job is active until it fires; a repeating one stays active", () => {
    const sched = it => state(one({state: "idle", scheduled: [Object.assign({id: "w1", source: "ScheduleWakeup"}, it)]}));
    assert.deepEqual(sched({fires_at: NOW + 600}), [1, true, true]);
    assert.deepEqual(sched({fires_at: NOW - 10}), [0, false, false], "fired: no longer active");
    assert.deepEqual(sched({fires_at: NOW - 10, recurring: true, cron: "*/5 * * * *"}), [1, true, true]);
  });
  it("a running shell and an MCP server called lately are active; a watch is not", () => {
    assert.deepEqual(state(one({state: "idle", shells: [{id: "b", label: "npm run dev", started: NOW - 3000}]})), [1, true, true]);
    assert.deepEqual(state(one({state: "idle", watches: ["https://claude.ai/artifact/q"]})), [0, false, false]);
    assert.deepEqual(state(one({state: "idle", mcp: ["docs"]})), [0, false, false]);
    assert.deepEqual(state(one({state: "idle", mcp: ["docs"], mcp_last: {docs: NOW - 20}})), [1, true, true]);
    assert.deepEqual(state(one({state: "idle", mcp: ["docs"], mcp_last: {docs: NOW - 900}, mcp_open: ["docs"]})), [1, true, true]);
  });
  it("an open request makes both its ends active", () => {
    const d = one({state: "idle"});
    d.nodes.push({id: "T", kind: "session", name: "t", state: "idle", session: "T", started_at: 2});
    d.requests = [{id: "q", from: "S", to: "T", state: "queued", open: true}];
    assert.deepEqual(run(mapModelJs(d) + `process.stdout.write(JSON.stringify(m.tasks.map(t => t.id)))`), ["S", "T"]);
  });
  it("the card picked stays on the map", () => {
    assert.deepEqual(state(one({state: "idle"}), {pin: "S"}), [1, true, true]);
  });
  it("the timeline has the cards on the map and no others, and the details say when a card was last active", () => {
    // 2026-12-20 (user request): a session on the map is on the timeline;
    // one folded away or left off is not.
    const tl = (opts, open) => html(MODEL(opts, open) + `const lay = mapLayout(m); process.stdout.write(mapTimeHtml(lay, ${j(DATA)}, ${NOW}, t => ""))`);
    assertIn(">ledger<", tl());
    assertNotIn(">Helper h-a<", tl(), "folded into +N inactive");
    assertIn(">Helper h-a<", tl({inactive: true}), "Show inactive draws it");
    assertIn(">Helper h-a<", tl({}, ["idle:S1"]), "its +N inactive card opened");
    const names = h => [...h.matchAll(/class=tlname[^>]*>([^<]*)</g)].map(x => x[1]);
    const cards = run(MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(JSON.stringify(lay.cards.filter(n => n.kind !== "more" && ${j(DATA)}.history[n.id]).map(n => n.kind === "relay" ? n.id : n.name)))`);
    assert.deepEqual(names(tl({inactive: true})), cards, "in the map's order");
    const text = h => h.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
    assertIn("Active 18 min ago", text(html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("h-a"), m, () => ""))`)));
    assertIn("Active now", text(html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("S1"), m, () => ""))`)));
  });
});

describe("TaskMapResourceLines", () => {
  // 2026-12-19 (user design): a line from each card to every resource it is
  // actively using; none to what it is not.
  const LAY = NET_MODEL() + `const lay = mapLayout(m);`;
  it("a line per card to each pill it uses lately, entering the pill on its left", () => {
    const l = run(LAY + `process.stdout.write(JSON.stringify({conns: lay.conns.filter(c => c.kids && c.id.startsWith("res:")).map(c => [c.id, c.type, c.kids.map(k => k.id)]),
      ends: lay.segs.filter(s => s.head && s.st.startsWith("res")).map(s => [s.g, s.b[0]]), pills: lay.net.map(p => [p.id, p.x])}))`);
    assert.deepEqual(l.conns, [["res:S1", "rloop", ["net:build01"]], ["res:h-a", "rdirect", ["net:ip:93.184.216.34"]], ["res:S3", "rdirect", ["net:docs.example"]]],
      "ledger's line goes round its Helper; none runs to github.com, folded away");
    const x = new Map(l.pills);
    for (const [g, end] of l.ends) assert.equal(end, x.get(g.split(">")[1]), g);
  });
  it("no two cards or pills overlap, and no line passes through one", () => {
    for (const body of [LAY, NET_MODEL({inactive: true}) + `const lay = mapLayout(m);`, mapModelJs(WORK_DATA) + `const lay = mapLayout(m);`]){
      const l = run(body + `process.stdout.write(JSON.stringify({cards: lay.cards.concat(lay.net).map(({id, x, y, w, h}) => ({id, x, y, w, h})),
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
    }
  });
  it("a host folded into +N more is reached through that pill", () => {
    const d = JSON.parse(JSON.stringify(NET_DATA));
    for (let i = 0; i < 10; i++){
      const id = "net:ip:10.2.0." + i;
      d.network.resources.push({id, kind: "resource", group: "address", name: "10.2.0." + i, ports: [], addrs: [], live: false, last: NOW - i, nodes: 1, exe: []});
      d.network.links.push({from: "S1", to: id, live: false, last: NOW - i, via: ["curl connection"], confirmed: true, ports: []});
    }
    const l = run(mapModelJs(d) + `const lay = mapLayout(m); process.stdout.write(JSON.stringify(lay.conns.find(c => c.id === "res:S1").kids.map(k => k.id)))`);
    assert.ok(l.includes("hostmore:S1"), JSON.stringify(l));
  });
  it("drawn thin, green while open; picking a card or a pill lights up the lines between them", () => {
    const h = html(LAY + `process.stdout.write(mapHtml(m, lay, "net:build01", () => ""))`);
    assertIn('<path class="res live" d="', h);
    assertIn('marker-end="url(#mk-res)"', h);
    const joined = run(LAY + `const j = mapJoined(m, lay, "net:build01"); process.stdout.write(JSON.stringify([[...j.cards].sort(), [...j.lines].sort()]))`);
    assert.deepEqual(joined, [["S1", "net:build01"], ["res:S1", "rp:S1>net:build01"]]);
    const card = run(LAY + `const j = mapJoined(m, lay, "h-a"); process.stdout.write(JSON.stringify([...j.lines].sort()))`);
    assert.ok(card.includes("rp:h-a>net:ip:93.184.216.34"), JSON.stringify(card));
    assertIn(".medges path.res{", TASKMAP_CSS);
  });
});

describe("TaskMapStartedByCommand", () => {
  it("the sessions a command started hang from the session that ran it", () => {
    const m = run(CMD_MODEL() + `process.stdout.write(JSON.stringify({tasks: m.tasks.map(t => t.id), kids: m.tasks[0].kids.map(k => k.id), idle: m.idleRoots.length}))`);
    assert.deepEqual(m.tasks, ["S1"]);
    assert.deepEqual(m.kids, ["h-idle", "h-busy", "h-asked", "dev/P1", "dev/P2"], "the shared Helpers it started hang from it too");
    assert.equal(m.idle, 0, "not rows of their own"); 
  });
  it("on a dash-dot line, fainter when matched by name and time only", () => {
    const h = html(CMD_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="start cmd"', h);
    assertIn('class="start cmd probable"', h);
  });
  it("its details say who started it and how", () => {
    const h = html(CMD_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("dev/P1"), m, () => "14:02"))`).replace(/<[^>]+>/g, " ");
    assertIn("Started by", h);
    assertIn("imperatorium-56, 14:02 (by a command)", h);
    assertNotIn("Forked from", h);
    const p = html(CMD_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("dev/P2"), m, () => "14:02"))`);
    assertIn("probably, by a command", p);
  });
  it("a finished session is finished whatever its row says, and faded", () => {
    const st = run(CMD_MODEL() + `process.stdout.write(JSON.stringify(m.by.get("dev/P1").st))`);
    assert.equal(st.cat, "finished");
    const h = html(CMD_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="mcard c-finished idle" data-mapnode="dev/P1"', h);
  });
});

// 2026-12-18 (user request): the tile's task list moved to the Map - a
// session's subagents as a card, its shells, monitors, artifact watches and
// MCP servers as pills before its hosts, its processes and hook errors on
// its card, a proposed request as a line to confirm.
const WORK_DATA = {
  now: NOW,
  nodes: [
    {id: "S1", kind: "session", name: "ledger", state: "working", session: "S1", started_at: NOW - 2000,
     agents: [{id: "a1", label: "explore the parser", started: NOW - 120}], agents_n: 1,
     idle_agents: [{id: "w1", label: "reviewer"}], idle_agents_n: 1,
     shells: [{id: "b1", label: "npm run dev", started: NOW - 600}], shells_n: 1,
     monitors: [{id: "m1", label: "watch the log", started: NOW - 60}], monitors_n: 1,
     watches: ["https://claude.ai/artifact/abc123"], mcp: ["imperatorium", "docs"], processes: 3, hook_errors: 2},
    {id: "S2", kind: "session", name: "billing", state: "idle", session: "S2", started_at: NOW - 1900, mcp: ["imperatorium"]},
    {id: "S3", kind: "session", name: "solo", state: "idle", session: "S3", started_at: NOW - 100,
     agents: [{id: "x1", label: "one", started: NOW - 30}, {id: "x2", label: "two", started: NOW - 20}], agents_n: 2},
    {id: "S4", kind: "session", name: "gone", state: "finished", session: "S4", started_at: NOW - 50, mcp: ["imperatorium"],
     agents: [{id: "z1", label: "left"}], agents_n: 1},
  ],
  requests: [{id: "q_5", from: "S1", to: "S2", state: "proposed", open: true, proposal: "act_9", text: "rebase please", created_at: NOW - 10}],
};
const WORK_MODEL = (opts) => mapModelJs(WORK_DATA, [], opts);

describe("TaskMapSessionWork", () => {
  it("each subagent and teammate is a card of its own beside its session, named for itself", () => {
    // 2026-12-22 (user request): one card each, not one for them all.
    const card = id => `m.by.get(${j(id)}) && [m.by.get(${j(id)}).name, m.by.get(${j(id)}).up.id, m.by.get(${j(id)}).st.text, m.by.get(${j(id)}).total]`;
    const got = run(WORK_MODEL() + `process.stdout.write(JSON.stringify([${card("agents:S1:a1")}, ${card("agents:S1:w1")},
      ${card("agents:S3:x1")}, ${card("agents:S3:x2")}, !!m.by.get("agents:S4:z1"), m.tasks.map(t => t.id)]))`);
    assert.deepEqual(got[0], ["explore the parser", "S1", "working", 1]);
    assert.deepEqual(got[1], ["reviewer", "S1", "waiting for a message", 1]);
    assert.deepEqual([got[2][0], got[3][0]], ["one", "two"]);
    assert.equal(got[4], false, "a finished session has none");
    assert.ok(got[5].includes("S3"), "subagents put a session on the map: " + JSON.stringify(got[5]));
    const one = run(mapModelJs({nodes: [{id: "S", kind: "session", name: "s", state: "idle", session: "S", idle_agents: [{id: "w", label: "tester"}], idle_agents_n: 1}], requests: []}) +
      `const a = m.by.get("agents:S:w"); process.stdout.write(JSON.stringify([a.name, a.st.text, a.st.cat, mapKindWord(a)]))`);
    assert.deepEqual(one, ["tester", "waiting for a message", "idle", "TEAMMATE"]);
    // Past the ones the dispatcher lists, one card counts the rest.
    const many = run(mapModelJs({nodes: [{id: "S", kind: "session", name: "s", state: "working", session: "S",
      agents: [{id: "a", label: "first", started: NOW - 5}], agents_n: 25}], requests: []}) +
      `process.stdout.write(JSON.stringify([m.by.get("agents:S:more").name, m.by.get("agents:S:more").st.text, mapOpens(m.by.get("agents:S:a")), mapOpens(m.by.get("agents:S:more"))]))`);
    assert.deepEqual(many, ["24 more", "working", "task", ""]);
  });

  it("its shells, monitors, watches and MCP servers are pills before its hosts, never counted as hosts; the inactive fold", () => {
    const got = run(WORK_MODEL({inactive: true}) + `const lay = mapLayout(m);
      process.stdout.write(JSON.stringify([lay.net.filter(r => r.group !== "more").map(r => r.id), m.by.get("S1").hosts]))`);
    const [ids, hosts] = got;
    assert.deepEqual(ids.filter(i => i.includes(":S1")), ["shell:S1:b1", "monitor:S1:m1", "watch:S1:https://claude.ai/artifact/abc123", "mcpsrv:S1"]);
    assert.equal(hosts, 0);
    const act = run(WORK_MODEL() + `const lay = mapLayout(m); process.stdout.write(JSON.stringify(lay.net.map(r => r.group === "more" ? r.row + ":" + r.count : r.id)))`);
    assert.deepEqual(act.filter(i => i.includes("S1")), ["shell:S1:b1", "monitor:S1:m1", "S1:2"], "the watch and the servers, never called, fold");
    const h = html(WORK_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn(">+2 more<", h);
  });

  it("MCP servers never called do not put a session on the map; a shell does", () => {
    const solo = (extra) => run(mapModelJs({now: NOW, nodes: [Object.assign({id: "S", kind: "session", name: "s", state: "idle", session: "S"}, extra)], requests: []}) +
      `process.stdout.write(JSON.stringify(m.tasks.map(t => t.id)))`);
    assert.deepEqual(solo({mcp: ["a", "b"]}), []);
    assert.deepEqual(solo({shells: [{id: "b", label: "x"}]}), ["S"]);
    assert.deepEqual(solo({watches: ["https://claude.ai/artifact/q"]}), []);
  });

  it("the MCP pill says what it is calling or when it last called, and its details each server's", () => {
    const d = {now: NOW, requests: [], nodes: [{id: "S", kind: "session", name: "s", state: "working", session: "S", mcp: ["docs", "imperatorium"],
      mcp_last: {docs: NOW - 120}, mcp_open: ["imperatorium"]}]};
    const h = html(mapModelJs(d) + `const lay = mapLayout(m); const p = lay.net.find(r => r.id === "mcpsrv:S");
      process.stdout.write(mapNetCardHtml(p, null, ${NOW}) + "|" + mapNetDetailHtml(m.net.by.get("mcpsrv:S"), m, () => ""))`);
    assertIn("calling imperatorium", h);
    assertIn("called 2 min ago", h);
    assertIn("answering a call", h);
  });

  it("the card says its processes and its hook errors; the subagents card says what they do", () => {
    const h = html(WORK_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn("3 processes", h);
    assertIn("2 hook errors since its hooks last ran cleanly", h);
    assertIn('<span class="mk k-agent">SUBAGENT</span> <b>explore the parser</b>', h);
    assertIn('<span class="mk k-agent">TEAMMATE</span> <b>reviewer</b>', h);
    assertIn('data-mapnode="shell:S1:b1"', h);
    assertIn('<span class=mk>SHELL</span> <b>npm run dev</b>', h);
    assertIn('<span class=mk>WATCH</span> <b>abc123</b>', h);
    assertIn('<span class=mk>MCP</span> <b>2 servers</b>', h);
  });

  it("a pill's details open it in the session, as the tile's row did", () => {
    const det = id => html(WORK_MODEL({inactive: true}) + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === ${j(id)}), m, () => "14:02"))`);
    const sh = det("shell:S1:b1");
    assertIn('data-mapshow="b1" data-mapsess="S1"', sh);
    assertIn("Show output", sh);
    assertIn("ledger", sh);
    const w = det("watch:S1:https://claude.ai/artifact/abc123");
    assertIn('data-mapurl="https://claude.ai/artifact/abc123"', w);
    const mcp = det("mcpsrv:S1");
    assertIn("imperatorium", mcp);
    assertIn('data-mapshow="mcp" data-mapsess="S1"', mcp);
    const ag = html(WORK_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("agents:S1:a1"), m, () => ""))`);
    assertIn('data-mapshow="a1" data-mapsess="S1"', ag);
    assertNotIn("data-mapact", ag);
    const mate = html(WORK_MODEL({inactive: true}) + `process.stdout.write(mapDetailHtml(m.by.get("agents:S1:w1"), m, () => ""))`);
    assertIn("waiting for a message", mate);
  });

  it("the session's details: hook errors, then what it has going, and its hosts apart", () => {
    const h = html(WORK_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("S1"), m, () => ""))`);
    assertIn("2 hook errors since its hooks last ran cleanly", h);
    assertIn(">Has going<", h);
    assertIn("npm run dev", h);
    assertNotIn(">Network<", h);
  });

  it("a proposed request is a line to confirm; either card's details send it or decline it", () => {
    const h = html(WORK_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="req proposed', h);
    assertIn("to confirm: click either card", h);
    const d = html(WORK_MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("S2"), m, () => ""))`);
    assertIn('data-mapprop="confirm" data-mapid="act_9"', d);
    assertIn('data-mapprop="decline" data-mapid="act_9"', d);
    assertIn(">to confirm<", d);
    assertIn(".medges path.req.proposed{", TASKMAP_CSS);
  });

  it("the window opens a picked task in place of the chat, and shows a card on the Map", () => {
    assertIn("mapHost.openTask = (k, id) => showTaskOf(k, id);", VIEWS);
    assertIn("if (!(taskView && taskView.k === k && taskView.id === id)) openTask(id);", VIEWS);
    assertIn("if (m.task && sessions.some(x => key(x) === m.select)) showTaskOf(m.select, m.task);", VIEWS);
    assertIn("pops.map.channel.postMessage({pick: id})", VIEWS);
    assertIn('post("/api/fleet/action", {op, id})', TASKMAP);
    assertIn('if ((el = t.closest("[data-mapof]"))) return showOnMap(el.dataset.mapof);', SCRIPT);
    assertIn('if (t.closest("[data-tasks-map]")){ const c = current(); if (c) showOnMap(mapIdOf(c)); return; }', SCRIPT);
    new Function(SCRIPT + TASKMAP + VIEWS);
  });
  it("a constellation whose member waits for a permission says which one needs you", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState({kind: "constellation", state: "needs_you", working: ["coder"], asking: ["coder"]}, null)))`);
    assert.equal(st.cat, "needs_you");
    assert.equal(st.text, "coder needs you to allow a tool");
  });
});
