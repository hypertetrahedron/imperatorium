// The 2026-12-12 code review's window changes: one set of formatters, the
// Times shown in setting reaching the timeline, and the small robustness
// fixes (dictation, links, a missing items list, the changes view's
// signature, a failed timeline fetch, Ctrl+S while saving, capped retries).
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SHARED, SCRIPT, MATRIX_SCRIPT, SETTINGS_SCRIPT, TASKMAP, between, evalJson, cat, j, assertIn, assertNotIn,
} from "./load.mjs";

const FORMATTERS = between(SHARED, "// -- formatters", "// -- end formatters");
const run = (expr) => evalJson(cat(FORMATTERS, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

describe("Formatters", () => {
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
  it("the timeline's clock follows the setting instead of a constant", () => {
    assertNotIn("let tzLocal = true", SCRIPT);
    assertIn('const tzLocal = () => timeZone !== "utc";', SCRIPT);
    assertIn("return tzLocal()", SCRIPT);
    assertIn("clock(ms / 1000, {bare: true, zone: timeZone})", SCRIPT);
    // and a change in Settings redraws it
    assertIn('timeZone = zoneOf(e.newValue);\n  if (showTimes) drawLog();\n  drawTimeline();', SCRIPT);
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
    assertNotIn("d.diff.length", SCRIPT);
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
  it("Retry now reloads the chat directly rather than clearing its signature", () => {
    assertIn("setTimeout(() => { loadHosts(); reloadLog(); }, 1500);", SCRIPT);
    assertIn('function reloadLog(){ lastSig = ""; loadLog(true); }', SCRIPT);
  });
});

describe("SettingsGuards", () => {
  const pure = between(SETTINGS_SCRIPT, "const POLL_RETRIES", "async function followAdd");
  it("a failed poll backs off and stops after ten tries", () => {
    const got = evalJson(cat(pure, "process.stdout.write(JSON.stringify([1, 2, 3, 4, 5, 10, 11].map(pollBackoff)));"));
    assert.deepEqual(got, [2000, 4000, 8000, 15000, 15000, 15000, null]);
    assertIn("followAdd(tries + 1)", SETTINGS_SCRIPT);
    assertIn("followJob(kind, pre, onDone, tries + 1)", SETTINGS_SCRIPT);
    assertIn("stopped waiting: the dispatcher did not answer", SETTINGS_SCRIPT);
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
