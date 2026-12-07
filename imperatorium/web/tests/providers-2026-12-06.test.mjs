// A model added in Settings > Providers was missing from New session and
// /model (2026-12-06): the window kept the catalog, providers included, for
// 10 minutes, and Settings is another page. Settings now says so through
// localStorage and the window asks again.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, SETTINGS_SCRIPT, between, evalJs, evalJsLater, cat, assertIn } from "./load.mjs";

const CATALOG = between(SCRIPT, "let claudeCatalog = null, catalogAt = 0;", "\nasync function loadSlashList(");
const CHANGED = between(SETTINGS_SCRIPT, "function providersChanged(", "\n}\n") + "\n}\n";

describe("Provider models after a Settings change", () => {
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
