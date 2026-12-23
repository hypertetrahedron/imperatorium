// Providers and their models: model groups, the picker, and Settings > Providers.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, SETTINGS_SCRIPT, CSS, ESC, between, evalJson, cat, assertIn, evalJs, evalJsLater } from "./load.mjs";

describe("ModelGroups", () => {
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
  it("draws a pick as a row on --panel, not on the accent, so its subtext reads", () => {
    // 2026-12-03: --muted subtext on the accent blue was 1.08:1, invisible.
    assertIn("background:var(--panel);color:var(--ink);border:1px solid var(--line)}", CSS);
    assertIn("#slashpane .slpick:hover,#slashpane .slpick:focus-visible{background:var(--sel)}", CSS);
    assertIn("#slashpane .slpick small{color:var(--muted);", CSS);
  });

  it("New session puts a provider's own starting mode in the mode list, and remembers only the person's", () => {
    const fn = between(SCRIPT, "// Pure: the mode a provider's sessions start in", "\n// The provider of the model New Session");
    const mode = expr => evalJson(cat(fn, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
    const c = `{providers: [{name: "openrouter", permission_mode: "bypassPermissions"}, {name: "plain", permission_mode: null}]}`;
    assert.deepEqual(mode(`[providerMode(${c}, "openrouter"), providerMode(${c}, "plain"), providerMode(${c}, ""),
                            providerMode(${c}, "gone"), providerMode(null, "openrouter")]`),
      ["bypassPermissions", "", "", "", ""]);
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

  it("each model says what its cache does; the lifetimes are offered for Claude models (2026-12-23)", () => {
    const kimi = {name: "openrouter", label: "OpenRouter", enabled: true, key: true, models: [
      {id: "moonshotai/kimi-k3.1-pro", name: "Kimi", cache: "cache automatic; how long is up to the host serving it · reads $0.2/Mtok (10% of input)"}]};
    const html = srun(`providerHtml(${JSON.stringify(kimi)}, [])`);
    assertIn('<div class="help">cache automatic; how long is up to the host serving it · reads $0.2/Mtok (10% of input)</div>', html);
    assert.ok(!html.includes('data-pf="cache_conversation"'), "no lifetime to set for Kimi");
    const claude = {...kimi, claude_models: true, cache_conversation: "1h"};
    const c = srun(`providerHtml(${JSON.stringify(claude)}, [])`);
    assertIn('<select data-pf="cache_conversation"><option value="">Claude Code', c);
    assertIn('<option value="1h" selected>1 hour</option>', c);
    assertIn('<select data-pf="cache_subagents"><option value="" selected>', c);
    assertIn("Claude models only", c);
    // A lifetime already set stays visible after its Claude model is removed.
    assertIn('data-pf="cache_conversation"', srun(`providerHtml(${JSON.stringify({...kimi, cache_subagents: "5m"})}, [])`));
  });
});

describe("Provider models after a Settings change", () => {
  const CATALOG = between(SCRIPT, "let claudeCatalog = null, catalogAt = 0;", "\nasync function loadSlashList(");

  const CHANGED = between(SETTINGS_SCRIPT, "function providersChanged(", "\n}\n") + "\n}\n";

  it("the window keeps its list until Settings says the providers changed", async () => {
    const out = await evalJsLater(cat(
      `let fire = null; const addEventListener = (t, f) => { if (t === "storage") fire = f; };
       let ids = ["openai/gpt-6.2-sol"], asked = 0;
       const get = async () => { asked++;
         return {catalog: {models: []}, providers: [{name: "openrouter", models: ids.map(v => ({value: v}))}]}; };
      `, CATALOG, `
      (async () => {
        const listed = c => c.providers[0].models.map(m => m.value);
        const first = listed(await loadCatalog());
        ids = ["openai/gpt-6.2-astra", "openai/gpt-6.2-sol"];
        const kept = listed(await loadCatalog());
        fire({key: "imperatorium.desknotify", newValue: "1"});
        const other = listed(await loadCatalog());
        fire({key: "imperatorium.providers", newValue: "1796600000000"});
        const fresh = listed(await loadCatalog());
        const again = listed(await loadCatalog());
        process.stdout.write(JSON.stringify({first, kept, other, fresh, again, asked}));
      })();`));
    const r = JSON.parse(out);
    assert.deepEqual(r.first, ["openai/gpt-6.2-sol"]);
    assert.deepEqual(r.kept, ["openai/gpt-6.2-sol"], "kept for 10 minutes");
    assert.deepEqual(r.other, ["openai/gpt-6.2-sol"], "another key changes nothing");
    assert.deepEqual(r.fresh, ["openai/gpt-6.2-astra", "openai/gpt-6.2-sol"]);
    assert.deepEqual(r.again, r.fresh);
    assert.equal(r.asked, 2, "asked once at first and once after the change");
  });

  it("Settings says so on every change to a provider", () => {
    const set = JSON.parse(evalJs(cat(
      `const seen = {}; const localStorage = {setItem: (k, v) => { seen[k] = v; }};`, CHANGED,
      `providersChanged(); process.stdout.write(JSON.stringify(seen));`)));
    assert.deepEqual(Object.keys(set), ["imperatorium.providers"]);
    assert.match(set["imperatorium.providers"], /^\d+$/);
    // Saving the profile (models, on/off, slots, mode), the key saved or
    // forgotten, and a refreshed model list.
    assertIn('if (!d.ok) { say(d.error || "not saved", true); return; }\n  providersChanged();', SETTINGS_SCRIPT);
    assertIn('return; }\n      providersChanged();\n      say("Key saved', SETTINGS_SCRIPT);
    assertIn('forget: true}); } catch (x) {}\n          providersChanged();', SETTINGS_SCRIPT);
    assertIn('if (d.ok) providersChanged();', SETTINGS_SCRIPT);
  });
});
