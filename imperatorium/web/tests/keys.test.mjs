// Arrow keys: wrapping through lists and menus.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SHARED, SCRIPT, between, evalJson, cat, j } from "./load.mjs";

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

describe("PickerArrows", () => {
  // The quick-phrase and jump pickers' own key handlers, pressed: Up on the
  // first is the last and Down on the last the first, through wrapStep.
  const press = (input, sel, list, keys) => evalJson(cat(
    wrapJs,
    "let handlers = {}, ", sel, " = 0;\n",
    "const quick = {key: 'none'}, comboOf = () => '';\n",
    "const $ = id => ({id, value: '', addEventListener(t, f) { handlers[id + ' ' + t] = f; }});\n",
    "const quickHits = () => [1, 2, 3], jumpHits = () => [1, 2, 3];\n",
    "const drawQuick = () => {}, drawJump = () => {};\n",
    between(SCRIPT, `$("${input}").addEventListener("keydown"`, list),
    "const seen = [];\n",
    "for (const key of ", j(keys), ") { handlers['", input, " keydown']({key, preventDefault() {}}); seen.push(", sel, "); }\n",
    "process.stdout.write(JSON.stringify(seen));"));

  it("the quick phrases wrap both ways", () => {
    assert.deepEqual(press("#qq", "qsel", '$("#qlist")', ["ArrowUp", "ArrowDown", "ArrowDown", "ArrowDown"]), [2, 0, 1, 2]);
  });

  it("the jump list wraps both ways", () => {
    assert.deepEqual(press("#jq", "jsel", "// One listener for the whole list", ["ArrowUp", "ArrowDown", "ArrowDown", "ArrowDown"]), [2, 0, 1, 2]);
  });
});
