// Permission modes kept and changeable (2026-12-03, user report: a bypass
// session switched to another provider's model came back in a mode that
// asks, and sat unattended). The dispatcher passes a session's own mode on
// every restart (rust: spawn::start_mode); the window shows the mode, says
// when a restart changed it, lets the switch sheet and a mode picker choose
// one, and starts quick new sessions in the mode New session last used.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, ESC, between, evalJson, cat, assertIn, renderShell } from "./load.mjs";

const MODES = between(SCRIPT, "const MODE_WORD =", "\n// Pure: the panel's HTML");
const SWITCH = between(SCRIPT, "// Pure: the mode list for a switch", "\n// A model another provider serves");
const RESTART = between(SCRIPT, "// Pure: what a restart's reply adds", "\n// The mode picker's choice");
const PROV = between(SCRIPT, "// Pure: the mode a provider's sessions start in", "\n// The provider of the model New Session");
const run = expr => evalJson(cat(ESC, "\n", MODES, "\n", SWITCH, "\n", RESTART, "\n", PROV,
  "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

describe("Modes", () => {
  it("knows a session's mode from its row first, then its status panel", () => {
    assert.deepEqual(run(`[modeOf({permission_mode: "plan"}, {permission_mode: "auto"}), modeOf({}, {permission_mode: "auto"}),
                           modeOf({}, null), modeOf(null, null)]`), ["plan", "auto", "", ""]);
  });

  it("badges only the modes that ask nobody", () => {
    const b = run(`[modeBadge("bypassPermissions", "hb mode"), modeBadge("dontAsk", "x"), modeBadge("auto", "x"),
                    modeBadge("acceptEdits", "x"), modeBadge("default", "x"), modeBadge("", "x")]`);
    assertIn('<span class="hb mode" title="permission mode: bypass permissions - it goes on without asking you">bypass</span>', b[0]);
    assertIn(">don't ask<", b[1].replaceAll("&#39;", "'"));
    assertIn(">auto<", b[2]);
    assert.deepEqual(b.slice(3), ["", "", ""]);
  });

  it("notes a restart that changed the mode, and only then", () => {
    assert.deepEqual(run(`[modeNote("bypassPermissions", "acceptEdits"), modeNote("plan", "plan"),
                           modeNote("", "plan"), modeNote("plan", null)]`),
      ["now in accept edits (was bypass permissions)", "", "", ""]);
    assert.deepEqual(run(`[restartWords({permission_mode: "plan", was_mode: "bypassPermissions"}),
                           restartWords({permission_mode: "bypassPermissions", was_mode: "bypassPermissions"}),
                           restartWords({}), restartWords({copy: "ab12"})]`),
      [", now in plan mode (was bypass permissions)", " in bypass permissions", "",
       " - as a copy, ab12: a background session keeps the options it started with"]);
  });
});

describe("SwitchSheet", () => {
  it("offers every mode, the session's own selected - or leaves it to the resume when not known", () => {
    const known = run(`modeOptions("bypassPermissions")`);
    assertIn('<option value="bypassPermissions" selected>bypass permissions - never ask</option>', known);
    assert.ok(!known.includes('value=""'), known);
    assert.equal((known.match(/<option/g) || []).length, 6);
    const unknown = run(`modeOptions("")`);
    assertIn('<option value="" selected>as it resumes', unknown);
    assert.ok(!unknown.includes('" selected>bypass'), unknown);
  });

  it("says the session keeps its mode where the provider starts in another, and what carries over", () => {
    assert.equal(run(`switchModeNote("bypassPermissions", "acceptEdits", "OpenRouter", "high")`),
      "This session runs in bypass permissions; new OpenRouter sessions start in accept edits. " +
      "It keeps bypass permissions unless you pick another. Its effort (high) carries over; fast mode does not - /fast turns it back on.");
    assert.equal(run(`switchModeNote("acceptEdits", "acceptEdits", "OpenRouter", "")`),
      "Its effort carries over; fast mode does not - /fast turns it back on.");
    assert.equal(run(`switchModeNote("", "acceptEdits", "OpenRouter", "")`),
      "Its effort carries over; fast mode does not - /fast turns it back on.");
  });

  it("sends the chosen mode with the switch, and says a provider's starting mode in New session", () => {
    assertIn('`<div class="slrow"><label>Permission mode <select id=slmode>${modeOptions(now)}</select></label></div>`', SCRIPT);
    assertIn('$("#slyes").onclick = () => switchSession(s, m, $("#slmode").value);', SCRIPT);
    const c = `{providers: [{name: "openrouter", label: "OpenRouter", permission_mode: "acceptEdits"}, {name: "p", permission_mode: null}]}`;
    assert.deepEqual(run(`[providerModeNote(${c}, "openrouter"), providerModeNote(${c}, "p"), providerModeNote(${c}, "")]`),
      ["OpenRouter's starting mode (Settings > Providers > Starts in)", "", ""]);
    assertIn('$("#nmodenote").textContent = providerModeNote(cat, newProvider());', SCRIPT);
    assertIn("<small id=nmodenote></small>", renderShell());
  });
});

describe("ModePicker", () => {
  it("is a picker of its own, reached from the status line and /permissions, that restarts in the mode", () => {
    assertIn('} else if (what === "mode"){', SCRIPT);
    assertIn('if (what === "mode") return confirmMode(s, b.dataset.slval);', SCRIPT);
    assertIn('cell("mode", mode, "permission mode - click to change it", UNATTENDED[mode] ? "warn" : "", "mode");', SCRIPT);
    assertIn('if (a && a.dataset.stact === "mode" && current()) return openPicker(current(), "mode");', SCRIPT);
    assertIn('if (b) b.onclick = () => openPicker(s, "mode");', SCRIPT);
    assertIn('post("/api/session/switch", {session_id: key(s), permission_mode: mode}', SCRIPT);
    assertIn("#status .c.act{cursor:pointer", CSS);
  });

  it("badges the tile and the header, and starts quick new sessions in New session's last mode", () => {
    assertIn('s.permission_mode ? modeBadge(s.permission_mode, "hb mode") : ""', SCRIPT);
    assertIn('const mb = s.permission_mode ? modeBadge(s.permission_mode, "hmode") : "";', SCRIPT);
    assertIn(".s .n .hb.mode{", CSS);
    assertIn("#sub .hmode{", CSS);
    assertIn('const mode = o.permission_mode !== undefined ? o.permission_mode : kind === "new" ? rememberedMode() : undefined;', SCRIPT);
    assertIn("say(spawnOutcome(r) + (changed ? \" - \" + changed : \"\"), k);", SCRIPT);
  });
});
