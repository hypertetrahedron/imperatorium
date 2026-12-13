// Provider profiles in the window (2026-12-02, docs/research-openrouter.md):
// OpenRouter's models beside Claude's in New session and /model, a model on
// the other provider switching the session there, the badge, and Settings >
// Providers.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, SETTINGS_SCRIPT, CSS, SETTINGS_CSS, ESC, between, evalJson, cat, assertIn } from "./load.mjs";

const PURE = between(SCRIPT, "// Pure: the catalog's model for `current`", "\n// The pop-up the pickers and views draw in.");
const run = expr => evalJson(cat(PURE, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

const CAT = `{models: [
  {value: "default", displayName: "Default (recommended)", resolvedModel: "claude-opus-5-5"},
  {value: "opus", displayName: "Opus", resolvedModel: "claude-opus-5-5", supportedEffortLevels: ["low", "max"]},
  {value: "haiku", displayName: "Haiku", resolvedModel: "claude-haiku-5-5"}],
  providers: [{name: "openrouter", label: "OpenRouter", models: [
    {value: "moonshotai/kimi-k2.7-code", displayName: "Kimi K2.7 Code", description: "OpenRouter · 262K", provider: "openrouter"},
    {value: "z-ai/glm-5.4", displayName: "GLM 5.4", provider: "openrouter"}]},
    {name: "empty", label: "Empty", models: []}]}`;

describe("ModelGroups", () => {
  it("lists Claude's models first, then each provider's, without Default or an empty group", () => {
    const g = run(`modelGroups(${CAT})`);
    assert.deepEqual(g.map(x => [x.name, x.label, x.models.length]), [["", "Claude", 2], ["openrouter", "OpenRouter", 2]]);
    assert.deepEqual(g[0].models[0], {value: "opus", label: "Opus", desc: "", provider: "", efforts: ["low", "max"]});
    assert.deepEqual(g[1].models[0], {value: "moonshotai/kimi-k2.7-code", label: "Kimi K2.7 Code", desc: "OpenRouter · 262K",
                                       provider: "openrouter", efforts: null});
    assert.deepEqual(run(`modelGroups(null)`), []);
    assert.deepEqual(run(`modelGroups({models: [{value: "opus"}]}).length`), 1);
  });

  it("a model on the same provider is /model; on the other it is a switch", () => {
    assert.deepEqual(run(`[pickAction(undefined, ""), pickAction("openrouter", "openrouter"),
                           pickAction(undefined, "openrouter"), pickAction("openrouter", "")]`),
      ["model", "model", "switch", "switch"]);
  });

  it("marks the model a session runs now, on its own provider only", () => {
    const m = (v, p) => `{value: "${v}", provider: "${p}"}`;
    assert.deepEqual(run(`[
      isCurrentModel(${CAT}, ${m("opus", "")}, "claude-opus-5-5", undefined),
      isCurrentModel(${CAT}, ${m("haiku", "")}, "claude-opus-5-5", undefined),
      isCurrentModel(${CAT}, ${m("moonshotai/kimi-k2.7-code", "openrouter")}, "moonshotai/kimi-k2.7-code", "openrouter"),
      isCurrentModel(${CAT}, ${m("moonshotai/kimi-k2.7-code", "openrouter")}, "moonshotai/kimi-k2.7-code", ""),
      isCurrentModel(${CAT}, ${m("opus", "")}, "claude-opus-5-5", "openrouter"),
      isCurrentModel(${CAT}, ${m("opus", "")}, "", "")]`),
      [true, false, true, false, false, false]);
  });
});

describe("Picker", () => {
  it("draws the groups and asks before switching provider", () => {
    assertIn("const groups = what === \"model\" ? modelGroups(cat) : [];", SCRIPT);
    assertIn("pickAction(s.provider, prov) === \"model\") return pick(b.dataset.slval);", SCRIPT);
    assertIn("if (m) confirmSwitch(s, m, groups, cat);", SCRIPT);
    assertIn('post("/api/session/switch", {session_id: key(s), model: m.value, provider: m.provider || "",', SCRIPT);
    assertIn("permission_mode: mode || \"\"}", SCRIPT);
    // A model the dispatcher finds on the same provider after all: /model.
    assertIn('if (!r.ok && r.same_provider) return sendSlash(s, "/model " + m.value);', SCRIPT);
  });

  it("draws a pick as a row on --panel, not on the accent, so its subtext reads", () => {
    // 2026-12-03: --muted subtext on the accent blue was 1.08:1, invisible.
    assertIn("background:var(--panel);color:var(--ink);border:1px solid var(--line)}", CSS);
    assertIn("#slashpane .slpick:hover,#slashpane .slpick:focus-visible{background:var(--sel)}", CSS);
    assertIn("#slashpane .slpick small{color:var(--muted);", CSS);
  });

  it("New session groups the models and sends the provider of the one chosen", () => {
    assertIn('<optgroup label="${esc(g.label)}">', SCRIPT);
    assertIn('data-provider="${esc(m.provider)}"', SCRIPT);
    assertIn("JSON.stringify([model, effort, provider])", SCRIPT);
    assertIn("effort: o.effort, provider: o.provider};", SCRIPT);
  });

  it("New session puts a provider's own starting mode in the mode list, and remembers only the person's", () => {
    const fn = between(SCRIPT, "// Pure: the mode a provider's sessions start in", "\n// The provider of the model New Session");
    const mode = expr => evalJson(cat(fn, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
    const c = `{providers: [{name: "openrouter", permission_mode: "bypassPermissions"}, {name: "plain", permission_mode: null}]}`;
    assert.deepEqual(mode(`[providerMode(${c}, "openrouter"), providerMode(${c}, "plain"), providerMode(${c}, ""),
                            providerMode(${c}, "gone"), providerMode(null, "openrouter")]`),
      ["bypassPermissions", "", "", "", ""]);
    assertIn('$("#nmodel").onchange = () => { efforts(); follow(); };', SCRIPT);
    assertIn("$(\"#nmode\").value = m || own;", SCRIPT);
    assertIn("if (!newProvider()) try { localStorage.setItem(MODE_KEY, mode); } catch (e) {}", SCRIPT);
  });

  it("badges a session on a provider, on its tile and in its header", () => {
    assertIn('s.provider ? hb(" prov", providerTip(s), s.provider_label || s.provider) : ""', SCRIPT);
    assertIn('if (s.provider) parts.push(`<span class="hprov"', SCRIPT);
    assertIn('if (s.provider) cell("provider"', SCRIPT);
    assertIn(".s .hb.prov{", CSS);
    assertIn("#sub .hprov{", CSS);
  });
});

describe("SettingsProviders", () => {
  const SET = cat(ESC, "\n", between(SETTINGS_SCRIPT, "// Pure: \"$1.20 used today", "async function drawProviders()"));
  const srun = expr => evalJson(cat(SET, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));

  it("says the key's spend and what is left", () => {
    assert.equal(srun(`creditLine({usage_daily: 1.2, usage_monthly: 3.456, limit: 100, limit_remaining: 96.544})`),
      "$1.20 today · $3.46 this month · $96.54 left of $100.00");
    assert.equal(srun(`creditLine({usage_daily: 0, limit: null})`), "$0.00 today · no limit on this key");
    assert.equal(srun(`creditLine(null)`), "");
    assert.equal(srun(`shortName("MoonshotAI: Kimi K2.7 Code")`), "Kimi K2.7 Code");
    assert.equal(srun(`shortName("glm")`), "glm");
  });

  it("draws a profile: key masked, models in order, the slots and the mode", () => {
    const html = srun(`providerHtml({name: "openrouter", label: "OpenRouter", enabled: true, openrouter: true, key: true,
      key_masked: "sk-or-…abcd", credit: {usage_daily: 0.5, limit: 100, limit_remaining: 99.5},
      models: [{id: "a/one", name: "A: One", description: "OpenRouter · 1M · $1/$2 per Mtok"}, {id: "b/two", listed: false}],
      main: "b/two", haiku: null, subagent: null, permission_mode: "acceptEdits", catalog_count: 380},
      ["default", "acceptEdits", "plan"])`);
    assertIn("key <code>sk-or-…abcd</code>", html);
    assertIn("$0.50 today · $99.50 left of $100.00", html);
    assertIn("<b>One</b>", html);
    assertIn("1M · $1/$2 per Mtok", html);
    assertIn("not in the provider's list", html);
    assertIn('data-pmove="-1" disabled', html);
    assertIn('<option value="b/two" selected>', html);
    assertIn("<option selected>acceptEdits</option>", html);
    assertIn("Forget key", html);
    assert.ok(!html.includes("sk-or-v1"), "never the whole key");
    const none = srun(`providerHtml({name: "x", label: "X", enabled: false, key: false, models: []}, [])`);
    assertIn("<b>no key yet</b>", none);
    assertIn("none - add one below", none);
  });

  it("is drawn in its section, loads when opened, and saves on its own", () => {
    assertIn('sec.id === "providers" ? providersHtml()', SETTINGS_SCRIPT);
    assertIn("providers: drawProviders};", SETTINGS_SCRIPT);
    assertIn('post("/api/providers/save", {name, ...body})', SETTINGS_SCRIPT);
    assertIn('post("/api/providers/key", {name, key})', SETTINGS_SCRIPT);
    assertIn("#provs .prov{", SETTINGS_CSS);
  });
});
