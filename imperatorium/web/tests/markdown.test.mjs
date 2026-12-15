// Text rendering: Markdown, tables, highlighting, teammate messages, tool-call grouping and the sent prompt.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  runRenderer as run, render, unescapeHtml, cat, j, assertIn, assertNotIn, SCRIPT, CSS, ESC, between,
  evalJson, find, assertLess,
} from "./load.mjs";

// 2026-11-25: esc() is safe inside a quoted attribute; a tile's doing line
// (a Bash command) once could close title="..." and add an event handler.
describe("AttributeEscaping", () => {
  it("quotes cannot leave an attribute", () => {
    const out = run(j(`x" onmouseover="alert(1)' y`).replace(/^/, "esc(") + ")");
    assert.ok(!out.includes('"') && !out.includes("'"), out);
    assert.equal(out, "x&quot; onmouseover=&quot;alert(1)&#39; y");
  });
});

describe("MarkdownTests", () => {
  it("bold italic strike in prose", () => {
    const html = render("this is **bold**, *italic*, _also_ and ~~gone~~");
    assert.equal(html, cat('<div class="txt">this is <b>bold</b>, <i>italic</i>, ',
                           "<i>also</i> and <s>gone</s></div>"));
  });

  it("snake case and arithmetic are not emphasis", () => {
    const html = render("call my_func_name with 2 * 3 * 4 in some_file.py");
    assertNotIn("<i>", html);
    assertIn("my_func_name", html);
  });

  it("nothing inside inline code is formatted", () => {
    assertIn("<code>a **b** c</code>", render("run `a **b** c` now"));
  });

  it("headings", () => {
    const html = render("## Summary\ntext");
    assertIn('<div class="h h2">Summary</div>', html);
    assertIn('<div class="txt">text</div>', html);
  });

  it("bullet list with inline formatting", () => {
    const html = render("Changes:\n- **one**\n- two\n\nDone.");
    assertIn('<div class="md"><ul><li><b>one</b></li><li>two</li></ul></div>', html);
    assert.ok(html.endsWith('<div class="txt">Done.</div>'));
  });

  it("numbered list keeps its start", () => {
    assertIn('<ol start="3"><li>c</li><li>d</li></ol>', render("3. c\n4. d"));
  });

  it("nested list", () => {
    assertIn("<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>", render("- a\n  - b\n- c"));
  });

  it("a blank line between items keeps one list", () => {
    assert.equal(render("- a\n\n- b").split("<ul>").length - 1, 1);
  });

  it("fenced code is escaped and left raw", () => {
    assert.equal(render("```python\nx = **y** <z>\n```"),
                 '<pre class="code" data-lang="py">x = **y** &lt;z&gt;</pre>');
  });

  it("unclosed fence runs to the end", () => {
    assertIn('<pre class="code">a\n- b</pre>', render("```\na\n- b"));
  });

  it("blockquote and rule", () => {
    const html = render("> quoted **x**\n\n---\nafter");
    assertIn('<blockquote><div class="txt">quoted <b>x</b></div></blockquote>', html);
    assertIn("<hr>", html);
  });

  it("links only for http", () => {
    const html = render("[docs](https://example.com/a_b) and [x](javascript:alert(1))");
    assertIn(cat('<a href="https://example.com/a_b" target="_blank" ', 'rel="noopener">docs</a>'), html);
    assertNotIn('href="javascript', html);
  });

  it("bare url is linked without trailing punctuation", () => {
    assertIn(">https://github.com/a/b_c_d</a>.", render("see https://github.com/a/b_c_d."));
  });

  it("html in prose is escaped", () => {
    const html = render("**<img src=x onerror=alert(1)>**");
    assertIn("<b>&lt;img src=x onerror=alert(1)&gt;</b>", html);
    assertNotIn("<img", html);
  });
});

describe("TableTests", () => {
  it("plain text unchanged", () => {
    assert.equal(render("hello\nworld"), '<div class="txt">hello\nworld</div>');
  });

  it("table between prose", () => {
    const html = render("Here:\n\n| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\nDone.");
    assertIn('<div class="txt">Here:</div><div class="tbl"><table>', html);
    assertIn("<thead><tr><th>A</th><th>B</th></tr></thead>", html);
    assertIn("<tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr>", html);
    assert.ok(html.endsWith('</table></div><div class="txt">Done.</div>'));
  });

  it("alignment", () => {
    const html = render("| l | c | r |\n|:--|:-:|--:|\n| a | b | c |");
    assertIn('<td style="text-align:left">a</td>', html);
    assertIn('<td style="text-align:center">b</td>', html);
    assertIn('<td style="text-align:right">c</td>', html);
  });

  it("without outer pipes", () => {
    const html = render("A | B\n--- | ---\n1 | 2");
    assertIn("<th>A</th><th>B</th>", html);
    assertIn("<td>1</td><td>2</td>", html);
  });

  it("escaped pipe and inline", () => {
    const html = render("| k | v |\n|---|---|\n| `a\\|b` | **yes** |");
    assertIn("<td><code>a|b</code></td><td><b>yes</b></td>", html);
  });

  it("cells are escaped", () => {
    const html = render("| x |\n|---|\n| <script> |");
    assertIn("<td>&lt;script&gt;</td>", html);
    assertNotIn("<script>", html);
  });

  it("short and long rows fit header", () => {
    const html = render("| a | b |\n|---|---|\n| 1 |\n| 1 | 2 | 3 |");
    assertIn("<tr><td>1</td><td></td></tr>", html);
    assertIn("<tr><td>1</td><td>2</td></tr>", html);
  });

  it("inside fence left alone", () => {
    const text = "```\n| a | b |\n|---|---|\n| 1 | 2 |\n```";
    assertNotIn("<table>", render(text));
  });

  it("mismatched delimiter is not a table", () => {
    assertNotIn("<table>", render("| a | b |\n|---|\n| 1 | 2 |"));
  });

  it("pipe in prose is not a table", () => {
    assertNotIn("<table>", render("run a | b\nthen c"));
  });
});

describe("Highlighting", () => {
  /** Marks are spans around the text: they never change what it says. */
  const strip = (html) => unescapeHtml(html.replace(/<[^>]+>/g, ""));

  it("python tokens", () => {
    const html = render('```python\ndef f(x):\n    return "hi"  # done\n```');
    assertIn('<span class="tk-kw">def</span> <span class="tk-fn">f</span>(x):', html);
    assertIn('<span class="ig">    </span><span class="tk-kw">return</span>', html);
    assertIn('<span class="tk-str">&quot;hi&quot;</span>', html);
    assertIn('<span class="tk-com"># done</span>', html);
  });

  it("text is unchanged by marks", () => {
    for (const src of ['```js\nconst a = `x ${y}` // c\nif (a) { b(1.5e3); }\n```',
                       "```\n$ git commit -m \"msg\" --amend\n```",
                       "```powershell\nGet-ChildItem -Path $env:TEMP # list\n```",
                       '```json\n{"a": [1, true, null]}\n```',
                       "```yaml\nkey: value # c\n- item: 2\n```",
                       "```sql\nSELECT a FROM t WHERE b = 'x';\n```",
                       "```\n<div class=\"a\">t</div>\n```",
                       "```\n\tdeep\n\t\tdeeper\n```"]) {
      const rest = src.slice(src.indexOf("\n") + 1);
      const body = rest.slice(0, rest.lastIndexOf("\n"));
      assert.equal(strip(render(src)), body, src);
    }
  });

  it("guesses the language", () => {
    assert.deepEqual(run(cat('["def f():\\n  pass", "const x = 1;", "$ ls -la", \'{"a": 1}\', ',
                             '"Get-Item x", "plain words here"].map(guessLang)')),
                     ["py", "c", "sh", "json", "ps", ""]);
  });

  it("a named unknown language is left plain", () => {
    assert.equal(render("```text\nif x then y\n```"), '<pre class="code">if x then y</pre>');
  });

  it("diff block", () => {
    const html = render("```diff\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n same\n```");
    assertIn('<pre class="code dif"><span class="dl-f">--- a/x</span>', html);
    assertIn('<span class="dl-r">-old</span>\n<span class="dl-a">+new</span>\n same', html);
  });

  it("prose marks", () => {
    const html = render(cat("See imperatorium/ui.py:120 and C:\\Users\\x\\a.txt, commit a265fcf, #42, ",
                            "run `git status`, `docs/ui-names.md`, 1.5k tokens for $0.42 in 3s."));
    assertIn(cat('<span class="pth" data-copy="imperatorium/ui.py:120" title="click to open, show in its folder or copy">',
                 "imperatorium/ui.py:120</span>"), html);
    assertIn('data-copy="C:\\Users\\x\\a.txt"', html);
    assertIn('<span class="ref">a265fcf</span>', html);
    assertIn('<span class="ref">#42</span>', html);
    assertIn('<code class="cmd">git status</code>', html);
    assertIn('<code class="pth" data-copy="docs/ui-names.md"', html);
    assertIn('<span class="qty">1.5k tokens</span>', html);
    assertIn('<span class="qty">$0.42</span>', html);
    assertIn('<span class="qty">3s</span>', html);
  });

  it("words that are not paths", () => {
    const html = render("and/or, read/write, 24/7, e.g. this, 2026/11/03, version 1.2");
    assertNotIn("pth", html);
    assertNotIn("ref", html);
  });

  it("marks leave emphasis and snake case alone", () => {
    const html = render("**bold** a_b_c and _it_ in my_file.py");
    assertIn("<b>bold</b>", html);
    assertIn("a_b_c", html);
    assertIn("<i>it</i>", html);
    assertIn('data-copy="my_file.py"', html);
  });

  it("signals", () => {
    const html = render("Ran 1027 tests: OK, 2 failed, TypeError raised, a DeprecationWarning");
    assertIn('<span class="sg-pass">Ran 1027 tests</span>', html);
    assertIn('<span class="sg-pass">OK</span>', html);
    assertIn('<span class="sg-err">2 failed</span>', html);
    assertIn('<span class="sg-err">TypeError</span>', html);
    assertIn('<span class="sg-warn">DeprecationWarning</span>', html);
  });

  it("question lines", () => {
    const html = render("I did it.\nShall I commit?\n- or this one?");
    assertIn('<span class="ask">Shall I commit?</span>', html);
    assertIn('<li><span class="ask">or this one?</span>', html);
    assertNotIn('<span class="ask">I did it.', html);
  });

  it("html in text is still escaped", () => {
    const html = render("<img src=x onerror=alert(1)> at a/b.py `<b>`");
    assertNotIn("<img", html);
    assertIn("<code>&lt;b&gt;</code>", html);
  });

  it("tool lines", () => {
    const got = run(cat('[toolHtml({name: "Read", summary: "C:\\\\My Docs\\\\a.py"}), ',
                        'toolHtml({name: "Grep", summary: "def \\\\w+"}), ',
                        'toolHtml({name: "Edit", summary: "a.py", diff: "-x\\n+y"}), ',
                        'toolHtml({name: "Bash", summary: "cd x && git log --oneline \\"a b\\""})]'));
    assertIn('<span class="pth tp" data-copy="C:\\My Docs\\a.py"', got[0]);
    assertIn('<span class="tq">def \\w+</span>', got[1]);
    assertIn('<pre class="code dif tdiff"><span class="dl-r">-x</span>\n<span class="dl-a">+y</span></pre>', got[2]);
    assert.equal(strip(got[3]), 'Bash cd x && git log --oneline "a b"');
    assertIn('<span class="tc">git</span>', got[3]);
    assertIn('<span class="tf">--oneline</span>', got[3]);
    assertIn('<span class="tq">&quot;a b&quot;</span>', got[3]);
  });

  it("results", () => {
    const got = run(cat('(toolNames.set("t1", "Read"), [resultHtml({id: "t1", text: "x.py:3: Error", truncated: true}), ',
                        'resultHtml({id: "t2", text: "fine", is_error: true})])'));
    assertIn('class="res quiet cut"', got[0]);
    assertIn('<span class="sg-err">Error</span>', got[0]);
    assertIn("cut short", got[0]);
    assertIn('class="res err"', got[1]);
  });
});

describe("PromptHighlight", () => {
  it("your turns get a band in the prompt colour, which both themes define", () => {
    assertIn("html.hl-prompts .turn.you-turn{background:color-mix(in srgb,var(--hl-prompt) 10%,transparent);", CSS);
    assertIn("box-shadow:inset 3px 0 var(--hl-prompt)", CSS);
    assert.equal((CSS.match(/--hl-prompt:#[0-9a-f]{6}/g) || []).length, 2);
  });
});

describe("TeammateMessages", () => {
  /** A teammate's report, shown as the terminal shows it. */
  const WRAP = cat("Another Claude session sent a message:\n%s\n\nThis came from another Claude session ",
                   "— not typed by your user, but very likely working on their behalf.");
  const wrap = (inner) => WRAP.replace("%s", () => inner);

  it("an idle notification reads as finished", () => {
    const text = wrap(cat('<teammate-message teammate_id="waiter-1" color="blue">\n',
      '{"type":"idle_notification","from":"waiter-1","timestamp":"2026-11-15T02:03:00.024Z",',
      '"idleReason":"available","result":"The wait finished and I sent `OK`."}\n',
      "</teammate-message>"));
    const [parts, line, html] = run(
      `[teammateParts(${j(text)}), teammateLine(teammateParts(${j(text)})), teammateHtml(teammateParts(${j(text)}))]`);
    assert.deepEqual(parts.map((p) => [p.name, p.verb, p.text]),
                     [["waiter-1", "finished", "The wait finished and I sent `OK`."]]);
    assert.equal(line, "@waiter-1 finished: The wait finished and I sent `OK`.");
    assertIn("Teammate <span class=at>@waiter-1</span> finished", html);
    assertIn("<code>OK</code>", html);
    assertNotIn("idle_notification", html);
    assertNotIn("This came from", html);
  });

  it("plain messages and several in one turn", () => {
    const text = wrap(cat('<teammate-message teammate_id="a" color="green" summary="Status update">\n',
      "Two of three done.\n</teammate-message>\n\n",
      '<teammate-message teammate_id="b" color="yellow">\n',
      '{"type":"idle_notification","result":"OK"}\n</teammate-message>'));
    const parts = run(`teammateParts(${j(text)})`);
    assert.deepEqual(parts.map((p) => [p.name, p.summary, p.verb, p.text]),
                     [["a", "Status update", "", "Two of three done."], ["b", "", "finished", "OK"]]);
  });

  it("other text is left alone", () => {
    assert.equal(run(`teammateParts(${j("hello")})`), null);
    const mixed = 'Please look at this: <teammate-message teammate_id="x">hi</teammate-message>';
    assert.equal(run(`teammateParts(${j(mixed)})`), null);
  });
});

describe("GroupToolCalls", () => {
  const body = () => {
    const a = find(SCRIPT, "function renderBlock(b)");
    return between(SCRIPT, "const link =", "// -- end highlighting --") + "\n" +
      SCRIPT.slice(a, find(SCRIPT, "let logItems", a));
  };
  const TURN = { speaker: "claude", blocks: [
    { kind: "text", text: "on it" },
    { kind: "tool", name: "Bash", summary: "ls", id: "t1" },
    { kind: "result", text: "a", id: "t1" },
    { kind: "thinking", text: "hmm" },
    { kind: "tool", name: "Bash", summary: "pwd", id: "t2" },
    { kind: "result", text: "boom", is_error: true, id: "t2" },
    { kind: "tool", name: "Read", summary: "x.rs", id: "t3" },
    { kind: "result", text: "fn", id: "t3" },
    { kind: "text", text: "done" },
    { kind: "tool", name: "AskUserQuestion", summary: "q", id: "t4", questions: [] },
  ] };
  const run = (group, shape, opened, code) => evalJson(cat(
    "const renderText = t => '[' + t + ']';\n",
    "const teammateParts = () => null;\n",
    "const localStorage = {getItem: k => k === 'imperatorium.group' ? ", j(group ? "1" : "0"),
    " : k === 'imperatorium.shape' ? ", j(j(shape)), " : null};\n",
    "let html = '';\n",
    "const $ = () => ({classList: {toggle() {}}, set innerHTML(v) { html = v; }});\n",
    // Copy buttons are tested in copy-2026-12-14.test.mjs; here a block is its drawing.
    ESC, "\n", body(), "\nblockWrap = (it, b, k, html) => html;\n",
    code || cat("process.stdout.write(JSON.stringify(shapeBlocks(", j(TURN), ", 1, new Set(", j(opened || []), "))));")));

  it("off by default: no groups, and the View menu offers it unticked under the tool rows", () => {
    const got = run(false, {}, [], "drawShape(); process.stdout.write(JSON.stringify([shapeBlocks(" + j(TURN) + ", 1, new Set()), html]));");
    assertNotIn("tgroup", got[0]);
    assertIn("Group tool calls<input type=checkbox data-group>", got[1]);
    assertLess(got[1].indexOf('data-shape="result"'), got[1].indexOf("Group tool calls"));
    assertLess(got[1].indexOf("Group tool calls"), got[1].indexOf('data-shape="system"'));
  });

  it("on: each run of calls and results is one collapsed group", () => {
    const html = run(true, {});
    const groups = html.match(/<details class="tgroup"[^>]*>/g) || [];
    // Thinking between calls ends the run; the reply after them does too.
    assert.deepEqual(groups, ['<details class="tgroup" data-k="g1.1">', '<details class="tgroup" data-k="g1.4">']);
    assertIn('<span class="k">1 tool call</span><span class="ln">Bash</span></summary>', html);
    assertIn('<span class="k">2 tool calls</span><span class="ln">Bash, Read</span><span class="gf">1 failed</span>', html);
    assertLess(html.indexOf("[on it]"), html.indexOf("tgroup"));
    assertLess(html.lastIndexOf("</details>"), html.indexOf("[done]"));
  });

  it("a question card is never folded away", () => {
    const html = run(true, {});
    const after = html.slice(html.indexOf("[done]") + 6);
    assert.ok(after.length > 0, "the question card is drawn after the reply");
    assertNotIn("tgroup", after);
  });

  it("something hidden between calls does not end the run, and a group opened stays open", () => {
    const html = run(true, { thinking: "hidden" }, ["g1.1"]);
    const groups = html.match(/<details class="tgroup"[^>]*>/g) || [];
    assert.deepEqual(groups, ['<details class="tgroup" data-k="g1.1" open>']);
    assertIn('<span class="k">3 tool calls</span><span class="ln">Bash ×2, Read</span>', html);
  });

  it("inside a group each block keeps its own shape", () => {
    const html = run(true, { tool: "compact" });
    assertIn('<div class="gb"><details class="cmp" data-k="1.1">', html);
  });

  it("calls and results all hidden leave no group behind", () => {
    const html = run(true, { tool: "hidden", result: "hidden" });
    assertNotIn("tgroup", html);
  });

  it("opening a group is remembered and a search opens the one it is in", () => {
    assertIn('d.matches("details.cmp,details.tgroup")', SCRIPT);
    assertIn('details.cmp:not([open]),details.tgroup:not([open])', SCRIPT);
  });
});

describe("SentPromptShown", () => {
  const body = () => between(SCRIPT, "// -- a prompt just sent", "// -- following the end of the conversation");
  const run = (code) => evalJson(cat(
    ESC, "\n",
    "const SPEAKER = {you: 'you'};\n",
    "const renderText = t => '[' + t + ']';\n",
    "const teammateParts = t => t.startsWith('<teammate') ? [t] : null;\n",
    "const text = t => ({kind: 'text', text: t});\n",
    "let selected = 's1', logFollow = false, draws = 0;\n",
    "let logItems = [{speaker: 'you', blocks: [text('hello')]}, {speaker: 'claude', blocks: []}];\n",
    "const drawLog = () => { draws++; };\n",
    "const copyButton = (a, w) => '<cp ' + a + '>', withCodeCopy = h => '{' + h + '}';\n",
    body(), "\n", code));

  it("shows at once as sending, then as sent and waiting for Claude", () => {
    const got = run(cat(
      "const p = addPending('s1', 'fix it');",
      "const a = pendingHtml(p);",
      "settleSend('s1', p, {ok: true}, 'sent');",
      "process.stdout.write(JSON.stringify([a, pendingHtml(p), draws, logFollow, p.base]));"));
    assertIn('<div class="turn you-turn pend sending" data-pend="1"><div class="who you">you<span class="pnote">sending…</span></div><div class=blk><cp data-cpp="1">{[fix it]}</div></div>', got[0]);
    assertIn('<span class="pnote">sent - waiting for Claude to respond</span>', got[1]);
    assertIn('data-unpend="1"', got[1]);
    assert.equal(got[2], 2);
    assert.equal(got[3], true);
    assert.equal(got[4], 1);
  });

  it("goes once the conversation has one more turn of yours", () => {
    const got = run(cat(
      "const p = addPending('s1', 'one'); settleSend('s1', p, {ok: true}, 'sent');",
      "const q = addPending('s1', 'two'); settleSend('s1', q, {ok: true}, 'sent');",
      "const you = {speaker: 'you', blocks: [text('x')]}, mate = {speaker: 'you', blocks: [text('<teammate>hi')]};",
      "const list = pendingSent.s1;",
      "process.stdout.write(JSON.stringify([",
      " settlePending(list, logItems).length,",
      " settlePending(list, logItems.concat([mate])).length,",
      " settlePending(list, logItems.concat([you])).map(p => p.text),",
      " settlePending(list, logItems.concat([you, you])).length]));"));
    assert.deepEqual(got, [2, 2, ["two"], 0]);
  });

  it("one not sent says why, no longer counts, and stays until dismissed", () => {
    const got = run(cat(
      "const p = addPending('s1', 'one'); const q = addPending('s1', 'two');",
      "settleSend('s1', p, {ok: false, error: 'no such session'}, 'sent');",
      "settleSend('s1', q, {ok: true}, 'sent');",
      "const left = settlePending(pendingSent.s1, logItems);",
      "const h = pendingHtml(p);",
      "dropPending(p.id);",
      "process.stdout.write(JSON.stringify([q.base, left.map(x => x.text), h, pendingSent.s1.length]));"));
    assert.equal(got[0], 1);
    // "two" was sent before "one" was refused: it is not going on after it.
    assert.deepEqual(got[1], ["one", "two"]);
    assertIn('pend failed', got[2]);
    assertIn("not sent - no such session", got[2]);
    assert.equal(got[3], 1);
  });

  it("one not sent goes once you go on: a prompt sent after it, or one more turn of yours", () => {
    // 2026-11-18: a bare /model's refusal stayed up through the prompts after it.
    const got = run(cat(
      "const p = addPending('s1', '/model');",
      "settleSend('s1', p, {ok: false, error: '/model opens a menu in the terminal'}, 'sent');",
      "const you = {speaker: 'you', blocks: [text('x')]};",
      "const alone = settlePending(pendingSent.s1, logItems).map(x => x.text);",
      "const typed = settlePending(pendingSent.s1, logItems.concat([you])).map(x => x.text);",
      "const q = addPending('s1', 'go on');",
      "const sending = settlePending(pendingSent.s1, logItems).map(x => x.text);",
      "settleSend('s1', q, {ok: false, error: 'busy'}, 'sent');",
      "const bothFailed = settlePending(pendingSent.s1, logItems).map(x => x.text);",
      "const r = addPending('other', 'elsewhere');",
      "settleSend('other', r, {ok: false, error: 'no'}, 'sent');",
      "const unseen = settlePending(pendingSent.other, logItems.concat([you, you])).length;",
      "process.stdout.write(JSON.stringify([alone, typed, sending, bothFailed, unseen]));"));
    assert.deepEqual(got[0], ["/model"]);
    assert.deepEqual(got[1], []);
    assert.deepEqual(got[2], ["go on"]);
    // a prompt refused after it is not going on either: both stay
    assert.deepEqual(got[3], ["/model", "go on"]);
    // turns are only counted for the session it was sent to while selected
    assert.equal(got[4], 1);
  });

  it("prompts that come back joined in one turn each count, so the last one's note goes too", () => {
    // 2026-11-17: two sends, each stopped with Esc before any reply, then a
    // third: the conversation had the first two as one turn of yours.
    const got = run(cat(
      "['one', 'two', 'three'].forEach(t => { const p = addPending('s1', t); settleSend('s1', p, {ok: true}, 'sent'); });",
      "const joined = {speaker: 'you', blocks: [text('one'), text('two')]};",
      "const third = {speaker: 'you', blocks: [text('three')]};",
      "const marker = {speaker: 'you', blocks: [text('[Request interrupted by user]')]};",
      "const task = {speaker: 'you', note: 'task', blocks: [text('a task finished')]};",
      "const list = pendingSent.s1;",
      "process.stdout.write(JSON.stringify([",
      " settlePending(list, logItems.concat([joined])).map(p => p.text),",
      " settlePending(list, logItems.concat([joined, {speaker: 'claude', blocks: []}, third])).length,",
      " settlePending(list, logItems.concat([marker, task])).length]));"));
    assert.deepEqual(got, [["three"], 0, 3]);
  });

  it("Send and Send As Typed show it; a background send, which starts another session, does not", () => {
    assertIn('const p = mode === "background" ? null : addPending(key(s), text);', SCRIPT);
    assertIn("const p = addPending(key(s), text);\n  let r;\n  try { r = await post(\"/api/typed\"", SCRIPT);
    assertIn("pendingSent[selected] = settlePending(pendingSent[selected] || [], logItems);", SCRIPT);
  });
});
