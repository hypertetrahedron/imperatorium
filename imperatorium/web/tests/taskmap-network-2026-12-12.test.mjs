// The Network area on the Task Map (2026-12-12, user request): a column of
// the hosts the cards reach - what their tool calls named and what their
// processes connected to - each card linked to its own.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, TASKMAP, TASKMAP_CSS, ESC, between, evalJs, evalJson, j, cat, assertIn, assertNotIn, assertLess } from "./load.mjs";

const PURE = cat(ESC, "\n", between(SCRIPT, "// -- formatters", "// -- end formatters"), "\n", between(SCRIPT, "const normDir", "\n"), "\n",
  between(TASKMAP, "// -- map: pure", "// -- map: wherever it shows"));
const run = (body) => evalJson(cat(PURE, "\n", body));
const html = (body) => evalJs(cat(PURE, "\n", body));

const NOW = 100000;
// ledger started a Helper and reached build01 over ssh (open now) and
// github.com (an hour's git push, named only); the Helper reached an
// address; solo, on its own, reached the web; everyone talks to Claude.
const DATA = {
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
const MODEL = (opts) => `const m = mapModel(${j(DATA)}, [], ${j(opts || {finished: true})}, new Set());`;

describe("TaskMapNetworkModel", () => {
  it("the hosts the cards on the map reach, Claude Code's own traffic left out; a lone session that reached one is a row", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({res: m.net.resources.map(r => r.id), links: m.net.links.map(l => l.from + ">" + l.to),
      tasks: m.tasks.map(n => n.id), counts: m.counts}))`);
    assert.deepEqual(m.res, ["net:build01", "net:github.com", "net:docs.example", "net:ip:93.184.216.34"]);
    assert.ok(!m.links.some(l => l.endsWith("net:claude")), JSON.stringify(m.links));
    assert.ok(!m.links.some(l => l.startsWith("gone>")), "a link from no card on the map is left out");
    assert.deepEqual(m.tasks, ["S1", "S3"], "solo reached the web: it is a row; quiet is not");
    assert.deepEqual(m.counts, {tasks: 2, agents: 3, needs: 0, alone: 1}, "the idle evaluator is folded");
  });
  it("Claude Code traffic shows it; Network off hides the hosts", () => {
    const withClaude = run(MODEL({claude: true}) + `process.stdout.write(JSON.stringify(m.net.resources.map(r => [r.id, r.count])))`);
    assert.deepEqual(withClaude.find(r => r[0] === "net:claude"), ["net:claude", 2]);
    const off = run(MODEL({network: false}) + `process.stdout.write(JSON.stringify({res: m.net.resources.length, tasks: m.tasks.map(n => n.id)}))`);
    assert.deepEqual(off, {res: 0, tasks: ["S1"]});
  });
});

describe("TaskMapNetworkLayout", () => {
  it("each row's hosts are pills at its end, repeated in every row that reached them, with no lines", () => {
    const l = run(MODEL() + `const lay = mapLayout(m); process.stdout.write(JSON.stringify({pills: lay.net.map(r => [r.id, r.x, r.y, r.also]),
      rows: lay.bands.map(b => [b.y, b.y + b.h]), right: Math.max(...lay.cards.map(c => c.x + c.w)), netSegs: lay.segs.filter(s => String(s.g).startsWith("net:")).length}))`);
    assert.deepEqual(l.pills.map(p => p[0]), ["net:build01", "net:github.com", "net:ip:93.184.216.34", "net:docs.example"]);
    for (const p of l.pills) assertLess(l.right, p[1]);
    const rowOf = y => l.rows.findIndex(([t, b]) => y > t && y < b);
    assert.deepEqual(l.pills.map(p => rowOf(p[2])), [0, 0, 0, 1], "ledger's row has three, solo's one");
    assert.equal(l.netSegs, 0);
  });
  it("a host reached from two rows says so", () => {
    const d = JSON.parse(JSON.stringify(DATA));
    d.network.links.push({from: "S3", to: "net:build01", live: false, last: NOW - 5, via: ["ssh"], confirmed: false, ports: []});
    const l = run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      process.stdout.write(JSON.stringify(lay.net.filter(r => r.id === "net:build01").map(r => r.also)))`);
    assert.deepEqual(l, [1, 1]);
    const h = html(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => ""))`);
    assertIn("in 2 rows", h);
  });
});

describe("TaskMapNetworkHtml", () => {
  it("the pills are drawn; names are escaped; picking a host lights up who reached it", () => {
    const h = html(MODEL() + `m.net.resources[2].name = "<b>x</b>"; const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, "net:build01", () => "14:02"))`);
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
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapHtml(m, lay, null, () => "") + "@" + lay.conns.length)`);
    const [page, n] = h.split("@");
    assertIn("2 hosts", page);
    assertIn("1 host", page);
    assert.equal((page.match(/class="mnetport/g) || []).length, Number(n));
  });
  it("a resource's details say who reached it and how it is known", () => {
    const h = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === "net:github.com"), m, () => "14:02"))`);
    assertIn("Reached by", h);
    assertIn("ledger", h);
    assertIn("git push · named only, no connection seen", h);
    const addr = html(MODEL() + `const lay = mapLayout(m); process.stdout.write(mapDetailHtml(lay.net.find(r => r.id === "net:ip:93.184.216.34"), m, () => ""))`);
    assertIn("no tool call named", addr);
    assertIn("python", addr);
    assertNotIn("data-mapact", addr);
  });
  it("a card's details list the hosts it reaches", () => {
    const h = html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("S1"), m, () => "14:02"))`);
    assertIn(">Network<", h);
    assertLess(h.indexOf("build01"), h.indexOf("github.com"));
    assertIn("ssh, ssh connection", h);
    const none = html(MODEL() + `process.stdout.write(mapDetailHtml(m.by.get("h-e"), m, () => ""))`);
    assertNotIn(">Network<", none);
  });
  it("the toolbar has Network (on) and Claude Code traffic (off); the CSS styles the area", () => {
    assertIn("data-mapopt=network aria-pressed=true", TASKMAP);
    assertIn("data-mapopt=claude aria-pressed=false", TASKMAP);
    assertIn("network: true, claude: false", TASKMAP);
    assertIn(".medges path.net.past", TASKMAP_CSS);
    assertIn(".mband.net", TASKMAP_CSS);
  });
});
