// 2026-12-14 (user request): every block of the chat has a copy button, and
// so does each code block in it - no selecting and ctrl+C. It copies the
// block's own text (a reply's Markdown, not the page drawn from it).
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, ESC, RENDERER, between, find, evalJs, evalJson, j, cat, count, assertIn, assertNotIn, assertLess } from "./load.mjs";

const UNESCAPE = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };
// What the browser's textContent of an element drawn as `html` would be.
const textOf = (html) => html.replace(/<[^>]*>/g, "")
  .replace(/&(?:#(\d+)|(\w+));/g, (m, dec, name) => dec ? String.fromCodePoint(+dec) : name in UNESCAPE ? UNESCAPE[name] : m);

const COPY = between(SCRIPT, "// -- copying a block", "// One turn's blocks as the controls say.");

// The real renderers, shapeBlocks and the copy code, with the text renderer
// stubbed to a marker so each block can be told apart.
const shaped = (turns, shape = {}, opened = []) => {
  const a = find(SCRIPT, "function renderBlock(b)");
  const body = between(SCRIPT, "const link =", "// -- end highlighting --") + "\n" +
    SCRIPT.slice(a, find(SCRIPT, "function drawShape"));
  return evalJson(cat(
    "const renderText = t => '[' + t + ']';\n",
    "const teammateParts = () => null;\n",
    "const localStorage = {getItem: () => ", j(j(shape)), "};\n",
    ESC, "\n", body,
    "\nconst opened = new Set(", j(opened), ");",
    "\nprocess.stdout.write(JSON.stringify(", j(turns), ".map((it, i) => shapeBlocks(it, i, opened))));"));
};

const TURNS = [
  { speaker: "you", blocks: [{ kind: "text", text: "do the **thing**" }] },
  { speaker: "claude", blocks: [
    { kind: "thinking", text: "hmm" },
    { kind: "text", text: "on it" },
    { kind: "tool", name: "Bash", summary: "ls -la", id: "t1" },
    { kind: "result", text: "boom", is_error: true, id: "t1" },
    { kind: "tool", name: "Read", summary: "src/x.rs", id: "t2" },
    { kind: "result", text: "fn", id: "t2", truncated: true }] },
];

describe("CopyButtons", () => {
  it("every block shown has one, naming its place and what it copies", () => {
    const [you, claude] = shaped(TURNS);
    assert.equal(count(you, "class=cpb"), 1);
    assertIn('data-cpb="0.0" title="copy the prompt"', you);
    assert.equal(count(claude, "class=cpb"), 6);
    for (const [k, what] of [["1.0", "the thinking"], ["1.1", "the reply"], ["1.2", "the command"],
                             ["1.3", "the result"], ["1.4", "the call"], ["1.5", "the result (as cut short here)"]])
      assertIn(`data-cpb="${k}" title="copy ${what}" aria-label="copy ${what}"`, claude);
    // The block is drawn as before, inside its wrapper, after its button.
    assert.ok(you.startsWith("<div class=blk><button type=button class=cpb"), you);
    assert.ok(you.endsWith("</button>[do the **thing**]</div>"), you);
  });

  it("a hidden block has none; a compact one has it outside its fold, so it copies without opening", () => {
    const [, claude] = shaped(TURNS, { thinking: "hidden", tool: "compact" });
    assertNotIn('data-cpb="1.0"', claude);
    assertIn('aria-label="copy the command"><svg', claude);
    assertIn('</svg></button><details class="cmp" data-k="1.2">', claude);
  });

  it("the button has no text of its own, so Find never matches it", () => {
    const [you] = shaped(TURNS);
    const button = you.slice(you.indexOf("<button"), you.indexOf("</button>") + 9);
    assert.equal(textOf(button).trim(), "");
  });

  it("copies the block's own text: Markdown as written, a call's command, a diff, questions", () => {
    const src = (b) => evalJson(cat(
      "const teammateParts = t => t.startsWith('<teammate') ? [{text: 'from a mate'}, {summary: 'just a summary'}] : null;\n",
      "const SHELL_TOOLS = /^(?:Bash|PowerShell)$/;\n", COPY,
      "\nprocess.stdout.write(JSON.stringify(blockSource(", j(b), ")));"));
    assert.equal(src({ kind: "text", text: "**bold** and `code`\n\n```js\nx()\n```" }), "**bold** and `code`\n\n```js\nx()\n```");
    assert.equal(src({ kind: "thinking", text: "hmm" }), "hmm");
    assert.equal(src({ kind: "tool", name: "Bash", summary: "cargo test --workspace" }), "cargo test --workspace");
    assert.equal(src({ kind: "tool", name: "Edit", summary: "src/a.rs", diff: "-old\n+new" }), "src/a.rs\n\n-old\n+new");
    assert.equal(src({ kind: "tool", name: "TodoWrite" }), "TodoWrite");
    assert.equal(src({ kind: "tool", name: "AskUserQuestion", questions: [
      { question: "Which?", options: [{ label: "A" }, { label: "B" }] }, { question: "Sure?", options: [] }] }),
      "Which?\n- A\n- B\n\nSure?");
    assert.equal(src({ kind: "result", text: "line 1\nline 2" }), "line 1\nline 2");
    assert.equal(src({ kind: "text", text: "<teammate-message>…" }), "from a mate\n\njust a summary");
  });

  it("each button finds its text in the conversation, or a prompt on its way; null once gone", () => {
    const got = evalJson(cat(
      "const teammateParts = () => null;\n", COPY,
      "\nconst items = [{blocks: [{kind: 'text', text: 'a'}]}, {blocks: [{kind: 'thinking', text: 't'}, {kind: 'text', text: 'b'}]}];",
      "\nconst pend = [{id: 3, text: 'on its way'}];",
      "\nprocess.stdout.write(JSON.stringify([copySource({cpb: '1.1'}, items, pend), copySource({cpb: '0.0'}, items, pend),",
      " copySource({cpp: '3'}, items, pend), copySource({cpb: '5.0'}, items, pend), copySource({cpp: '9'}, items, pend),",
      " copySource({}, items, pend)]));"));
    assert.deepEqual(got, ["b", "a", "on its way", null, null, null]);
  });
});

describe("CodeCopy", () => {
  it("each code block gets its own button; other text does not", () => {
    const html = evalJs(cat(ESC, "\n", COPY, "\nprocess.stdout.write(withCodeCopy(",
      j('<div class="txt">x</div><pre class="code" data-lang="js">a</pre><div class="txt">y</div><pre class="code dif tdiff">-b</pre>'), "));"));
    assert.equal(count(html, "data-cpc"), 2);
    assertIn('<div class=cwrap><button type=button class=cpb data-cpc title="copy the code"', html);
    assertIn('</svg></button><pre class="code" data-lang="js">a</pre></div><div class="txt">y</div>', html);
    assertIn('<pre class="code dif tdiff">-b</pre></div>', html);
  });

  it("the code's text in the page is the code as written, guides and highlighting included", () => {
    // The button copies the <pre>'s textContent: it must be the source.
    const src = "fn main() {\n    let x = \"<a & b>\";\n\tif x { y(); }\n}";
    const html = evalJs(cat(RENDERER, "\nprocess.stdout.write(renderText(", j("```rust\n" + src + "\n```"), "));"));
    const pre = html.slice(html.indexOf("<pre"), html.indexOf("</pre>") + 6);
    assertIn("tk-", pre);
    assert.equal(textOf(pre), src);
  });

  it("a block that opens with code keeps the two buttons apart", () => {
    assertIn(".blk>.cpb+.cwrap>.cpb{right:30px}", CSS);
  });
});

describe("CopyWiring", () => {
  it("a click on a copy button copies, before any other handling of the chat's clicks", () => {
    const handler = between(SCRIPT, '$("#log").addEventListener("click", e => {', "\n});");
    assertLess(handler.indexOf('closest(".cpb")'), handler.indexOf("pathClicked(e)"));
    assertIn("copyClicked(cp)", handler);
    const clicked = between(SCRIPT, "async function copyClicked(btn){", "\n}\n");
    // A code block's button copies its <pre>; the rest look their text up.
    assertIn('querySelector("pre")', clicked);
    assertIn("copySource(btn.dataset, logItems, pendingSent[selected])", clicked);
    assertIn("await copyText(text)", clicked);
  });

  it("a prompt on its way has one too, and so does the summary a compaction kept", () => {
    assertIn('copyButton(`data-cpp="${p.id}"`, "the prompt")', SCRIPT);
    assertIn("it.blocks.map((b, j) => blockWrap(it, b, i + \".\" + j, renderBlock(b)))", SCRIPT);
  });

  it("shown on hover or focus, always where nothing hovers, and never selected with the text", () => {
    assertIn(".blk:hover>.cpb,.cwrap:hover>.cpb,.cpb:focus-visible,.cpb.done{opacity:1}", CSS);
    assertIn("@media (hover:none){.cpb{opacity:.7}}", CSS);
    const rule = CSS.slice(CSS.indexOf(".cpb{"), CSS.indexOf("}", CSS.indexOf(".cpb{")));
    assertIn("user-select:none", rule);
  });
});
