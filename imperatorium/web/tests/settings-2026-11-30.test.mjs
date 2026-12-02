// Settings' controls for what only the command line did (2026-11-30,
// docs/cli-only-tasks.md): the service's parts, dictation's files, a
// remote machine's removal, a rollback or one version, the event log.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SETTINGS_SCRIPT, SETTINGS_CSS, ESC, between, evalJson, cat, assertIn, assertNotIn } from "./load.mjs";

const fn = name => between(SETTINGS_SCRIPT, `function ${name}(`, "\n}\n") + "\n}\n";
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

describe("Wiring", () => {
  it("each new part is drawn in its section and read when first opened", () => {
    for (const s of ['sec.id === "voice" ? voiceFilesHtml()', 'sec.id === "updates" ? updatesHtml() + updateMoreHtml()',
                     'sec.id === "service" ? serviceHtml()', 'sec.id === "events" ? eventsHtml()']) assertIn(s, SETTINGS_SCRIPT);
    assertIn("const onShow = {service: drawService, events: drawEvents, voice: () => drawVoiceFiles(false), providers: drawProviders};",
             SETTINGS_SCRIPT);
    assertIn("if (onShow[id] && !shownOnce.has(id))", fn("showCat"));
  });

  it("removing a machine and changing the version ask first, and go to the dispatcher", () => {
    for (const s of ['post("/api/remote/remove", {host, purge})', 'run({rollback: true}, "Rolling back to")',
                     'run({version: want}, "Installing")', 'post("/api/voice/fetch"', 'post("/api/service", {op, part})',
                     'get("/api/events")', "`Remove ${h}? Its hooks come off it and it leaves config.json.`"]) assertIn(s, SETTINGS_SCRIPT);
    assertNotIn("<code>imperatorium update --rollback</code> puts back", SETTINGS_SCRIPT);
    assert.equal(/\bconfirm\(/.test(SETTINGS_SCRIPT), false, "no browser confirm(): confirmIn asks in place");
  });

  it("rows without a setting still turn up in Find", () => {
    assertIn('.f[data-key], .f[data-find]', fn("findSettings"));
    assertIn("#set .ask{", SETTINGS_CSS);
  });
});
