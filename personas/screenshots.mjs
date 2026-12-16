// Retakes the screenshots in docs/images (README and the introduction site)
// from the real window, against a staged demo: made-up projects, sessions,
// Helpers, a request and the hosts they reach. The dispatcher and the window
// are real; Claude Code is the persona simulation (lib/sim.mjs), as in a
// persona run. Windows only, as the persona sandbox is.
//
//   node screenshots.mjs                  writes docs/images/*.png
//   node screenshots.mjs --out DIR        somewhere else (to compare first)
//   --headed  show the browser    --keep  keep the demo and sandbox folders
//   --root DIR  where the demo projects go (default C:\code). It shows in
//               the pictures, so keep it short and impersonal. The sandbox
//               goes beside it in DIR-sandbox (Settings shows its config
//               path, which must not name you). Neither may exist; both are
//               made here and removed afterwards, unless --keep.
//
// The pictures are taken into the sandbox and copied to --out only when all
// of them were taken and the Map shows only the staged hosts; a failed
// step's picture goes to results/screenshots-failed. Look at every picture
// before committing it.
//
// Build the binary under test first (cargo build -p imperatorium, in rust/),
// after any change to the window: the window is embedded in it.
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") { console.error("the persona sandbox runs on Windows only"); process.exit(2); }
const HERE = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const flag = f => args.includes(f);
const opt = (f, d) => (args.includes(f) ? args[args.indexOf(f) + 1] : d);
const KEEP = flag("--keep");
const OUT = path.resolve(opt("--out", path.join(HERE, "..", "docs", "images")));
const ROOT = path.resolve(opt("--root", "C:\\code"));
const TMP = ROOT + "-sandbox";
const FAILED = path.join(HERE, "results", "screenshots-failed");
const inside = (p, dir) => !path.relative(dir, p).startsWith("..") && !path.isAbsolute(path.relative(dir, p));
if (inside(OUT, ROOT) || inside(OUT, TMP)) { console.error("--out must not be inside the folders this removes"); process.exit(2); }
// Made here, not found: a folder that already exists is someone's.
const made = [];
for (const d of [ROOT, TMP]) {
  try { fs.mkdirSync(d); made.push(d); }
  catch (e) {
    console.error(e.code === "EEXIST" ? `${d} exists: pick an unused --root` : `cannot make ${d}: ${e.message}`);
    for (const m of made) fs.rmSync(m, { recursive: true, force: true });
    process.exit(2);
  }
}
// Temporary files (the sandbox, the stub, the browser's profile) go in TMP;
// git sees none of the caller's repository settings.
process.env.TEMP = process.env.TMP = process.env.TMPDIR = TMP;
for (const k of Object.keys(process.env)) if (/^GIT_/i.test(k)) delete process.env[k];
process.env.GIT_CONFIG_NOSYSTEM = "1";
process.env.GIT_CONFIG_GLOBAL = path.join(TMP, "gitconfig");
fs.writeFileSync(process.env.GIT_CONFIG_GLOBAL, "[user]\n\tname = demo\n\temail = demo@example.invalid\n[commit]\n\tgpgsign = false\n[core]\n\thooksPath = nul\n[safe]\n\tdirectory = *\n");

const { chromium } = await import("playwright");
const { Sandbox, makeProject, git, sleep } = await import("./lib/sandbox.mjs");
const { Fleet } = await import("./lib/sim.mjs");

const NOW = Date.now(), MIN = 60000;
const SHOTS = ["window.png", "quick-phrases.png", "changes.png", "matrix.png", "map.png", "settings.png", "shortcuts.png"];
const STAGE = path.join(TMP, "shots");
const PHRASES = ["continue as recommended", "implement as recommended", "commit this",
  "run the tests and fix any failures", "explain the trade-offs before changing anything"];
// The hosts the Map may show: what this script names, nothing else.
const HOSTS = ["api.weather.gov", "github.com", "pypi.org", "build01", "nas"];
const id = () => "toolu_" + crypto.randomBytes(8).toString("hex");
const usage = { input_tokens: 2400, output_tokens: 350, cache_read_input_tokens: 42000, cache_creation_input_tokens: 900 };

let sb, fleet, asker, browser;
const failed = [];
let ok = false;
try {
  fs.mkdirSync(STAGE, { recursive: true });
  sb = new Sandbox("shots", { keep: KEEP, config: { quick: { phrases: PHRASES }, cross_session: { message: "direct" } } });
  // The projects where the pictures can show them.
  sb.projects = ROOT;
  sb.config.roots = [ROOT];
  ok = await run();
} catch (e) {
  console.error(e.stack || String(e));
} finally {
  // Each part on its own, so one failing leaves none of the rest behind.
  const step = async (what, fn) => { try { await fn(); } catch (e) { console.error(`cleanup: ${what}: ${e.message}`); } };
  if (browser) await step("browser", () => browser.close());
  if (fleet) await step("simulated sessions", () => fleet.stop());
  if (asker) await step("requester", () => asker.kill());
  if (sb) await step("dispatcher", () => sb.stop());
  if (!KEEP) {
    for (const d of made) {
      for (let i = 0; i < 10 && fs.existsSync(d); i++) {
        try { fs.rmSync(d, { recursive: true, force: true }); } catch { await sleep(500); }
      }
      if (fs.existsSync(d)) { console.error(`could not remove ${d}: remove it by hand`); process.exitCode = 1; }
    }
  } else console.log("kept", made.join(" and "));
}
if (!ok) process.exitCode = 1;

async function run() {
  // -- the demo projects ---------------------------------------------------------
  const weatherDir = weatherApi();
  const P = {
    weather: weatherDir,
    invoice: makeProject(ROOT, "invoice-parser"),
    docs: makeProject(ROOT, "docs-site"),
    mobile: makeProject(ROOT, "mobile-app"),
    homelab: makeProject(ROOT, "home-lab"),
    ledger: makeProject(ROOT, "ledger"),
    pipeline: makeProject(ROOT, "data-pipeline"),
  };

  await sb.start();
  fleet = new Fleet(sb, { workMs: [4000, 6000] });
  fleet.watchLaunches();
  // Turns the simulation runs by itself (a request, a Helper's answer coming
  // back) end with words that fit the demo rather than placeholder text, and
  // call no tools.
  const REPLIES = {
    "docs-site-9a": ["Added a CSV export section to the user guide: the columns, an example file, and how to open it in a spreadsheet."],
    "ledger-main": ["The plan review agrees with the approach and suggests streaming the rows rather than building the file in memory, so I've switched `export.py` to a generator.",
                    "Noted the Helper's answer. The tests are still being written; I'll run them when they land."],
  };
  const turn = fleet.assistantTurn.bind(fleet);
  fleet.assistantTurn = (s, o = {}) => turn(s, o.text ? o : { ...o, tools: 0, text: (REPLIES[s.name] || []).shift() || "Done." });

  // -- transcripts ---------------------------------------------------------------
  const call = (s, name, input, result, t, toolUseResult) => {
    const tid = id();
    fleet.append(s, { type: "assistant", message: { id: "msg_" + crypto.randomUUID(), type: "message", role: "assistant", model: s.model,
      content: [{ type: "tool_use", id: tid, name, input }], usage }, _t: t });
    const e = { type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: tid, content: result }] }, _t: t + 2000 };
    if (toolUseResult) e.toolUseResult = toolUseResult;
    fleet.append(s, e);
  };
  const say = (s, text, t) => fleet.append(s, { type: "assistant", message: { id: "msg_" + crypto.randomUUID(), type: "message", role: "assistant",
    model: s.model, content: [{ type: "text", text }], stop_reason: "end_turn", usage }, _t: t });
  const you = (s, text, t) => fleet.userTurn(s, text, t);
  const session = async (dir, name, model, build, extra = {}) => {
    const s = await fleet.addInteractive(dir, { name, model, history: 0, beat: false, ...extra });
    build(s);
    s.beat = true;
    fleet.beatLoop(s);
    return s;
  };

  const weather = await session(P.weather, "weather-api-7f", "claude-opus-5-5", s => {
    s.branch = "fix/forecast-cache";
    const t = NOW - 50 * MIN;
    you(s, "The forecast cache hands out yesterday's forecast for an hour after midnight. Find out why and fix it.", t);
    call(s, "Read", { file_path: path.join(s.cwd, "src", "forecast", "cache.py") }, "def get_forecast(lat, lon):\n    key = f\"forecast:{lat}:{lon}:{date.today()}\"", t + 20000);
    call(s, "Bash", { command: "pytest tests/test_forecast.py -q", description: "Run the forecast tests" }, "1 failed, 19 passed in 1.91s", t + 60000);
    say(s, "The key uses `date.today()`, our local date, but the provider rolls its day over at **UTC midnight**. Between our midnight and theirs, the key for \"today\" still points at the provider's yesterday, so the cache keeps serving it.", t + 90000);
    call(s, "Edit", { file_path: path.join(s.cwd, "src", "forecast", "cache.py"), old_string: "{date.today()}", new_string: "{provider_date(tz=UTC)}" }, "ok", t + 120000);
    call(s, "Bash", { command: "pytest tests/test_forecast.py -q", description: "Run the forecast tests" }, "20 passed in 1.84s", t + 160000);
    say(s, "Fixed and covered:\n\n- `cache.py` now builds the key from `provider_date(tz=UTC)`\n- a new test pins the clock at 01:00 UTC and checks the entry is fresh\n\nAll 20 forecast tests pass.", t + 200000);
  });
  const invoice = await session(P.invoice, "invoice-parser-2c", "claude-sonnet-5-5", s => {
    const t = NOW - 30 * MIN;
    you(s, "Clean out the old build and rebuild the PDF parser with the new fonts.", t);
    call(s, "Read", { file_path: path.join(s.cwd, "Makefile") }, "build: ...", t + 15000);
    say(s, "The old build folder holds the stale font cache, so I'll clear it and rebuild.", t + 40000);
  });
  const docs = await session(P.docs, "docs-site-9a", "claude-sonnet-5-5", s => {
    const t = NOW - 40 * MIN;
    you(s, "Publish the changelog page for 0.4.0, then check the docs build every weekday morning.", t);
    call(s, "Bash", { command: "npm run build && npm run publish", description: "Build and publish the site" }, "published 214 pages", t + 60000);
    call(s, "CronCreate", { cron: "0 9 * * 1-5", recurring: true, prompt: "Build the docs and report any broken links" }, "Scheduled 3f9a21c0",
      t + 90000, { id: "3f9a21c0", humanSchedule: "0 9 * * 1-5", recurring: true, durable: false, nextFireAt: NOW + 15 * 3600 * 1000 });
    say(s, "Published the changelog page and the 0.4.0 notes. A job now builds the docs at 09:00 every weekday and reports broken links.", t + 100000);
  });
  const mobile = await session(P.mobile, "mobile-app-e1", "claude-opus-5-5", s => {
    const t = NOW - 70 * MIN;
    you(s, "Watch the release build and tell me when it is on TestFlight.", t);
    say(s, "The release build is running; I'm following its log until it uploads.", t + 30000);
  });
  const homelab = await session(P.homelab, "home-lab-3b", "claude-haiku-5-5", s => {
    const t = NOW - 90 * MIN;
    you(s, "Check last night's backups and prune anything older than 30 days.", t);
    call(s, "Bash", { command: "restic snapshots --compact", description: "List the backup snapshots" }, "48 snapshots", t + 30000);
    say(s, "All 14 hosts backed up last night. Pruned 9 snapshots older than 30 days; 39 remain, 212 GB.", t + 60000);
  });
  const pipeline = await session(P.pipeline, "data-pipeline-4d", "claude-sonnet-5-5", s => {
    const t = NOW - 120 * MIN;
    you(s, "Backfill the November partitions.", t);
    say(s, "Backfill finished: 1,204 partitions written, none skipped.", t + 90000);
  });
  // The ledger session runs on a small process of its own that sends its
  // requests: the dispatcher reads who asks off the connection's process. (Not
  // this one: the browser is this process's child, and its real connections
  // would show as the session's hosts.)
  asker = spawn(process.execPath, ["-e", `
    require("readline").createInterface({ input: process.stdin }).on("line", async l => {
      const { url, body } = JSON.parse(l);
      try { const r = await fetch(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
            console.log(JSON.stringify(await r.json())); }
      catch (e) { console.log(JSON.stringify({ error: String(e) })); }
    });`], { stdio: ["pipe", "pipe", "inherit"] });
  const answers = [];
  let buf = "";
  asker.stdout.on("data", d => {
    buf += d;
    let i;
    while ((i = buf.indexOf("\n")) >= 0) { answers.push(buf.slice(0, i)); buf = buf.slice(i + 1); }
  });
  const ask = async (p, body) => {
    const n = answers.length;
    asker.stdin.write(JSON.stringify({ url: sb.url + p, body }) + "\n");
    for (let t = 0; t < 150 && answers.length === n; t++) {
      if (asker.exitCode !== null) throw new Error("the requester process ended");
      await sleep(100);
    }
    if (answers.length === n) throw new Error(`no answer to ${p} in 15 s`);
    return JSON.parse(answers[n]);
  };
  const ledger = await session(P.ledger, "ledger-main", "claude-opus-5-5", s => {
    you(s, "Implement the CSV export for the monthly statements.", NOW - 20 * MIN);
    say(s, "The export is in `ledger/export.py`. I've asked for a plan review and for tests.", NOW - 18 * MIN);
  }, { holder: { pid: asker.pid, on: (e, f) => asker.on(e, f), kill: () => asker.kill() } });

  // States: working, needs you, complete.
  fleet.runTurn(weather, "Good. Also add a metric for cache hits and misses so we can see this next time.", { workMs: 20 * MIN, tools: 0 });
  fleet.runTurn(mobile, "Keep watching it.", { workMs: 20 * MIN, tools: 0 });
  await sleep(1500);
  fleet.park(invoice, "Bash", { command: "rm -rf build && make all" }, { waitS: 1800 });

  // -- the window -----------------------------------------------------------------
  browser = await chromium.launch({ channel: "chrome", headless: !flag("--headed") });
  const ctx = await browser.newContext({ viewport: { width: 1478, height: 902 }, colorScheme: "dark" });
  const page = await ctx.newPage();
  const shot = async (p, name, opts = {}) => { await p.screenshot({ path: path.join(STAGE, name), ...opts }); console.log("took", name); };
  const tile = sid => `#sessions .s[data-k="${sid}"]`;
  // One picture's steps; a failure is noted, pictured as it stood, and the rest go on.
  const attempt = async (name, fn, p = page) => {
    try { await fn(); }
    catch (e) {
      failed.push(name);
      console.error(`${name}: ${e.message.split("\n")[0]}`);
      fs.mkdirSync(FAILED, { recursive: true });
      await p.screenshot({ path: path.join(FAILED, `${name}.png`) }).catch(() => {});
    }
  };

  await page.goto(sb.url + "/");
  await page.waitForFunction(n => document.querySelectorAll("#sessions .s").length >= n, 7, { timeout: 30000 });

  // Helpers, from the window (which names whom it starts for): the plan
  // review has answered, the tests are still being written. And a request.
  const post = (p, body) => page.evaluate(([p, b]) => post(p, b), [p, body]);
  const answer = { type: "result", subtype: "success", is_error: false, num_turns: 3, total_cost_usd: 0.04,
    result: "The plan is sound. Stream the rows rather than building the file in memory." };
  fs.writeFileSync(path.join(sb.bin, "print.out"), JSON.stringify(answer));
  const h1 = await post("/api/helper", { model: "sonnet", brief: "Review the CSV export plan.", access: "none", parent: ledger.sid, cwd: P.ledger, title: "review the export plan" });
  if (!h1 || !h1.ok) throw new Error("the first Helper did not start: " + JSON.stringify(h1));
  await sleep(3000);
  fs.writeFileSync(path.join(sb.bin, "print.delay_ms"), String(30 * MIN));
  const h2 = await post("/api/helper", { model: "haiku", brief: "Write tests for the CSV export.", access: "read", parent: ledger.sid, cwd: P.ledger, title: "write the export tests" });
  if (!h2 || !h2.ok) throw new Error("the second Helper did not start: " + JSON.stringify(h2));
  const q = await ask("/api/x/send", { to: "docs-site-9a", text: "Add the CSV export to the user guide." });
  if (!q.id || ["rejected", "failed", "expired"].includes(q.state) || q.error) throw new Error("the request was refused: " + JSON.stringify(q));
  // The Helpers' own sessions start a few seconds later, and the window
  // follows a session it saw start: let them settle before picking one.
  await page.waitForFunction(n => document.querySelectorAll("#sessions .s").length >= n, 9, { timeout: 30000 });
  // The Helpers' sessions, oldest first: the first has answered, the second works on.
  const mine = new Set([weather, invoice, docs, mobile, homelab, pipeline, ledger].map(s => s.sid));
  const helpers = [...fleet.sessions.values()].filter(s => !mine.has(s.sid));
  if (helpers.length !== 2) throw new Error(`expected two Helper sessions, found ${helpers.length}`);
  say(helpers[0], answer.result, Date.now());
  fleet.runTurn(helpers[1], "Write tests for the CSV export.", { workMs: 30 * MIN });
  await sleep(5000);

  // The hosts they reach: what their tool calls named (the hook reads `net`).
  // Reached just before the Map is pictured: Network shows the last 30 s.
  const reach = async (s, tool, input, net, { open = false } = {}) => {
    const tid = id();
    await fleet.hook("PreToolUse", s, { tool_name: tool, tool_input: input, tool_use_id: tid, net });
    if (!open) await fleet.hook("PostToolUse", s, { tool_name: tool, tool_input: input, tool_use_id: tid, tool_response: {} });
  };
  const reachAll = async () => {
    await reach(weather, "WebFetch", { url: "https://api.weather.gov/points/51.5,-0.1" }, [{ kind: "web", host: "api.weather.gov", via: "WebFetch" }]);
    await reach(weather, "Bash", { command: "git push origin fix/forecast-cache" }, [{ kind: "git", host: "github.com", port: 22, via: "git push" }]);
    await reach(weather, "Bash", { command: "pip install freezegun" }, [{ kind: "pkg", host: "pypi.org", via: "pip install" }]);
    await reach(ledger, "Bash", { command: "ssh build01 make statements" }, [{ kind: "ssh", host: "build01", port: 22, via: "ssh" }], { open: true });
    await reach(homelab, "Bash", { command: "ssh nas restic check" }, [{ kind: "ssh", host: "nas", port: 22, via: "ssh" }]);
  };

  // The main window: the working session's conversation.
  await attempt("window", async () => {
    await page.click(tile(weather.sid));
    await page.waitForFunction(() => /provider rolls its day over/.test(document.querySelector("#log")?.innerText || ""), null, { timeout: 15000 });
    await page.evaluate(() => { const l = document.querySelector("#log"); if (l) l.scrollTop = l.scrollHeight; });
    await sleep(2500);
    await shot(page, "window.png");
  });

  // Quick phrases over the prompt box.
  await attempt("quick-phrases", async () => {
    await page.click("#prompt");
    await page.keyboard.press("Control+Space");
    await page.waitForSelector("#quickbox:not([hidden])", { timeout: 5000 });
    await sleep(500);
    await shot(page, "quick-phrases.png");
    await page.keyboard.press("Escape");
  });

  // The Changes tab.
  await attempt("changes", async () => {
    await page.click(tile(weather.sid));
    await sleep(1000);
    await page.selectOption("#tabpick", "changes");
    await page.waitForFunction(() => /forecast\/cache\.py/.test(document.querySelector("#changes")?.innerText || ""), null, { timeout: 20000 });
    await sleep(800);
    await shot(page, "changes.png");
    await page.selectOption("#tabpick", "log");
  });

  // The Chat Matrix.
  await attempt("matrix", async () => {
    await page.click("#matrixbtn");
    await page.waitForFunction(() => document.querySelectorAll("#matrixview #grid .tile").length >= 6, null, { timeout: 20000 });
    await sleep(2500);
    await shot(page, "matrix.png");
  });

  // The Task Map, nothing picked: every row at full strength. It must show
  // the staged hosts and nothing else (no address this machine reached).
  await attempt("map", async () => {
    await reachAll();
    await page.click("#mapbtn");
    await page.waitForFunction(() => document.querySelectorAll("#mapcanvas .mcard").length >= 4, null, { timeout: 30000 });
    await page.setViewportSize({ width: 1478, height: 1180 });
    await sleep(6000);
    const shown = await page.evaluate(() => [...document.querySelectorAll("#mapcanvas .mcard.mnet:not(.g-sched):not(.more) b")].map(b => b.textContent.trim()));
    const odd = shown.filter(h => !HOSTS.includes(h));
    if (odd.length) throw new Error("the Map shows hosts this script did not stage: " + odd.join(", "));
    if (HOSTS.some(h => !shown.includes(h))) throw new Error("the Map lacks staged hosts; it shows " + shown.join(", "));
    if (!(await page.locator("#mapcanvas path.req").count())) throw new Error("the Map shows no request line");
    await shot(page, "map.png");
    await page.setViewportSize({ width: 1478, height: 902 });
  });

  // Settings: Quick phrases, and the keyboard shortcuts.
  const set = await ctx.newPage();
  await attempt("settings", async () => {
    await set.setViewportSize({ width: 800, height: 722 });
    await set.goto(sb.url + "/settings");
    await set.getByText("Quick phrases", { exact: true }).first().click();
    await set.waitForSelector("text=Phrases", { timeout: 15000 });
    await sleep(500);
    await shot(set, "settings.png");
  }, set);
  await attempt("shortcuts", async () => {
    await set.setViewportSize({ width: 800, height: 902 });
    await set.getByText("Keyboard shortcuts", { exact: true }).first().click();
    await sleep(500);
    await shot(set, "shortcuts.png");
  }, set);

  // All or none: a half-refreshed set is not published.
  const missing = SHOTS.filter(n => !fs.existsSync(path.join(STAGE, n)));
  if (failed.length || missing.length) {
    console.error(`not copied to ${OUT}: failed ${failed.join(", ") || "-"}; missing ${missing.join(", ") || "-"} (see ${FAILED})`);
    return false;
  }
  fs.mkdirSync(OUT, { recursive: true });
  for (const n of SHOTS) fs.copyFileSync(path.join(STAGE, n), path.join(OUT, n));
  console.log(`${SHOTS.length} screenshots in ${OUT}`);
  return true;
}

// The weather-api project: a fix on a branch, not yet committed, for the
// Changes tab.
function weatherApi() {
  const dir = makeProject(ROOT, "weather-api", { files: 2, commits: 2 });
  const w = (p, s) => { fs.mkdirSync(path.dirname(path.join(dir, p)), { recursive: true }); fs.writeFileSync(path.join(dir, p), s); };
  w("src/forecast/cache.py", `from datetime import date

from .provider import fetch_forecast
from .store import CACHE


def get_forecast(lat, lon):
    key = f"forecast:{lat}:{lon}:{date.today()}"
    hit = CACHE.get(key)
    if hit is not None:
        return hit
    data = fetch_forecast(lat, lon)
    CACHE.set(key, data, ttl=6 * 3600)
    return data
`);
  w("src/metrics.py", `from prometheus_client import Counter\n`);
  w("tests/test_forecast.py", `from src.forecast.cache import get_forecast


def test_forecast_cached(cache):
    get_forecast(51.5, -0.1)
    assert len(cache.keys()) == 1
`);
  git(dir, "add", "-A"); git(dir, "commit", "-qm", "forecast cache");
  git(dir, "checkout", "-qb", "fix/forecast-cache");
  w("src/forecast/cache.py", `from datetime import UTC

from .provider import fetch_forecast
from .provider import provider_date
from .store import CACHE
from ..metrics import METRICS


def get_forecast(lat, lon):
    # The provider rolls its day over at UTC midnight, not ours.
    key = f"forecast:{lat}:{lon}:{provider_date(tz=UTC)}"
    hit = CACHE.get(key)
    if hit is not None:
        METRICS.cache_hits.inc()
        return hit
    METRICS.cache_misses.inc()
    data = fetch_forecast(lat, lon)
    CACHE.set(key, data, ttl=6 * 3600)
    return data
`);
  w("src/metrics.py", `from prometheus_client import Counter


class METRICS:
    cache_hits = Counter("forecast_cache_hits", "forecast cache hits")
    cache_misses = Counter("forecast_cache_misses", "forecast cache misses")
`);
  w("tests/test_forecast.py", `from freezegun import freeze_time

from src.forecast.cache import get_forecast


def test_forecast_cached(cache):
    get_forecast(51.5, -0.1)
    assert len(cache.keys()) == 1


@freeze_time("2026-12-15 01:00:00", tz_offset=0)
def test_key_follows_the_provider_day(cache):
    get_forecast(51.5, -0.1)
    assert cache.keys() == ["forecast:51.5:-0.1:2026-12-15"]
`);
  return dir;
}
