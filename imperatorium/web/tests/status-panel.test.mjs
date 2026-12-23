// The status panel and the header: status line, times shown, heavy warnings, work pulse, the subtitle, admin badge.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SCRIPT, FORMATTERS, CSS, ESC, between, find, evalJs, evalJson, j, cat, renderShell, assertIn,
  assertNotIn, assertLess, SHARED, renderMatrix, windowFn as fn, PLURAL_STUB as STUBS,
} from "./load.mjs";

describe("StatusPanel", () => {
  /** The panel under the send buttons, rendered from a row and its status. */
  const runJs = (row, status, folded = false, mcp = null) => {
    const body = FORMATTERS + between(SCRIPT, "const plural =", "function drawStatus");
    const work = between(SCRIPT, "const CACHE_SOON", "function tile(");
    return evalJs(cat(
      ESC, "\nconst age = t => 'AGE';\nDate.now = () => 1000 * 1000;\n",
      "const stateOf = s => [s.status === 'busy' ? 'd-busy' : 'd-idle', s.label];\n", between(SCRIPT, "const SHORT_MODEL", "const TLX"), work, body,
      "\nprocess.stdout.write(statusHtml(", j(row), ", ", j(status), ", 1000, ", j(folded), ", ", j(mcp), "));"));
  };

  const ROW = { label: "waiting on a background task", queued: 2,
                usage: { context_pct: 17.4, context_size: 1000000, cost_usd: 3.456,
                         model: "Opus 5.5", lines_added: 12, lines_removed: 3 } };
  const STATUS = { ok: true, shell_processes: 1, stat: {
    agents: [], monitors: [{ id: "m", label: "watch <log>", started: 900, expires: 1600 }],
    shells: [{ id: "b", label: "make test" }],
    tokens: { input: 10, output: 2500, cache_read: 1200000, cache_write: 40000 },
    cache: { ttl: 3600, expires_at: 1300, warm: true, hit: 0.97 },
    context_tokens: 174000, prompts: 7, turns: 6, permission_mode: "auto",
    compactions: 2, branch: "main", version: "2.1.296" } };
  const MCP = { id: "mcp", kind: "mcp", label: "chrome, docs", servers: ["chrome", "docs", "a<b"] };
  const head = (html) => html.slice(0, html.indexOf('<div class="bd">'));
  /** The folded line's parts, as text, in order. */
  const parts = (h) => h.slice(h.indexOf('<span class="sum">') + 18, h.lastIndexOf("</span><span>"))
    .split(" · <span").map((x) => x.replace(/<[^>]+>/g, "").replace(/^[^>]*>/, "").replace(/\s+/g, " ").trim());

  it("the folded line: state, idle time, cost, model, context, MCP, mode (2026-12-07)", () => {
    const row = { ...ROW, status: "idle", status_changed_at: 1000 - 720 };
    const h = head(runJs(row, STATUS, true, MCP));
    assert.deepEqual(parts(h), ["waiting on a background task", "idle 12m", "$3.46", "Opus 5.5",
                                "ctx 17%", "cache 5m", "MCP ×3", "auto mode"]);
    // What it said before and the panel still says: not on the folded line.
    for (const gone of ["1 shell", "1 monitor", "cache -5m", "subagent"]) assertNotIn(gone, h);
  });

  it("the cache countdown drains after the context, from the row or the transcript", () => {
    const row = { ...ROW, work: { cache_expires_at: 1000 + 1800, cache_ttl: 3600, alive: true, wakes_at: 1600 } };
    const h = head(runJs(row, STATUS, true));
    assertIn('<span class="badge work cache drain" style="--fill:50%" title="prompt cache expires in 30 min', h);
    // A wakeup is the tile's, not the status bar's.
    assertNotIn("wakes", h);
    // No figure on the row: the transcript's (5 min left of an hour).
    assertIn('style="--fill:8%"', head(runJs(ROW, STATUS, true)));
    // Expired: nothing (the Cache Bar says it).
    const cold = JSON.parse(JSON.stringify(STATUS));
    cold.stat.cache.expires_at = 400;
    assertNotIn("cache", head(runJs(ROW, cold, true)));
  });

  it("the context is a bar of the window, amber from 80%", () => {
    const h = head(runJs(ROW, STATUS, true));
    assertIn('class="cbar" role=meter aria-label="context used" aria-valuemin=0 aria-valuemax=100 aria-valuenow=17 style="--fill:17%"', h);
    assertIn('title="context used: 17% - 174k of 1.0M tokens"', h);
    const full = head(runJs({ ...ROW, usage: { ...ROW.usage, context_pct: 91 } }, STATUS, true));
    assertIn('<span class="ctxb hi"', full);
    // No share known: worked out from the tokens and the window, else the tokens alone.
    const worked = head(runJs({ ...ROW, usage: { context_size: 200000 } }, STATUS, true));
    assertIn("aria-valuenow=87", worked);
    const bare = head(runJs({ label: "x", usage: {} }, { ok: true, stat: { context_tokens: 5000 } }, true));
    assertIn(">ctx 5.0k</span>", bare);
    assertNotIn("cbar", bare);
    assertIn("#status .cbar{", CSS);
  });

  it("the MCP Chip counts the servers and opens their list", () => {
    const html = runJs(ROW, STATUS, false, MCP);
    assertIn('<span class="mcpchip" data-stact="mcp" data-task="mcp" role=button tabindex=0 title="MCP servers connected to this session: chrome, docs, a&lt;b - click for the list">MCP ×3</span>', head(html));
    // The chip alone: the panel has no cell listing them again, and the Map
    // draws them as a pill (2026-12-18).
    assertNotIn("<b>MCP servers</b>", html);
    assertNotIn("mcpchip", runJs(ROW, STATUS, false, null));
    assertNotIn("mcpchip", runJs(ROW, STATUS, false, { id: "mcp", kind: "mcp", label: "" }));
    assertIn('a.dataset.stact === "mcp" && current()) return openTask(a.dataset.task)', SCRIPT);
    // The status bar reads the session's task list too.
    assertIn("taskList(s, procFor === selected ? procTasks : []).mcp", SCRIPT);
  });

  it("a working session says working once", () => {
    const h = head(runJs({ ...ROW, label: "working", status: "busy", status_changed_at: 1000 - 180 }, STATUS, true));
    assert.deepEqual(parts(h).slice(0, 2), ["working 3m", "$3.46"]);
  });

  it("the folded line names the model and the permission mode", () => {
    const row = { ...ROW, usage: { ...ROW.usage, model: "claude-opus-5-5" } };
    const st = { ...STATUS, stat: { ...STATUS.stat, permission_mode: "bypassPermissions" } };
    // Bypass permissions is the chip, in place of its words (2026-12-03),
    // and the mode closes the line.
    assertIn('<span class="si"><span class="mchip" title="permission mode: bypass permissions - it never stops to ask you">bypass</span></span></span>',
             head(runJs(row, st, true)));
    assertIn("opus-5-5", head(runJs(row, st, true)));
    assertNotIn("bypass permissions</span>", head(runJs(row, st, true)));
    // Neither known yet: a muted placeholder for each, never a blank
    // (2026-12-08: a blank read as a broken session).
    const bare = head(runJs({ label: "idle" }, { ok: true }, true));
    assertIn('<span class="unk"', bare);
    assertIn("model …", bare);
    assertIn("mode …", bare);
    // The model it was started on, until a reply names one.
    assertIn("sonnet-5-5", head(runJs({ label: "idle", start_model: "claude-sonnet-5-5" }, { ok: true }, true)));
    assertNotIn("model …", head(runJs({ label: "idle", start_model: "claude-sonnet-5-5" }, { ok: true }, true)));
    // statusHtml runs at the top level, so shortModel must live there too,
    // not inside the timeline's closure (the first deploy drew an empty panel).
    assertLess(SCRIPT.indexOf("function shortModel("), SCRIPT.indexOf("const TLX = (() => {"));
  });

  it("the summary line has no slash counts", () => {
    const row = { ...ROW, work: { cache_expires_at: 1000 + 300, alive: true,
                                  agents: 1, shells: 2, monitors: 1, processes: 0 } };
    const h = head(runJs(row, STATUS));
    assertIn("auto mode</span></span>", h);
    assertNotIn("1/2/1/0", h);
  });

  it("detail cells", () => {
    const html = runJs(ROW, STATUS);
    for (const want of ['<b>processes</b><span class="hot">1<', "warm · 5m left · 97% hit", "17% · 174k / 1.0M",
                        "1.2M in · 2.5k out", "1.2M read · 40k written", "7 · 6 turns",
                        "+12 −3", ">auto<", ">main<", ">2<", "ends in 10m", "watch &lt;log&gt;"]) {
      assertIn(want, html);
    }
  });

  it("the cache cell says its lifetime, except another model's on a gateway (2026-12-23)", () => {
    assertIn("1 h · warm · 5m left", runJs(ROW, STATUS));
    assertIn("1 hour lifetime from the last reply (Settings &gt; Providers sets it", runJs(ROW, STATUS));
    const short = JSON.parse(JSON.stringify(STATUS));
    short.stat.cache.ttl = 300;
    assertIn("5 min · warm", runJs(ROW, short));
    // Kimi through a provider: its host keeps the cache, and does not say how
    // long. A Claude model through one says its lifetime as the login's do.
    const life = (s, model, ttl) => evalJson(cat(between(SCRIPT, "// Pure: the prompt cache's lifetime", "// Pure: the panel's HTML"),
      "\nprocess.stdout.write(JSON.stringify(cacheLife(", j(s), ", ", j(model), ", ", j(ttl), ")));"));
    const kimi = life({ provider: "openrouter" }, "moonshotai/kimi-k3.1-pro", 300);
    assert.equal(kimi.word, "");
    assertIn("this provider's host keeps it as long as it does", kimi.tip);
    assert.equal(life({ provider: "openrouter" }, "anthropic/claude-sonnet-5.5", 3600).word, "1 h");
    assert.equal(life({}, "Opus 5.5", 300).word, "5 min");
  });

  it("cold cache and no transcript", () => {
    const status = JSON.parse(JSON.stringify(STATUS));
    status.stat.cache.expires_at = 400;
    assertIn("cold · 10m ago", runJs(ROW, status));
    const bare = runJs({ label: "idle" }, { ok: true, note: "remote sessions report less" });
    assertNotIn("subagents", bare);
    assertIn("remote sessions report less", bare);
  });

  it("shell has the panel under the buttons", () => {
    const html = renderShell();
    assertLess(html.indexOf("id=bar"), html.indexOf("id=status"));
    assertLess(html.indexOf("id=status"), html.indexOf("id=queued"));
  });
});

describe("DisplayTimes", () => {
  /** View > Display Times: each block says when it was written. */
  const body = () => {
    const a = find(SCRIPT, "function renderBlock(b)");
    return between(SCRIPT, "const link =", "// -- end highlighting --") + "\n" +
      SCRIPT.slice(a, find(SCRIPT, "let logItems", a));
  };
  // Local noon on 2026-11-15, and the same clock a day earlier.
  const NOON = new Date(2026, 10, 15, 12, 5).toISOString();
  const YESTERDAY = new Date(2026, 10, 14, 9, 30).toISOString();
  const NOW = new Date(2026, 10, 15, 18, 0).getTime();
  const run = (times, code) => evalJson(cat(
    "const renderText = t => '[' + t + ']';\n",
    "const teammateParts = () => null;\n",
    "const localStorage = {getItem: k => k === 'imperatorium.times' ? ", j(times ? "1" : "0"), " : '{}'};\n",
    "let html = '';\n",
    "const $ = () => ({classList: {toggle() {}}, set innerHTML(v) { html = v; }});\n",
    ESC, "\n", body(), "\nblockWrap = (it, b, k, html) => html;\n", code));

  it("off by default: no stamps, and the menu offers it unticked", () => {
    const got = run(false, cat(
      "drawShape();",
      "process.stdout.write(JSON.stringify([shapeBlocks({speaker: 'you', blocks: [{kind: 'text', text: 'go', at: ",
      j(NOON), "}]}, 0, new Set()), html]));"));
    assert.equal(got[0], "[go]");
    assertIn("Display Times<input type=checkbox data-times>", got[1]);
    // Under the shapes, after the last of them.
    assertLess(got[1].indexOf('data-shape="system"'), got[1].indexOf("Display Times"));
  });

  it("on: each block carries its own time", () => {
    const got = run(true, cat(
      "Date.now = () => ", j(NOW), ";",
      "drawShape();",
      "process.stdout.write(JSON.stringify([shapeBlocks({speaker: 'claude', blocks: [",
      "{kind: 'text', text: 'in 10 minutes', at: ", j(NOON), "},",
      "{kind: 'text', text: 'old', at: ", j(YESTERDAY), "},",
      "{kind: 'text', text: 'no time'}]}, 0, new Set()), html]));"));
    assertIn('<span class=bt title="', got[0]);
    assertIn(">12:05</span>[in 10 minutes]", got[0]);
    assertIn(">Nov 14 09:30</span>[old]", got[0]);
    assertIn("</span>[old][no time]", got[0]);
    assertIn("data-times checked", got[1]);
  });

  it("a hidden block has no stamp either", () => {
    const got = run(true, cat(
      "shape = {thinking: 'hidden'};",
      "process.stdout.write(JSON.stringify(shapeBlocks({speaker: 'claude', blocks: [",
      "{kind: 'thinking', text: 'x', at: ", j(NOON), "}]}, 0, new Set())));"));
    assert.equal(got, "");
  });

  it("times are only as fine as minutes, and a bad time is none", () => {
    const got = run(true, cat(
      "process.stdout.write(JSON.stringify([blockTime(", j(NOON), ", ", j(NOW), ").text,",
      " blockTime('nonsense', 0), blockTime(null, 0)]));"));
    assert.deepEqual(got, ["12:05", null, null]);
  });

  it("Settings' Times shown in: local, UTC or both (2026-12-07)", () => {
    // 19:05 UTC on Nov 15, seen later that UTC day; local as this machine has it.
    const AT = "2026-11-15T19:05:00.000Z", LATER = Date.parse("2026-11-15T22:00:00Z");
    const d = new Date(AT), p = (n) => String(n).padStart(2, "0");
    const local = (d.toDateString() === new Date(LATER).toDateString() ? ""
      : ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getMonth()] + " " + d.getDate() + " ") +
      p(d.getHours()) + ":" + p(d.getMinutes());
    const got = run(true, cat(
      "process.stdout.write(JSON.stringify([",
      ["local", "utc", "both", "nonsense", undefined].map((z) => `blockTime(${j(AT)}, ${LATER}, ${j(z ?? null)}).text`).join(","),
      `, blockTime(${j(AT)}, ${Date.parse("2026-11-16T03:00:00Z")}, "utc").text, blockTime(${j(AT)}, ${LATER}, "utc").title, timeZone]));`));
    assert.deepEqual(got.slice(0, 5), [local, "19:05 UTC", local + " · 19:05 UTC", local, local]);
    // Another UTC day: the date, as UTC's calendar has it.
    assert.equal(got[5], "Nov 15 19:05 UTC");
    assertIn("2026-11-15 19:05 UTC", got[6]);
    // Nothing stored (the stub's '{}' is not a zone): local.
    assert.equal(got[7], "local");
  });

  it("the stamps follow Settings, which keeps the zone in this browser", () => {
    assertIn('getItem("imperatorium.timezone")', SCRIPT);
    assertIn('e.key !== "imperatorium.timezone"', SCRIPT);
    assertIn('blockTime(b.at, Date.now(), timeZone)', SCRIPT);
  });
});

describe("HeavyWarnings", () => {
  /** The helpers after "what changed since you last looked", with `expr` JSON-written. */
  const glanceJs = (expr) => {
    const body = between(SCRIPT, "// -- what changed since you last looked", "let ticks = 0;");

    return evalJson(cat(
      SHARED,
      " let selected = null;\n", body,
      "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  };

  it("full context and cold large cache warn", () => {
    const got = glanceJs(cat(
      "[heavyWarnings({usage: {context_pct: 91}}, 100).map(h => h.kind),",
      " heavyWarnings({work: {context_tokens: 230000, cache_expires_at: 50}}, 100).map(h => h.short),",
      " heavyWarnings({work: {context_tokens: 230000, cache_expires_at: 500}}, 100).length,",
      " heavyWarnings({work: {context_tokens: 20000, cache_expires_at: 50, cold_tokens: 100000}}, 100).length,",
      " heavyWarnings({work: {context_tokens: 20000, cache_expires_at: 50}}, 100).map(h => h.short),",
      " heavyWarnings({work: {context_tokens: 20000, cache_expires_at: 50, cold_tokens: 0}}, 100).length,",
      " heavyWarnings({work: {cache_expires_at: 50}}, 100).length,",
      " heavyWarnings({usage: {context_pct: 40}}, 100).length]"));
    assert.deepEqual(got, [["context"], ["cold 230k"], 0, 0, ["cold 20k"], 1, 0, 0]);
  });

  it("a cold cache is not said while the turn is working", () => {
    const work = "work: {context_tokens: 230000, cache_expires_at: 50}";
    const got = glanceJs(cat(
      `[heavyWarnings({status: 'busy', ${work}}, 100).length,`,
      ` heavyWarnings({status: 'shell', ${work}}, 100).length,`,
      ` heavyWarnings({state: 'working', ${work}}, 100).length,`,
      ` heavyWarnings({status: 'busy', usage: {context_pct: 91}, ${work}}, 100).map(h => h.kind),`,
      ` heavyWarnings({status: 'idle', ${work}}, 100).map(h => h.kind),`,
      ` coldHtml({pid: 7, status: 'busy', ${work}}, 100)]`));
    assert.deepEqual(got, [0, 0, 0, ["context"], ["cold"], ""]);
  });

  it("cold cache is a bar at the chat's bottom edge, with no New session button", () => {
    const got = glanceJs(cat(
      "[coldHtml({pid: 7, work: {context_tokens: 230000, cache_expires_at: 50, resume_cost_usd: 1.15}}, 100),",
      " coldHtml({work: {context_tokens: 230000, cache_expires_at: 50}}, 100),",
      " coldHtml({pid: 7, work: {context_tokens: 230000, cache_expires_at: 500}}, 100),",
      " coldHtml({remote: true, work: {context_tokens: 230000, cache_expires_at: 50}}, 100)]"));
    assertIn("230k tokens", got[0]);
    assertIn("$1.15", got[0]);
    // 2026-12-03: people start afresh with /clear, not a button.
    assertNotIn('data-coldact="new"', got[0]);
    assertIn("Carry on as usual, or send /clear to start afresh.", got[0]);
    assertIn('<button class="sm ghost" data-coldact="dismiss"', got[0]);
    assertIn("cache-write price", got[1]);
    assert.deepEqual(got.slice(2), ["", ""]);
  });

  it("the cold button closes until the next expiry", () => {
    const got = glanceJs(cat(
      "(() => { const s = {id: 'a', pid: 7, work: {context_tokens: 230000, cache_expires_at: 50}};",
      " const open = coldHtml(s, 100, {});",
      " const closed = coldHtml(s, 100, {[coldKey(s)]: true});",
      " const later = coldHtml({...s, work: {...s.work, cache_expires_at: 90}}, 100, {[coldKey(s)]: true});",
      " return [open.includes('data-coldact=\"dismiss\"'), closed, later.length > 0]; })()"));
    assert.deepEqual(got, [true, "", true]);
  });

  it("the cold bar sits where a permission or question shows, not in the chat", () => {
    assertNotIn('<div class="cold" hidden>', SCRIPT);
    assertIn("<div id=coldbar hidden></div><div id=decide hidden></div>", renderShell());
    assertIn("#coldbar{background:var(--warnbg);border-top:1px solid var(--warn);", CSS);
    assertNotIn(".coldbtn", CSS);
  });
});

describe("WorkPulseTests", () => {
  /** The state dots and a task's fresh-output dot pulse, in both windows; a
   * running task's kind mark is plain text (2026-11-16). */
  const RULE = ".dot.d-busy,.dot.d-idle,.s .tki .live{animation:pulse";

  it("both pages pulse work in progress", () => {
    for (const page of [renderShell(), renderMatrix()]) {
      assertIn(RULE, page);
      assertIn("@keyframes pulse", page);
      assertIn("prefers-reduced-motion", page);
      assertNotIn(".tki.run .k{animation", page);
      assertNotIn(".s .tki.run .k,", page);
    }
  });

  it("running task rows are marked but not wakeups or finished ones", () => {
    const start = find(SCRIPT, "function taskRow(");
    const fn = SCRIPT.slice(start, find(SCRIPT, "function drawTileTasks", start));
    const got = evalJson(cat(ESC, `
let taskView = null;
const TASK_MARK = {}, STATUS_WORD = {}, taskWhen = () => "";
const SCHED_MARK = {}, schedWhen = () => "", schedLines = () => [];
`, fn, `
const row = (t, running) => /class="tki([^"]*)"/.exec(taskRow(t, 0, false, running))[1];
process.stdout.write(JSON.stringify([
  row({id: "a", kind: "shell"}, true), row({id: "b", kind: "wakeup"}, true),
  row({id: "c", kind: "shell", done: true}), row({id: "d", kind: "mcp"})]));`));
    // A scheduled job is drawn as one (2026-12-14), never as running.
    assert.deepEqual(got, [" run", " sched", " done", ""]);
  });
});

describe("HeadSubtitle", () => {
  const sub = (s, branch) => evalJs(cat(ESC, "\n",
    between(SCRIPT, "const WT_ICON", "\n"), "\n",
    between(SCRIPT, "function headSub(", "function drawHead("),
    "\nprocess.stdout.write(headSub(", j(s), ", ", j(branch), "));"));

  it("leads with the branch and the worktree", () => {
    const html = sub({ worktree: "fix-login", cwd: "C:\\w\\proj\\.claude\\worktrees\\fix-login" }, "fix/login");
    assertIn('<span class="hbr" title="git branch">&#9095; fix/login</span>', html);
    assertIn("worktree fix-login</span>", html);
    assertLess(html.indexOf("hbr"), html.indexOf("C:\\w\\proj"));
  });

  it("the main checkout says so; nothing known, only the folder", () => {
    assertIn("main checkout", sub({ cwd: "C:\\w\\proj" }, "main"));
    assert.equal(sub({ cwd: "C:\\w\\proj" }, ""), "C:\\w\\proj");
  });

  it("not the window title: the tile has it (2026-11-17)", () => {
    const html = sub({ window_title: "fix the login page", cwd: "C:\\w\\proj" }, "main");
    assertNotIn("fix the login page", html);
    assertIn("C:\\w\\proj", html);
  });
});

// imperatorium-c9 (2026-11-24): a session started from an administrator
// terminal could be neither stopped nor closed from the window, and nothing
// said why. It is marked "admin" now, and Stop on a session whose turn is
// over but whose background shell runs opens that shell's task view.
describe("sessions that run as administrator, and Stop with only a shell left", () => {
  const tip = SCRIPT.slice(find(SCRIPT, "const ADMIN_TIP"), find(SCRIPT, ";\n", find(SCRIPT, "const ADMIN_TIP")) + 2);
  const head = (s) => evalJson(cat(SHARED, STUBS, tip, "\n", fn("headSub"),
    "\nprocess.stdout.write(JSON.stringify(headSub(", j(s), ", '')));"));

  it("puts an admin badge in the Session Subtitle of an elevated session only", () => {
    const admin = head({cwd: "C:/src/imperatorium", elevated: true});
    assertIn('<span class="hadm" title="runs as administrator: Imperatorium cannot type into its terminal', admin);
    assertIn(">admin</span>", admin);
    assertNotIn("hadm", head({cwd: "C:/src/imperatorium"}));
  });

  it("marks the tile, and Stop opens the task view it names", () => {
    assertIn('s.elevated ? `<span class="hb adm" title="${esc(ADMIN_TIP)}">admin</span>` : ""', SCRIPT);
    assertIn("if (r.background && r.task && selected === k) openTask(r.task);", SCRIPT);
  });
});
