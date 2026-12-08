// 2026-12-07 (user requests): Settings > Chat > Times shown in; Up on the
// first quick phrase goes to the last; the arrow keys move through every
// list a person picks from - menus, the slash command sheets, History, the
// new-session question - so the mouse is not needed.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SHARED, SCRIPT, SETTINGS_SCRIPT, CSS, ESC, between, evalJson, cat, j, assertIn } from "./load.mjs";

const wrapJs = between(SHARED, "function wrapStep(", "// What the arrow keys move through");

describe("WrapStep", () => {
  const step = (i, d, n) => evalJson(cat(wrapJs, "\nprocess.stdout.write(JSON.stringify(wrapStep(", j(i), ",", j(d), ",", j(n), ")));"));

  it("Up on the first is the last, Down on the last the first", () => {
    assert.equal(step(0, -1, 5), 4);
    assert.equal(step(4, 1, 5), 0);
    assert.equal(step(2, 1, 5), 3);
    assert.equal(step(2, -1, 5), 1);
  });

  it("nothing chosen yet: Down is the first, Up the last; an empty list stays put", () => {
    assert.equal(step(-1, 1, 3), 0);
    assert.equal(step(-1, -1, 3), 2);
    assert.equal(step(0, 1, 0), 0);
  });
});

describe("ArrowKeysEverywhere", () => {
  it("quick phrases wrap both ways (the request: Up from the first)", () => {
    assertIn("qsel = wrapStep(qsel, -1, hit.length)", SCRIPT);
    assertIn("qsel = wrapStep(qsel, 1, hit.length)", SCRIPT);
  });

  it("the other lists wrap the same way", () => {
    for (const want of ["jsel = wrapStep(jsel, -1, hit.length)", "psel = wrapStep(psel, -1, hit.length)",
                        'opts[wrapStep(i, e.key === "ArrowDown" ? 1 : -1, opts.length)].focus()']) {
      assertIn(want, SCRIPT);
    }
    assertIn('bs[wrapStep(i, e.key === "ArrowDown" ? 1 : -1, bs.length)]', SETTINGS_SCRIPT);
  });

  it("menus open from their button and move through their items", () => {
    assertIn('const MENU_ITEMS = ".pop button, .pop select, .pop input"', SCRIPT);
    assertIn("if (!menu.open) menu.open = true;", SCRIPT);
    // Left and Right change a display shape, which is drawn anew keeping the focus.
    assertIn('sel.dispatchEvent(new Event("change", {bubbles: true}))', SCRIPT);
    assertIn("el !== document.activeElement) el.focus()", SCRIPT);
  });

  it("the slash sheets, History and the new-session question take the arrows", () => {
    assertIn('$("#slashbox").addEventListener("keydown"', SCRIPT);
    assertIn('$("#histbox").addEventListener("keydown"', SCRIPT);
    assertIn('arrowItems($("#sbbar"), "button")', SCRIPT);
    assertIn("#slashpane .slcmds tr.on td{background:var(--sel)}", CSS);
    assertIn(".hit:focus-within{", CSS);
  });

  it("/help's chosen row skips rows the filter hid", () => {
    const got = evalJson(cat(
      wrapJs, between(SHARED, "function arrowItems(", "let bootChecking"),
      "const rows = [0, 1, 2, 3].map(i => ({i, hidden: i === 1, disabled: false, cls: new Set(),",
      " closest(q) { return this.hidden ? this : null; }, getClientRects() { return this.hidden ? [] : [1]; },",
      " classList: {toggle(c, on) {}}, scrollIntoView() {} }));\n",
      "rows.forEach(r => r.classList.toggle = (c, on) => { r.on = on; });\n",
      "const pane = {querySelectorAll: () => rows};\nconst $ = () => pane;\n",
      between(SCRIPT, "let slcSel = 0;", "// The sheet the pickers"),
      "slcSel = 1; drawSlcSel();\n",
      "process.stdout.write(JSON.stringify(rows.map(r => !!r.on)));"));
    // The second row shown is the third row.
    assert.deepEqual(got, [false, false, true, false]);
  });
});

describe("OneFunctionPerName", () => {
  // 2026-12-07: the permission modes' modeOf(s, st) (2026-12-03) was
  // declared after the display shapes' modeOf(cat); the later declaration
  // wins, so View's display shapes did nothing. Each page's scripts share one
  // scope, so a name declared twice is always a bug.
  for (const [page, text] of [["window", SCRIPT], ["settings", SETTINGS_SCRIPT]]) {
    it(`no top-level function is declared twice in the ${page}'s scripts`, () => {
      const names = [...text.matchAll(/^(?:async )?function\*? ?([A-Za-z_$][\w$]*)\s*\(/gm)].map((m) => m[1]);
      const twice = names.filter((n, i) => names.indexOf(n) !== i);
      assert.deepEqual(twice, []);
    });
  }

  it("the display shapes read their own setting", () => {
    assertIn("function shapeOf(cat)", SCRIPT);
    assertIn("const m = shapeOf(cat);", SCRIPT);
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
    assertIn('(sec.id === "chat" ? timesHtml() : "")', SETTINGS_SCRIPT);
    assertIn('localStorage.setItem("imperatorium.timezone", box.value)', SETTINGS_SCRIPT);
  });
});
