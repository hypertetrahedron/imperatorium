// 2026-12-14 (user request): what a session set to run later by itself -
// wakeups and cron jobs - on its tile under Scheduled (below Watches), and on
// the Map as pills at the end of its row, handled like the network's hosts.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, TASKMAP, TASKMAP_CSS, CSS, ESC, between, evalJs, evalJson, j, cat, assertIn, assertNotIn, assertLess } from "./load.mjs";

const PURE = cat(ESC, "\n", between(SCRIPT, "// -- formatters", "// -- end formatters"), "\n", between(SCRIPT, "const normDir", "\n"), "\n",
  between(TASKMAP, "// -- map: pure", "// -- map: wherever it shows"));
const run = (body) => evalJson(cat(PURE, "\n", body));
const html = (body) => evalJs(cat(PURE, "\n", body));

const NOW = 100000;
const NIGHTLY = { id: "cron:c1", source: "CronCreate", kind: "cron", label: "nightly report", prompt: "write the nightly report",
  cron: "3 2 * * *", recurring: true, created: NOW - 3600, fires_at: NOW + 7200, late_up_to: 1800, expires_at: NOW + 30 * 86400 };
const WAKE = { id: "wakeup", source: "ScheduleWakeup", kind: "wakeup", label: "watching CI", prompt: "/babysit",
  recurring: false, created: NOW - 60, fires_at: NOW + 600, late_up_to: 0 };
// ledger is working and reached a host; quiet is idle with only a cron job;
// done finished with one left over.
const DATA = {
  now: NOW,
  nodes: [
    { id: "S1", kind: "session", name: "ledger", state: "working", session: "S1", started_at: NOW - 2000, scheduled: [WAKE] },
    { id: "S2", kind: "session", name: "quiet", state: "idle", session: "S2", started_at: NOW - 900, scheduled: [NIGHTLY] },
    { id: "S3", kind: "session", name: "done", state: "finished", session: "S3", started_at: NOW - 800, scheduled: [WAKE] },
    { id: "S4", kind: "session", name: "plain", state: "idle", session: "S4", started_at: NOW - 700 },
  ],
  requests: [],
  network: {
    resources: [{ id: "net:build01", kind: "resource", group: "ssh", name: "build01", ports: [22], addrs: [], live: true, last: NOW, nodes: 1, exe: ["ssh"] }],
    links: [{ from: "S1", to: "net:build01", live: true, last: NOW, via: ["ssh"], confirmed: true, ports: [22] }],
  },
};
const MODEL = (opts) => `const m = mapModel(${j(DATA)}, [], ${j(opts || { finished: true })}, new Set());`;

describe("MapScheduled", () => {
  it("each job is a pill joined to its session; a session with only a job keeps its row; a finished one's are gone", () => {
    const m = run(MODEL() + `process.stdout.write(JSON.stringify({res: m.net.resources.map(r => [r.id, r.group]),
      links: m.net.links.map(l => l.from + ">" + l.to), tasks: m.tasks.map(n => n.id),
      counts: [m.by.get("S1").hosts, m.by.get("S1").scheduledN]}))`);
    assert.deepEqual(m.res, [["net:build01", "ssh"], ["sched:S1:wakeup", "sched"], ["sched:S2:cron:c1", "sched"]]);
    assert.deepEqual(m.links, ["S1>net:build01", "S1>sched:S1:wakeup", "S2>sched:S2:cron:c1"]);
    assert.ok(m.tasks.includes("S2"), "quiet has only a cron job: it is still a row");
    assert.ok(!m.tasks.includes("S4"), "plain has nothing: no row of its own");
    assert.deepEqual(m.counts, [1, 1], "a scheduled job is not counted as a host");
  });

  it("the Map Bar's Scheduled hides them; Network off leaves them", () => {
    const off = run(MODEL({ finished: true, scheduled: false }) + `process.stdout.write(JSON.stringify(m.net.resources.map(r => r.id)))`);
    assert.deepEqual(off, ["net:build01"]);
    const noNet = run(MODEL({ finished: true, network: false }) + `process.stdout.write(JSON.stringify(m.net.resources.map(r => r.id)))`);
    assert.deepEqual(noNet, ["sched:S1:wakeup", "sched:S2:cron:c1"]);
    assertIn('data-mapopt=scheduled aria-pressed=true', TASKMAP);
    assertIn("scheduled: true}", TASKMAP);
  });

  it("pills sit at the end of the row after the hosts, as the hosts do", () => {
    const l = run(MODEL() + `const lay = mapLayout(m); process.stdout.write(JSON.stringify(lay.net.map(r => [r.id, r.x, r.y])))`);
    const [host, wake] = [l.find(p => p[0] === "net:build01"), l.find(p => p[0] === "sched:S1:wakeup")];
    assert.equal(host[1], wake[1], "same column");
    assertLess(host[2], wake[2]);
  });

  it("a pill says what set it, when, and whether it repeats; picking it shows the prompt", () => {
    const h = html(MODEL() + `const lay = mapLayout(m); const r = lay.net.find(p => p.id === "sched:S2:cron:c1");
      process.stdout.write(mapNetCardHtml(r, null, ${NOW}) + "|" + mapNetDetailHtml(m.net.by.get(r.id), m, () => "02:33"))`);
    const [card, detail] = h.split("|");
    assertIn('class="mcard mnet g-sched"', card);
    assertIn("<span class=mk>CRON</span> <b>nightly report</b>", card);
    assertIn("in 2 h · repeats", card);
    assertIn("&#8635;", card);
    assertIn("<dt>Set by</dt><dd>CronCreate in quiet</dd>", detail);
    assertIn("<dt>Repeats</dt><dd>yes, 3 2 * * *; up to 30 min late</dd>", detail);
    assertIn("a repeating job ends after 30 days", detail);
    assertIn("write the nightly report", detail);
    assertIn("ends with it", detail);
  });

  it("a session's details list its jobs apart from its hosts", () => {
    const h = html(MODEL() + `process.stdout.write(mapNetOfHtml(m.by.get("S1"), m))`);
    assertIn("<h3 class=mh3>Scheduled</h3>", h);
    assertIn("<b>watching CI</b> <span class=mqs>in 10 min</span>", h);
    assertLess(h.indexOf("Scheduled"), h.indexOf("Network"));
    assertIn(".mcard.mnet.g-sched{border-style:dotted", TASKMAP_CSS);
  });

  it("a finished session's own jobs are gone, but what it left to the machine stays", () => {
    const os = { id: "os:windows:report", source: "Register-ScheduledTask", kind: "os", label: "Report", prompt: "pwsh.exe -File report.ps1",
      cron: "-Daily -At 9am", recurring: true, created: NOW - 100, fires_at: NOW + 3600, outlives_session: true, confirmed: true, state: "Ready" };
    const d = JSON.parse(JSON.stringify(DATA));
    d.nodes[2].scheduled = [WAKE, os];
    const m = run(`const m = mapModel(${j(d)}, [], {finished: true}, new Set());
      process.stdout.write(JSON.stringify(m.net.resources.filter(r => r.id.startsWith("sched:S3")).map(r => r.id)))`);
    assert.deepEqual(m, ["sched:S3:os:windows:report"]);
    const h = html(`const m = mapModel(${j(d)}, [], {finished: true}, new Set()); const lay = mapLayout(m);
      const r = lay.net.find(p => p.id === "sched:S3:os:windows:report");
      process.stdout.write(mapNetCardHtml(r, null, ${NOW}) + "|" + mapNetDetailHtml(m.net.by.get(r.id), m, () => "09:00"))`);
    const [card, detail] = h.split("|");
    assertIn('class="mcard mnet g-sched os"', card);
    assertIn("<span class=mk>WINDOWS TASK</span> <b>Report</b>", card);
    assertIn("<h3 class=mh3>What it runs</h3>", detail);
    assertIn("<dt>Machine</dt><dd>this one; Windows says Ready</dd>", detail);
    assertIn("whether or not the session is there", detail);
  });

  it("when, in words", () => {
    const got = run(`process.stdout.write(JSON.stringify([mapIn(100, 0), mapIn(100, 90), mapIn(100, 160), mapIn(100, 100 + 7200), mapIn(100, 100 + 3 * 86400)]))`);
    assert.deepEqual(got, ["", "due", "in 1 min", "in 2 h", "in 3 days"]);
  });
});

describe("TileScheduled", () => {
  const TASKS = cat(
    "const RUNNING = {busy: 1, shell: 1};\n",
    "function age(t){ return t ? Math.round(Date.now()/1000 - t) + 's' : ''; }\n",
    "const clock = () => '02:03', timeZone = 'local';\n",
    ESC, "\n", between(SCRIPT, "const TASK_MARK", "function foldTasks("));

  it("jobs leave the Tasks list for a Scheduled list of their own, soonest first", () => {
    const got = evalJson(cat(TASKS, "const l = taskList({status: 'idle'}, ",
      j([{ id: "a1", kind: "agent", label: "builder" }, { ...NIGHTLY, kind: "wakeup" }, { ...WAKE, kind: "wakeup" },
         { id: "w0", kind: "wakeup", done: true, status: "fired", ended: 1 }]),
      "); process.stdout.write(JSON.stringify([l.running.map(t => t.id), l.scheduled.map(t => t.id), l.done.map(t => t.id), taskSummary(l.running)]));"));
    assert.deepEqual(got, [["a1"], ["wakeup", "cron:c1"], ["w0"], "1 subagent"]);
  });

  it("a row: its mark, repeat sign, label and when; its tooltip the prompt and the details", () => {
    const now = Math.round(Date.now() / 1000);
    const row = evalJs(cat(TASKS, between(SCRIPT, "function taskRow(", "\n// Pure: the rows under the tile's Tasks header"),
      "let taskView = null;\n",
      "process.stdout.write(taskRow(", j({ ...NIGHTLY, kind: "wakeup", fires_at: now + 7200, created: now - 60, expires_at: now + 30 * 86400 }), ", ", now, "));"));
    assertIn('class="tki sched" data-task="cron:c1"', row);
    assertIn("<span class=k>cron</span><span class=l>&#8635; nightly report</span>", row);
    assertIn("<span class=a>02:03 · in ", row);
    assertIn("write the nightly report", row);
    assertIn("CronCreate, repeating (3 2 * * *)", row);
    assertIn("up to 30 min late", row);
    assertIn("It ends with its session.", row);
  });

  it("the Scheduled line sits below Watches, folds like it, and is drawn only while there are jobs", () => {
    assertIn('<div class="tk"></div><div class="wt"></div><div class="sc"></div>', SCRIPT);
    const sched = between(SCRIPT, "function scheduledHtml(list, now){", "\n}\n");
    assertIn("if (!list.length) return \"\";", sched);
    assertIn("data-sched-toggle", sched);
    assertIn('if (t.closest("[data-sched-toggle]")) return foldScheduled(!scheduledOpen);', SCRIPT);
    assertIn('localStorage.setItem("imperatorium.scheduledOpen"', SCRIPT);
    assertIn(".s .sc:empty{display:none}", CSS);
    assertIn(".s .wt.open .tkl:not(:empty),.s .sc.open .tkl:not(:empty){display:flex}", CSS);
  });

  it("its view shows the whole prompt and leads back to the call that set it", () => {
    assertIn('(show.outlives_session ? "What it runs:\\n\\n" : "What it will be asked:\\n\\n")', SCRIPT);
    assertIn('data-tvact="call"', SCRIPT);
    const jump = between(SCRIPT, "function jumpToCall(id){", "\n}\n");
    assertIn('b.kind === "tool" && b.id === id', jump);
    assertIn("showEarlier(true)", jump);
  });

  it("a job left to the machine says it outlives the session, and whether Windows confirmed it", () => {
    const now = Math.round(Date.now() / 1000);
    const lines = (t) => evalJson(cat(TASKS, "process.stdout.write(JSON.stringify(schedLines(", j(t), ", ", now, ")));"));
    const task = { id: "os:windows:nightly build", source: "schtasks", kind: "wakeup", label: "Nightly Build", prompt: "C:\\tools\\build.cmd",
      cron: "/sc DAILY /st 02:30", outlives_session: true };
    const unchecked = lines(task);
    assert.equal(unchecked[0], "schtasks: /sc DAILY /st 02:30");
    assertIn("not checked with the machine", unchecked[1]);
    assertIn("It outlives its session", unchecked[2]);
    const checked = lines({ ...task, confirmed: true, state: "Ready", fires_at: now + 3600 });
    assertIn("Next run: ", checked[1]);
    assertIn("Windows says it is Ready", checked[1]);
    assertIn('schtasks: "task"', SCRIPT);
  });

  it("a timer's run is its own note in the chat", () => {
    // conversation.rs NOTE_SCHEDULED: drawn as any system note is, by its words.
    assertNotIn('"scheduled job ran"', SCRIPT, "the window needs no special case for it");
  });
});
