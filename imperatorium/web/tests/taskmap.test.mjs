// The Task Map: state, model, layout, HTML, timeline, the Network area, idle shared Helpers and started-by-command.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, CSS, TASKMAP, TASKMAP_CSS, VIEWS, MAP_SCRIPT, between, renderMap, j, cat, renderShell,
  assertIn, assertNotIn, assertLess, mapRun as run, mapHtml as html, mapModelJs, NOW,
} from "./load.mjs";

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
  it("a Relay says its round and its step", () => {
    const st = run(`process.stdout.write(JSON.stringify(mapState(${j(DATA.nodes[5])}, null)))`);
    assert.equal(st.text, "round 2 of 3 · reviewing");
    assert.equal(st.dot, "d-busy d-review");
  });
});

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
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapTimeHtml(lay, ${j(DATA)}, ${NOW}, t => "T" + t))`);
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
                          "mapHost.openSession = k => mapPop.open(k);", '$("#mapview").innerHTML = mapFrameHtml();',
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
  it("the hosts the cards on the map reach, Claude Code's own traffic left out; a lone session that reached one is a row", () => {
    const m = run(NET_MODEL() + `process.stdout.write(JSON.stringify({res: m.net.resources.map(r => r.id), links: m.net.links.map(l => l.from + ">" + l.to),
      tasks: m.tasks.map(n => n.id), counts: m.counts}))`);
    assert.deepEqual(m.res, ["net:build01", "net:github.com", "net:docs.example", "net:ip:93.184.216.34"]);
    assert.ok(!m.links.some(l => l.endsWith("net:claude")), JSON.stringify(m.links));
    assert.ok(!m.links.some(l => l.startsWith("gone>")), "a link from no card on the map is left out");
    assert.deepEqual(m.tasks, ["S1", "S3"], "solo reached the web: it is a row; quiet is not");
    assert.deepEqual(m.counts, {tasks: 2, agents: 3, needs: 0, alone: 1}, "the idle evaluator is folded");
  });
  it("Claude Code traffic shows it; Network off hides the hosts", () => {
    const withClaude = run(NET_MODEL({claude: true}) + `process.stdout.write(JSON.stringify(m.net.resources.map(r => [r.id, r.count])))`);
    assert.deepEqual(withClaude.find(r => r[0] === "net:claude"), ["net:claude", 2]);
    const off = run(NET_MODEL({network: false}) + `process.stdout.write(JSON.stringify({res: m.net.resources.length, tasks: m.tasks.map(n => n.id)}))`);
    assert.deepEqual(off, {res: 0, tasks: ["S1"]});
  });
});

describe("TaskMapNetworkLayout", () => {
  it("each row's hosts are pills at its end, repeated in every row that reached them, with no lines", () => {
    const l = run(NET_MODEL() + `const lay = mapLayout(m); process.stdout.write(JSON.stringify({pills: lay.net.map(r => [r.id, r.x, r.y, r.also]),
      rows: lay.bands.map(b => [b.y, b.y + b.h]), right: Math.max(...lay.cards.map(c => c.x + c.w)), netSegs: lay.segs.filter(s => String(s.g).startsWith("net:")).length}))`);
    assert.deepEqual(l.pills.map(p => p[0]), ["net:build01", "net:github.com", "net:ip:93.184.216.34", "net:docs.example"]);
    for (const p of l.pills) assertLess(l.right, p[1]);
    const rowOf = y => l.rows.findIndex(([t, b]) => y > t && y < b);
    assert.deepEqual(l.pills.map(p => rowOf(p[2])), [0, 0, 0, 1], "ledger's row has three, solo's one");
    assert.equal(l.netSegs, 0);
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
    const l = run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.map(r => r.id)))`);
    assert.deepEqual(l.slice(0, 5), ["net:build01", "net:github.com", "net:ip:8.8.8.8", "net:ip:93.184.216.34", "net:ip:1.1.1.1"]);
  });
  it("a host reached from two rows says so", () => {
    const d = JSON.parse(JSON.stringify(NET_DATA));
    d.network.links.push({from: "S3", to: "net:build01", live: false, last: NOW - 5, via: ["ssh"], confirmed: false, ports: []});
    const l = run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.filter(r => r.id === "net:build01").map(r => r.also)))`);
    assert.deepEqual(l, [1, 1]);
    const h = html(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn("in 2 rows", h);
  });
});

describe("TaskMapActiveNetwork", () => {
  // 2026-12-15 (user request): Network cycles Active (the last
  // map.active_network_seconds, 30 by default), Last hour, Off.
  const ids = (d, opts) => run(`const m = mapModel(${j(d)}, [], ${j(Object.assign({finished: true}, opts))}, new Set());
    process.stdout.write(JSON.stringify({res: m.net.resources.map(r => r.id), tasks: m.tasks.map(n => n.id), mode: m.net.mode, s: m.net.activeS}))`);
  it("Active keeps what is open now or was reached within the window", () => {
    const got = ids(NET_DATA, {network: "active"});
    assert.deepEqual(got.res, ["net:build01", "net:docs.example", "net:ip:93.184.216.34"], "github.com, 20 min ago, is left out");
    assert.deepEqual([got.mode, got.s], ["active", 30]);
    const d = Object.assign({}, NET_DATA, {network_active_s: 25});
    const tight = ids(d, {network: "active"});
    assert.deepEqual(tight.res, ["net:build01", "net:ip:93.184.216.34"], "docs.example, 30 s ago, is out at 25 s");
    assert.deepEqual(tight.tasks, ["S1"], "solo reached nothing lately: not a row");
  });
  it("Last hour, the old on, and no say all show the hour; off and the old off none", () => {
    const hour = ["net:build01", "net:github.com", "net:docs.example", "net:ip:93.184.216.34"];
    for (const v of ["hour", true, undefined]) assert.deepEqual(ids(NET_DATA, {network: v}).res, hour, String(v));
    for (const v of ["off", false]) assert.deepEqual(ids(NET_DATA, {network: v}).res, [], String(v));
  });
  it("the button says the mode and what a click does; a stored on starts at Active", () => {
    const got = run(`process.stdout.write(JSON.stringify([mapNetWords("active", 30).label, mapNetWords("hour", 30).label, mapNetWords("off", 30).label,
      mapNetWords("active", 45).tip, mapNetMode(true, "active"), mapNetMode(false, "active"), mapNetMode("bogus", "active"), mapNetMode("hour", "active")]))`);
    assert.deepEqual(got.slice(0, 3), ["Network: last 30 s", "Network: last hour", "Network: off"]);
    assertIn("last 45 s", got[3]);
    assert.deepEqual(got.slice(4), ["active", "off", "active", "hour"]);
  });
});

describe("TaskMapHostFold", () => {
  // 2026-12-15 (user request): a row past MAP_MAX_HOSTS (8) shows 7 and a
  // "+N more" pill; open, all and a pill to fold them again.
  const many = () => {
    const d = JSON.parse(JSON.stringify(NET_DATA));
    for (let i = 0; i < 10; i++){
      const id = "net:ip:10.1.0." + i;
      d.network.resources.splice(4, 0, {id, kind: "resource", group: "address", name: "10.1.0." + i, ports: [443], addrs: [], live: false, last: NOW - 100 * (i + 1), nodes: 1, exe: []});
      d.network.links.push({from: "S1", to: id, live: false, first: NOW - 2000 + i, last: NOW - 100 * (i + 1), via: ["curl connection"], confirmed: true, ports: [443]});
    }
    return d;
  };
  const pills = (d, open) => run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m, new Set(${j(open || [])}));
    process.stdout.write(JSON.stringify(lay.net.map(r => r.group === "more" ? ["more", r.count, r.open, r.row] : r.id)))`);
  it("folds past eight, keeping what is open now and the latest reached", () => {
    const got = pills(many());
    const row0 = got.slice(0, got.findIndex(p => Array.isArray(p)) + 1);
    assert.equal(row0.length, 8, JSON.stringify(got));
    assert.deepEqual(row0[7], ["more", 6, false, "S1"]);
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
    const h = html(`const m = mapModel(${j(many())}, [], {finished: true}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('data-maphosts="S1"', h);
    assertIn("+6 more hosts", h);
  });
});

describe("TaskMapNetworkHtml", () => {
  it("the pills are drawn; names are escaped; picking a host lights up who reached it", () => {
    const h = html(NET_MODEL() + `m.net.resources[2].name = "<b>x</b>"; const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, "net:build01", () => "14:02"))`);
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
    const h = html(NET_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === "net:github.com"), m, () => "14:02"))`);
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

describe("TaskMapIdleSharedHelpers", () => {
  it("an idle shared Helper folds; a working one or one with a request stays", () => {
    const m = run(CMD_MODEL() + `process.stdout.write(JSON.stringify({shared: m.shared.map(n => n.id), idle: m.idleShared, open: m.idleOpen}))`);
    assert.deepEqual(m, {shared: ["h-busy", "h-asked"], idle: 1, open: false});
    const fin = run(CMD_MODEL({finished: false}) + `process.stdout.write(JSON.stringify(m.shared.map(n => n.id)))`);
    assert.deepEqual(fin, ["h-busy"], "an ended request counts only while Finished requests shows it");
  });
  it("the button opens them, and All sessions shows them", () => {
    const opened = run(CMD_MODEL({finished: true}, ["idle:shared"]) + `process.stdout.write(JSON.stringify(m.shared.map(n => n.id)))`);
    assert.deepEqual(opened, ["h-idle", "h-busy", "h-asked"]);
    const all = run(CMD_MODEL({finished: true, all: true}) + `process.stdout.write(JSON.stringify(m.shared.length))`);
    assert.equal(all, 3);
    const foot = html(CMD_MODEL() + `process.stdout.write(mapFootHtml(m, false))`);
    assertIn("data-mapidle", foot);
    assertIn("1 idle shared Helper<", foot);
    const hide = html(CMD_MODEL({finished: true}, ["idle:shared"]) + `process.stdout.write(mapFootHtml(m, false))`);
    assertIn("Hide idle shared Helpers", hide);
    assertNotIn("data-mapidle", html(CMD_MODEL({finished: true, all: true}) + `process.stdout.write(mapFootHtml(m, true))`));
  });
});

describe("TaskMapStartedByCommand", () => {
  it("the sessions a command started hang from the session that ran it", () => {
    const m = run(CMD_MODEL() + `process.stdout.write(JSON.stringify({tasks: m.tasks.map(t => t.id), kids: m.tasks[0].kids.map(k => k.id), alone: m.alone.length}))`);
    assert.deepEqual(m.tasks, ["S1"]);
    assert.deepEqual(m.kids, ["h-busy", "h-asked", "dev/P1", "dev/P2"], "the shared Helpers it started hang from it too (the idle one is folded)");
    assert.equal(m.alone, 0, "not on their own any more");
  });
  it("on a dash-dot line, fainter when matched by name and time only", () => {
    const h = html(CMD_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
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
    const h = html(CMD_MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn('class="mcard c-finished" data-mapnode="dev/P1"', h);
  });
});
