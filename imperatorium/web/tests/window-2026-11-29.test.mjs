// The window changes of 2026-11-29 (user request): the questions before a
// close, a remove or a worktree action sit in the middle of the window, in
// its own dialog rather than the browser's confirm(); the prompt box grows
// from its top edge; the folded status line names the model and the mode.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, ESC, between, evalJson, evalJsLater, cat, renderShell, assertIn, assertNotIn, assertLess } from "./load.mjs";

describe("CentredQuestions", () => {
  it("no question goes through the browser's confirm()", () => {
    assert.equal(/\bconfirm\([^)]/.test(SCRIPT), false);
    for (const want of ['await askYes(bg ? "Stop session" : "Close session"', 'await askYes("Remove session"',
                        'await askYes("Worktree", ask.text, ask.yes', 'await askYes("Worktree", r.error']) {
      assertIn(want, SCRIPT);
    }
  });

  it("only the yes button says yes", async () => {
    const fn = between(SCRIPT, "async function askYes(", "\n}\n") + "\n}\n";
    const ask = answer => evalJsLater(cat(ESC, "\nlet seen;\n",
      "const spawnDialog = (title, a) => { seen = {title, a}; return Promise.resolve(", JSON.stringify(answer), "); };\n",
      fn, "askYes('Close session', 'Close <x>?', 'Close it', 'danger').then(ok => ",
      "process.stdout.write(JSON.stringify({ok, seen})));"));
    const yes = JSON.parse(await ask("yes"));
    assert.equal(yes.ok, true);
    assert.equal(yes.seen.title, "Close session");
    assertIn("Close &lt;x&gt;?", yes.seen.a.body);
    assert.deepEqual(yes.seen.a.buttons, [["yes", "Close it", "danger"], ["cancel", "Cancel", "ghost"]]);
    assert.equal(JSON.parse(await ask("cancel")).ok, false);
  });

  it("the dialog is centred, the other pop-ups keep their place", () => {
    assertIn("#spawnbox{align-items:center;padding-top:0}", CSS);
    assertIn("align-items:flex-start;padding-top:6vh", CSS);
  });
});

describe("PromptGrip", () => {
  const clamp = (want, now, pane) => evalJson(cat(
    between(SCRIPT, "const PROMPT_MIN", "\n"), "\n", between(SCRIPT, "const promptClamp", "\n"),
    "\nprocess.stdout.write(JSON.stringify(promptClamp(", want, ",", now, ",", pane, ")));"));

  it("the edge sits on top of the prompt area and the box's own corner is gone", () => {
    const html = renderShell();
    assertLess(html.indexOf("<textarea id=prompt"), html.indexOf("<div id=promptgrip"));
    assertLess(html.indexOf("<div id=promptgrip"), html.indexOf("<div id=bar>"));
    assertIn("#promptgrip{position:absolute;left:0;right:0;top:-4px", CSS);
    assertIn("resize:none;min-height:62px", CSS);
    assertNotIn("resize:vertical;min-height:62px", CSS);
  });

  it("the box takes the chat's room but leaves it some", () => {
    assert.equal(clamp(300, 100, 500), 300);   // 200 taken from a 500 chat
    assert.equal(clamp(900, 100, 500), 480);   // the chat keeps 120
    assert.equal(clamp(10, 100, 500), 62);     // never smaller than its minimum
  });

  it("the height is remembered, and double-click puts it back", () => {
    assertIn('localStorage.setItem("imperatorium.promptHeight"', SCRIPT);
    assertIn('grip.addEventListener("dblclick", () => setPromptHeight(0, true));', SCRIPT);
  });
});
