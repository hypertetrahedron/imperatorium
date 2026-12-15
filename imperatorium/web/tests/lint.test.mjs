// Checks on the shipped sources themselves: one name per function, the script parses, the CSS and the page's controls.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { SCRIPT, SETTINGS_SCRIPT, CSS, FONTS, tail, renderShell, assertIn, assertNotIn } from "./load.mjs";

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
});

describe("Controls", () => {
  it("the whole script parses", () => {
    // The other tests slice pieces out; a typo anywhere else would only
    // show as a blank window.
    new Function(SCRIPT);
  });

  it("nothing is set below 12px but the fold carets", () => {
    // The session timeline is claude-lens's drawing at claude-lens's sizes:
    // its label spacing is reckoned from them (9-11px), so its own rules,
    // all scoped under .tlx, are left as they are.
    const css = CSS.replace(/\.tlx [^{}]*\{[^{}]*\}/g, "");
    const small = [...css.matchAll(/[^;{}]*font(?:-size)?:\s*(\d+(?:\.\d+)?)px[^;}]*/g)]
      .filter((m) => parseFloat(m[1]) < 12).map((m) => m[0]);
    assert.equal(small.length, 2, JSON.stringify(small));
    assert.ok(small.every((x) => x.includes("10px")));
  });

  it("no invalid font shorthand", () => {
    // `font:13px inherit` is not valid CSS; the browser drops the whole
    // declaration, and buttons and the prompt box fell back to its fonts.
    assert.deepEqual(CSS.match(/font:[^;}]*\binherit/g) || [], []);
  });

  it("every face named in the css is bundled", () => {
    // (That no request path reaches outside the folder is the Rust
    // server's `fonts_are_bundled` test.)
    const known = new Set(readdirSync(FONTS));
    for (const [, name] of CSS.matchAll(/url\(\/fonts\/([^)]+)\)/g)) {
      assert.ok(known.has(name), name);
      assert.equal(readFileSync(join(FONTS, name)).subarray(0, 4).toString("latin1"), "wOF2", name);
    }
    const mono = CSS.split("--mono:")[1];
    assertNotIn("Consolas,ui-monospace", mono.slice(mono.indexOf(";") + 1));
  });

  it("each state has its own shape", () => {
    for (const [cls, shape] of [[".d-idle", "box-shadow"], [".d-attn", "rotate(45deg)"],
                                [".d-done", "height:2px"]]) {
      const rule = tail(CSS, cls + "{");
      assertIn(shape, rule.slice(0, rule.indexOf("}")), cls);
    }
    assertIn(".d-fail::after{transform:rotate(-45deg)}", CSS);
  });

  it("shell has the new controls", () => {
    const html = renderShell();
    for (const needle of ["id=curbtn", "Show Current Prompt", "id=jprev", "id=jnext", "id=current", "id=shape"]) {
      assertIn(needle, html);
    }
  });

  it("session controls share the header row", () => {
    // Peer request 2026-10-18: the tabs, the launch actions, the view
    // options, find and prompt jump all on the session header's row, in
    // that order, and nothing left between the chat and the prompt box.
    // The buttons that stay (Resume) sit between find's arrows and prompt
    // jump's, to keep the two pairs apart.
    const html = renderShell();
    const head = html.slice(html.indexOf("id=headrow"), html.indexOf("id=sessionpane"));
    const order = ["id=headtext", "id=tabpick", "id=viewmenu", "id=findbar", "id=acts", "id=jump"]
      .map((n) => head.indexOf(n));
    assert.ok(order.every((i) => i >= 0), String(order));
    assert.deepEqual(order, [...order].sort((a, b) => a - b));
    // The New / Fork menu gave way to the Send button's menu (2026-11-22).
    assertNotIn("id=launch", html);
    for (const act of ["data-act=new-close", "data-act=fork-window", "data-act=fork-background"]) assertNotIn(act, html);
    const view = head.slice(head.indexOf("id=viewmenu"), head.indexOf("id=findbar"));
    for (const needle of ["data-act=show", "data-act=copy", "id=curbtn", "id=shape"]) assertIn(needle, view);
    assertNotIn("id=strip", html);
    assertNotIn("id=tabs", html);
    assertNotIn("#strip", SCRIPT);
    assertNotIn("#tabs", SCRIPT);
  });
});

describe("SettingsAsksInPlace", () => {
  it("Settings asks in place: no browser confirm()", () => {
    assert.equal(/\bconfirm\(/.test(SETTINGS_SCRIPT), false, "confirmIn asks in place");
  });
});
