// Settings: sections, dictation, the event log, service, preview build, guards and the shared formatters.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SETTINGS_SCRIPT, ESC, between, fnIn, evalJson, cat, assertIn, assertNotIn, SETTINGS_CSS, SCRIPT,
  FORMATTERS, MATRIX_SCRIPT, TASKMAP, j,
} from "./load.mjs";

const fn = name => fnIn(SETTINGS_SCRIPT, name);

const run = (parts, expr) => evalJson(cat(ESC, "\n", ...parts, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

describe("ServiceSection", () => {
  const SVC = [between(SETTINGS_SCRIPT, "const PART_NAMES", "function serviceHtml("), fn("partRunning"), fn("serviceRows")];
  const parts = [
    {part: "dispatcher", unit: "ImperatoriumDispatcher", state: "Running", installed: true},
    {part: "streamdeck", unit: "ImperatoriumStreamDeck", state: "Disabled", installed: true},
    {part: "hotkey", unit: "ImperatoriumHotkey", state: "not registered", installed: false},
  ];

  it("reads schtasks, systemd and launchd words for running", () => {
    for (const s of ["Running", "active", "loaded"]) assert.equal(run(SVC, `partRunning(${JSON.stringify(s)})`), true, s);
    for (const s of ["Ready", "Disabled", "inactive", "not loaded", "", null]) assert.equal(run(SVC, `partRunning(${JSON.stringify(s)})`), false, String(s));
  });

  it("the dispatcher restarts or stops, never starts; a stopped part starts; a missing one has no buttons", () => {
    const html = run(SVC, `serviceRows({ok: true, can_control: true, parts: ${JSON.stringify(parts)}})`);
    assertIn('data-svc="restart" data-part="dispatcher"', html);
    assertIn('data-svc="stop" data-part="dispatcher"', html);
    assertNotIn('data-svc="start" data-part="dispatcher"', html);
    assertIn('data-svc="start" data-part="streamdeck"', html);
    assertNotIn('data-part="hotkey"', html);
    assertIn("not installed", html);
    assertNotIn("disabled", html.replace("- disabled", ""));
  });

  it("a dispatcher the service does not run shows the state but controls nothing", () => {
    const html = run(SVC, `serviceRows({ok: true, can_control: false, parts: ${JSON.stringify(parts)}})`);
    assertIn('data-part="dispatcher" disabled', html);
    assertIn("imperatorium start|stop|restart", html);
  });

  it("stopping the dispatcher or everything asks first", () => {
    const wire = fn("wireService");
    assertIn('op === "stop" && (part === "dispatcher" || part === "all")', wire);
    assertIn("confirmIn(b,", wire);
  });
});

describe("DictationFiles", () => {
  it("lists the worker and each model, missing ones with their size", () => {
    const html = run([between(SETTINGS_SCRIPT, "const mb = ", "\n"), "\n", fn("voiceRows")],
      `voiceRows({ok: true, worker: "C:/x/imperatorium-voice.exe", worker_ok: false, vulkan_missing: false, models_dir: "C:/m",
        models: [{file: "ggml-small.bin", ok: true, known: true, bytes: 1}, {file: "ggml-large-v3-turbo.bin", ok: false, known: true, bytes: 1624555275},
                 {file: "ggml-odd.bin", ok: false, known: false}]})`);
    assertIn('<li class="miss"><b>missing</b> worker', html);
    assertIn('<li class="ok"><b>ok</b> ggml-small.bin</li>', html);
    assertIn("ggml-large-v3-turbo.bin <span class=\"help\">1549 MB", html);
    assertIn("not one this version can download", html);
  });
});

describe("EventLog", () => {
  it("each event is when, kind and what it was about", () => {
    const now = Date.UTC(2026, 10, 30, 12);
    const cells = run([fn("eventCells")],
      `[eventCells({at: ${now / 1000 - 60}, kind: "dispatch", summary: "sent"}, ${now}),` +
      ` eventCells({at: ${now / 1000 - 86400 * 3}, kind: "spawn", project: "alpha"}, ${now}),` +
      ` eventCells({at: ${now / 1000}, cwd: "C:/w"}, ${now})]`);
    assert.deepEqual(cells.map(c => c.slice(1)), [["dispatch", "sent"], ["spawn", "alpha"], ["", "C:/w"]]);
    assert.ok(cells[1][0].length > cells[0][0].length, "an older day carries its date");
  });
});

describe("PreviewBuild", () => {
  const body = () => between(SETTINGS_SCRIPT, "function agoText(", "async function drawUpdates(");
  const run = (code) => evalJson(cat(ESC, "\n", body(), "\n", code));

  it("the release line no longer names a channel, and says what an update is installing", () => {
    const [up, going] = run(cat(
      "process.stdout.write(JSON.stringify([",
      " updateLine({ok: true, current: '0.4.0', check: true, checked_at: 100, newer: false}, 160).text,",
      " updateLine({ok: true, current: '0.4.0', applying: 1, applying_to: '0.5.0-preview.1', latest: '0.4.1'}, 0).text]));"));
    assert.equal(up, "Imperatorium 0.4.0 · up to date (checked 1 min ago)");
    assert.equal(going, "Imperatorium 0.4.0 · updating to 0.5.0-preview.1…");
  });

  it("the preview line: unchecked, found, current, older, failed, no build here", () => {
    const lines = run(cat(
      "const d = (current, preview) => ({ok: true, current, preview});",
      "process.stdout.write(JSON.stringify([",
      " previewLine(d('0.4.0'), 0),",
      " previewLine(d('0.5.0-preview.1'), 0),",
      " previewLine(d('0.4.0', {checked_at: 10, newer: true, latest: '0.5.0-preview.2', installable: true}), 20),",
      " previewLine(d('0.5.0-preview.2', {checked_at: 10, newer: false, latest: '0.5.0-preview.2'}), 20),",
      " previewLine(d('0.5.0', {checked_at: 10, newer: false, latest: '0.5.0-preview.2'}), 20),",
      " previewLine(d('0.4.0', {checked_at: 10, error: 'offline'}), 20),",
      " previewLine(d('0.4.0', {checked_at: 10, newer: true, latest: '0.5.0-preview.2', installable: false}), 20)]));"));
    assert.deepEqual(lines.map(l => l.bad), [false, false, false, false, false, true, false]);
    assertIn("never offers a preview", lines[0].text);
    assertIn("This is a preview build", lines[1].text);
    assert.equal(lines[2].text, "Preview 0.5.0-preview.2 is available (checked 10s ago)");
    assertIn("You are on the newest preview, 0.5.0-preview.2", lines[3].text);
    assertIn("is not newer than this version", lines[4].text);
    assert.equal(lines[5].text, "The check 10s ago failed: offline");
    assertIn("no build for this machine", lines[6].text);
  });

  it("the buttons ask for a preview by hand, and the badge still only shows a release", () => {
    for (const needle of ['id="prevcheck"', 'id="prevapply"', 'postUpdate("/api/update/check", {preview: true})',
                          'postUpdate("/api/update/apply", preview ? {preview: true} : {})',
                          // Since 2026-11-30 the window rolls back itself.
                          "Roll back (below) puts back the binary it replaced"]) {
      assertIn(needle, SETTINGS_SCRIPT);
    }
    assertNotIn("d.channel", SETTINGS_SCRIPT);
    // the preview's notes wrap like the release's, not widening the pane
    assertIn("#set #updnotes,#set #prevnotes{white-space:pre-wrap;", SETTINGS_CSS);
    // the window script's badge reads the release answer, not d.preview.
    assertIn("d.check && d.newer && !d.applying", SCRIPT);
    assertNotIn("preview", between(SCRIPT, "async function showUpdate(", "showUpdate();"));
  });
});

describe("DictationLinksAndGuards", () => {
  it("dictation has a deadline, a catch and the window header", () => {
    const body = between(SCRIPT, 'let data;\n    try {\n      // Like post()', 'if (!data.ok){ $("#say")');
    assertIn('timed("/api/transcribe"', body);
    assertIn("TRANSCRIBE_MS", body);
    assertIn('"X-Imperatorium-Window": windowToken()', body);
    assertIn("catch (e)", body);
    assertIn("transcription failed", body);
    assertNotIn("await fetch(", body);
  });
  it("opens only http(s) addresses, and with noopener", () => {
    const pure = between(SCRIPT, "const webUrl =", "async function retryHosts");
    const got = evalJson(cat(pure.replace("function openWeb(u){", "function openWeb(u, window = {open: (...a) => opened.push(a)}){"),
      "\nvar opened = [];", // eslint-disable-line
      "\nprocess.stdout.write(JSON.stringify([webUrl('https://github.com/x/pull/1'), webUrl('javascript:alert(1)'), webUrl(null), webUrl('HTTP://a.b')]));"));
    assert.deepEqual(got, ["https://github.com/x/pull/1", "", "", "HTTP://a.b"]);
    assertIn('window.open(webUrl(u), "_blank", "noopener")', pure);
    assertNotIn('window.open(el.dataset.url, "_blank")', SCRIPT);
  });
  it("a conversation answer with no items list does not throw", () => {
    assertIn("data.error && !(data.items && data.items.length)", SCRIPT);
    assertIn("if (!Array.isArray(data.items)) return;", SCRIPT);
  });
  it("the changes view repaints when the diff text changes at the same length", () => {
    const hash = between(SCRIPT, "function textHash", "// Line comments on the diff");
    const [a, b, c, e] = evalJson(cat(hash, "process.stdout.write(JSON.stringify([textHash('+a\\n'), textHash('+b\\n'), textHash('+a\\n'), textHash(null)]));"));
    assert.notEqual(a, b);
    assert.equal(a, c);
    assert.equal(e, "0:" + e.split(":")[1]);
    assertIn("textHash(d.diff)", SCRIPT);
  });
  it("a failed timeline fetch says 'no timelines' only for a 404 and keeps the last chart", () => {
    const f = between(SCRIPT, "function timelineFailure", "async function loadTimeline");
    const good = {ok: true, points: [1]};
    const got = evalJson(cat(f, `process.stdout.write(JSON.stringify([
      timelineFailure(new Error(404), ${j(good)}), timelineFailure(new Error(404), null),
      timelineFailure(new Error(500), ${j(good)}), timelineFailure(Object.assign(new Error("x"), {down: true}), ${j(good)}),
      timelineFailure(new Error(500), null), timelineFailure(new Error(500), {ok: false})]));`));
    assert.match(got[0].error, /does not draw timelines/);
    assert.match(got[1].error, /does not draw timelines/);
    assert.equal(got[2], null);
    assert.equal(got[3], null);
    assert.match(got[4].error, /could not read the timeline/);
    assert.match(got[5].error, /could not read the timeline/);
  });
});

describe("SettingsGuards", () => {
  const pure = between(SETTINGS_SCRIPT, "const POLL_RETRIES", "async function followAdd");
  it("a failed poll backs off and stops after ten tries", () => {
    const got = evalJson(cat(pure, "process.stdout.write(JSON.stringify([1, 2, 3, 4, 5, 10, 11].map(pollBackoff)));"));
    assert.deepEqual(got, [2000, 4000, 8000, 15000, 15000, 15000, null]);
  });
  it("what was typed while a save was away is told from what was sent", () => {
    const f = between(SETTINGS_SCRIPT, "const typedSince", "const readAll");
    const got = evalJson(cat(f, `process.stdout.write(JSON.stringify([
      typedSince({a: "1", b: true, c: "x"}, {a: "1", b: false, c: "xy"}), typedSince({a: "1"}, {a: "1"})]));`));
    assert.deepEqual(got, [{b: false, c: "xy"}, {}]);
  });
  it("Ctrl+S while a save is in flight is ignored, and typed fields survive the redraw", () => {
    assertIn("async function save(){\n  if (saving) return;", SETTINGS_SCRIPT);
    const body = between(SETTINGS_SCRIPT, "async function saveNow", "// A new dispatcher holds");
    assert.ok(body.indexOf("typedSince(sent, readAll())") < body.indexOf("draw(d);\n  for (const f"));
  });
});

describe("Formatters", () => {
  const run = (expr) => evalJson(cat(FORMATTERS, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  it("say a count of tokens one way everywhere", () => {
    assert.deepEqual(run("[0, 950, 1500, 12900, 3400000, 12e6, 1.2e9, null, undefined].map(n => fmtTokens(n))"),
      ["0", "950", "1.5k", "13k", "3.4M", "12M", "1.2B", "0", "0"]);
    assert.deepEqual(run("[fmtTokens(null, ''), fmtTokens(undefined, '–')]"), ["", "–"]);
  });
  it("say money one way, with a fine and an estimated form", () => {
    assert.deepEqual(run("[fmtMoney(0.5), fmtMoney(27.756), fmtMoney(189.56), fmtMoney('x'), fmtMoney(null)]"),
      ["$0.50", "$27.76", "$190", "", ""]);
    assert.deepEqual(run("[fmtMoney(0.1234, {fine: true}), fmtMoney(1.5, {fine: true}), fmtMoney(0.1234, {est: true, fine: true})]"),
      ["$0.123", "$1.50", "~$0.123"]);
  });
  it("say a duration in its default, minutes, age and gap forms", () => {
    assert.deepEqual(run("[0, 45, 90, 3700, 90000].map(s => fmtDuration(s))"), ["0s", "45s", "2m", "1h 2m", "1d 1h"]);
    assert.deepEqual(run("[0, 100, 3700].map(s => fmtDuration(s, {style: 'minutes'}))"), ["0m", "2m", "1h 2m"]);
    assert.deepEqual(run("[5, 100, 7300, 100000].map(s => fmtDuration(s, {style: 'age'}))"), ["5s", "1m", "2h", "27h"]);
    assert.deepEqual(run("[100, 7300, 200000].map(s => fmtDuration(s, {style: 'gap'}))"), ["2m", "2h", "2d"]);
    assert.deepEqual(run("[fmtDuration(null), fmtDuration(null, {none: '–'}), fmtDuration(-5)]"), ["", "–", "0s"]);
  });
  it("say a clock time in the zone asked for", () => {
    const t = Date.parse("2026-11-15T19:05:00Z") / 1000;
    const got = run(`[clock(${t}, {zone: "utc"}), clock(${t}, {bare: true, zone: "utc"}), clock(${t}, {zone: "both"}), clock(${t}), clock(${t}, {bare: true}), clock("x")]`);
    assert.equal(got[0], "19:05 UTC");
    assert.equal(got[1], "19:05");
    assert.match(got[2], / · 19:05 UTC$/);
    assert.equal(got[3], got[2].split(" · ")[0]);
    assert.match(got[4], /^\d\d:\d\d$/);
    assert.equal(got[5], "");
  });
  it("name a folder, or say what to when there is none", () => {
    assert.deepEqual(run(`[folder("C:\\\\code\\\\app\\\\"), folder("/a/b"), folder(""), folder(null, "")]`),
      ["app", "b", "(no folder)", ""]);
  });
  it("are the only ones: the panels' own copies are gone", () => {
    const all = SCRIPT + MATRIX_SCRIPT + SETTINGS_SCRIPT + TASKMAP;
    for (const gone of ["function kfmt", "const fmtC =", "const fmtCost", "const fmtDur =", "const fmtGap", "function span(", "const dollars = v",
      "const usd =", "function tok(", "const hhmm", "const money =", "function count(", "function project(", "const attr =", "const until ="])
      assertNotIn(gone, all);
  });
});

describe("TimesShownIn", () => {
  const timesJs = between(SETTINGS_SCRIPT, "const TIME_ZONES", "function wireTimes(");

  it("Settings > Chat offers Local, UTC and Local + UTC, as stored in this browser", () => {
    const html = (stored) => evalJson(cat(
      ESC, "\nconst localStorage = {getItem: () => ", j(stored), "};\n", timesJs,
      "process.stdout.write(JSON.stringify(timesHtml()));"));
    const none = html(null);
    assertIn('<option value="local" selected>Local</option><option value="utc">UTC</option><option value="both">Local + UTC</option>', none);
    assertIn('<option value="both" selected>Local + UTC</option>', html("both"));
    assertIn('data-find="chat.times', none);
  });
});
