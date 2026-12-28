// The file viewer (fileview.js) and the dock it shows in (dock.js), 2026-12-25:
// a path in the chat offers View in window / View split screen; Markdown,
// code, logs, diffs, JSON, JSON Lines, CSV and TSV each drawn their way.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { SHARED, SCRIPT, CSS, WEB, between, evalJson, evalJs, j, cat, render, renderShell, assertIn, assertNotIn } from "./load.mjs";

const FILEVIEW = readFileSync(join(WEB, "fileview.js"), "utf8");
const DOCK = readFileSync(join(WEB, "dock.js"), "utf8");
// The viewer's pure part, with shared.js (the renderers it draws with).
const PURE = cat(SHARED, "\n", between(FILEVIEW, "// Pure: what the viewer shows a path as", "// -- the viewer ----"));
const run = (expr) => evalJson(cat(PURE, "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
const html = (expr) => evalJs(cat(PURE, "\nprocess.stdout.write(", expr, ");"));

describe("ViewKinds", () => {
  it("each tier 1 type is viewed its way, and the rest is left to Open", () => {
    const kinds = run(`${j(["docs/report.md", "README.markdown", "src/main.rs:120", "a.py", "run.log", "notes.txt",
      "fix.patch", "x.diff", "package.json", "events.jsonl", "data.csv", "data.tsv", "Dockerfile", ".env.local",
      "shot.png", "spec.pdf", "setup.exe", "doc.docx", "C:\\\\w\\\\Makefile"])}.map(viewKind)`);
    assert.deepEqual(kinds, ["md", "md", "code", "code", "text", "text", "diff", "diff", "json", "jsonl", "csv", "tsv",
      "code", "code", "", "", "", "", "code"]);
  });

  it("the chat's :line, :line:col and :a-b are the lines, never a drive", () => {
    assert.deepEqual(run(`["src/a.rs:12", "src/a.rs:12:4", "src/a.rs:12-30", "C:\\\\x\\\\a.py", "a.txt:note", "\`b.md\`"].map(viewTarget)`), [
      {path: "src/a.rs", line: 12, end: 0}, {path: "src/a.rs", line: 12, end: 0}, {path: "src/a.rs", line: 12, end: 30},
      {path: "C:\\x\\a.py", line: 0, end: 0}, {path: "a.txt:note", line: 0, end: 0}, {path: "b.md", line: 0, end: 0}]);
  });

  it("code is highlighted as its language", () => {
    assert.deepEqual(run(`["a.ts", "b.py", "c.ps1", "d.yml", "Dockerfile", "e.unknown"].map(viewLang)`),
      ["c", "py", "ps", "yaml", "sh", ""]);
  });
});

describe("ViewDrawing", () => {
  it("Markdown is drawn as the chat draws it, each heading anchored for Contents", () => {
    const d = run(`viewDoc("md", "---\\ntitle: r\\n---\\n# Report\\n\\nSome **bold**.\\n\\n## Findings\\n## Findings\\n- one", {})`);
    assertIn('<div class="h h1" id="fvh-report">Report</div>', d.html);
    assertIn('id="fvh-findings"', d.html);
    assertIn('id="fvh-findings-1"', d.html, "a repeated heading gets its own anchor");
    assertIn("<b>bold</b>", d.html);
    assertIn('class="code fvfront"', d.html, "front matter shows as code");
    assertNotIn("title: r</div>", d.html);
    assert.deepEqual(d.heads.map(h => [h.level, h.slug]), [[1, "report"], [2, "findings"], [2, "findings-1"]]);
  });

  it("code is numbered and its :line marked", () => {
    const out = html(`viewDoc("code", "fn a() {}\\nfn b() {}\\nfn c() {}\\n", {path: "x.rs", line: 2}).html`);
    assertIn('<span class="fl" data-n="1">', out);
    assertIn('<span class="fl hit" data-n="2">', out);
    assertIn('<span class="tk-kw">fn</span>', out);
    assert.equal(out.split('class="fl').length - 1, 3, "no empty line for the last newline");
  });

  it("a range is marked line by line", () => {
    const out = html(`viewDoc("text", "a\\nb\\nc\\nd", {line: 2, end: 3}).html`);
    assert.equal(out.split("fl hit").length - 1, 2);
  });

  it("a log has its failures and passes marked", () => {
    const out = html(`viewDoc("text", "3 passed\\nERROR: boom", {}).html`);
    assertIn('<span class="sg-pass">3 passed</span>', out);
    assertIn('<span class="sg-err">ERROR</span>', out);
  });

  it("a diff tells added from removed", () => {
    const out = html(`viewDoc("diff", "--- a/x\\n+++ b/x\\n@@ -1 +1 @@\\n-old\\n+new", {}).html`);
    assertIn('<span class="dl-r">-old</span>', out);
    assertIn('<span class="dl-a">+new</span>', out);
  });

  it("JSON is pretty-printed; JSON that is not strict shows as written, said", () => {
    const ok = run(`viewDoc("json", '{"a":[1,2]}', {})`);
    assertIn('data-n="4"', ok.html);
    assertIn("pretty-printed", ok.note);
    const bad = run(`viewDoc("json", '{"a": 1, // note\\n}', {})`);
    assert.equal(bad.warn, true);
    assertIn("not strict JSON", bad.note);
  });

  it("JSON Lines: a record per line, a bad line said and kept", () => {
    const d = run(`viewDoc("jsonl", '{"a":1}\\n\\nnope\\n{"b":2}\\n', {})`);
    assert.equal(d.html.split('class="fvrec"').length - 1, 2);
    assertIn("line 3: not JSON", d.html);
    assert.equal(d.note, "3 records · 1 not JSON");
  });

  it("CSV: quoted fields, quotes and line breaks in them; numbers right-aligned", () => {
    assert.deepEqual(run(`parseDelimited('a,b\\n"x, y","say ""hi"""\\r\\n"two\\nlines",3\\n', ",")`),
      [["a", "b"], ["x, y", 'say "hi"'], ["two\nlines", "3"]]);
    const d = run(`viewDoc("csv", "name,n\\nalpha,1\\nbeta,2.5\\n", {})`);
    assertIn('<th class="n">n</th>', d.html);
    assertIn('<td class="n">2.5</td>', d.html);
    assertIn("<td>alpha</td>", d.html);
    assert.equal(d.note, "2 rows · 2 columns");
    const t = run(`viewDoc("tsv", "a\\tb\\n1\\t<x>", {})`);
    assertIn("<td>&lt;x&gt;</td>", t.html, "cells are escaped");
  });

  it("a big table shows its first rows and says so", () => {
    const d = run(`viewDoc("csv", "n\\n" + Array.from({length: 5003}, (_, i) => i).join("\\n"), {})`);
    assertIn("showing the first 5,000", d.note);
  });

  it("Raw shows the file as written, numbered", () => {
    const out = html(`viewDoc("md", "# T\\n**b**", {raw: true}).html`);
    assertIn('data-n="2">**b**', out);
    assertNotIn("<b>", out);
  });

  it("a file's HTML is text, never markup", () => {
    for (const kind of ["md", "code", "text", "json"]) {
      const out = html(`viewDoc(${j(kind)}, "<img src=x onerror=alert(1)>", {path: "a.html"}).html`);
      assertNotIn("<img", out, kind);
    }
  });
});

describe("ViewLinks", () => {
  it("a Markdown link to a file is a path, shown by its text, always a link", () => {
    const out = render("see [the report](docs/report.md) and [usage](#usage-notes)");
    assertIn('<span class="pth mdlink" data-copy="docs/report.md"', out);
    assertIn(">the report</span>", out);
    assertIn('<a class="anc" href="#" data-anchor="usage-notes">usage</a>', out);
  });

  it("a scheme stays text and prose brackets are not links", () => {
    const out = render("[x](javascript:alert(1)) and a[0](y) and [mail](mailto:a@b.c)");
    assertNotIn("mdlink", out);
    assertNotIn("<a ", out);
    assertIn('class="pth mdlink" data-copy="C:\\w\\a.md"', render("[a](C:\\w\\a.md)"));
  });

  it("a link in a file is from that file's folder", () => {
    assert.deepEqual(run(`[
      viewJoin("C:\\\\w\\\\docs\\\\r.md", "other.md"),
      viewJoin("C:\\\\w\\\\docs\\\\r.md", "../src/a.rs#L3"),
      viewJoin("C:\\\\w\\\\docs\\\\r.md", "./img/x.png"),
      viewJoin("/home/u/docs/r.md", "../a.md"),
      viewJoin("C:\\\\w\\\\r.md", "D:\\\\x.md"),
      viewJoin("C:\\\\w\\\\r.md", "~/n.md"),
    ]`), ["C:\\w\\docs\\other.md", "C:\\w\\src\\a.rs", "C:\\w\\docs\\img\\x.png", "/home/u/a.md", "D:\\x.md", "~/n.md"]);
  });
});

describe("TheDock", () => {
  it("sits beside the main column, with its grip, in the page", () => {
    const page = renderShell();
    const app = page.slice(page.indexOf("<div id=app>"), page.indexOf("<div id=quickbox"));
    assert.ok(app.indexOf("<div id=dockgrip") > app.indexOf("<div id=main>"), "after the main column");
    for (const id of ["dock", "dockhd", "dockname", "docksub", "docktools", "docklayout", "dockclose", "dockbody"])
      assertIn(`id=${id}`, app);
    assertIn("<div id=dock role=region", app);
    assertIn(" hidden></div><div id=dock", app, "the grip starts hidden");
  });

  it("full takes the main column's place; split shares the room; narrow, split is full", () => {
    assertIn("#app.dock-full #main{display:none}", CSS);
    assertIn("#app.dock-split #dock{flex:0 0 50%", CSS);
    const narrow = CSS.slice(CSS.lastIndexOf("@media (max-width:760px){"));
    assertIn("#app.dock-split #main{display:none}", narrow);
  });

  it("another session or view takes a full dock's place back; a split one stays", () => {
    assertIn('if (id !== selected && typeof dockYield === "function") dockYield();', SCRIPT);
    assertIn('if (v !== "session" && typeof dockYield === "function") dockYield();', SCRIPT);
    assertIn('function dockYield(){ if (dockNow && dockNow.layout === "full") dockClose(); }', DOCK);
  });

  it("Esc waits for a pop-up, menu or the Path Menu, then closes it", () => {
    const esc = DOCK.slice(DOCK.indexOf("// Esc closes it"));
    assertIn('$("#pathmenu").hidden', esc);
    assertIn("openPopupName()", esc);
    assertIn('dockNow.layout !== "full" && !$("#dock").contains(document.activeElement)', esc);
  });

  it("the split's share is kept and clamped", () => {
    const share = evalJson(cat(
      "let dockNow = null; const $ = () => ({offsetWidth: 0, style: {}});\n",
      "const store = {}; const localStorage = {getItem: k => store[k] || null, setItem: (k, v) => { store[k] = v; }};\n",
      "let dockShare = .5;\n",
      between(DOCK, "// The split's share", "function dockClose"),
      between(DOCK, "function dockSetShare", "$(\"#dockgrip\").addEventListener"),
      "dockSetShare(.95); const a = dockShare; dockSetShare(.1); const b = dockShare; dockSetShare(.6);\n",
      "process.stdout.write(JSON.stringify([a, b, store['imperatorium.dockShare']]));"));
    assert.deepEqual(share, [0.8, 0.2, "0.600"]);
  });
});

describe("PathMenuView", () => {
  it("a file the viewer reads is offered in window or split screen, first", () => {
    const menu = SCRIPT.slice(SCRIPT.indexOf("function openPathMenu("), SCRIPT.indexOf("function closePathMenu("));
    assertIn("const viewable = !!viewKind(p);", menu);
    assert.ok(menu.indexOf("View in window") < menu.indexOf("View split screen"));
    assert.ok(menu.indexOf("View split screen") < menu.indexOf('data-pact="open"'));
    assertIn('viewFile(path, session, how === "view-full" ? "full" : "split", from);', SCRIPT);
  });

  it("a remote session's file cannot be viewed", () => {
    const menu = SCRIPT.slice(SCRIPT.indexOf("function openPathMenu("), SCRIPT.indexOf("function closePathMenu("));
    assertIn('data-pact="view-full"${remote ? ` disabled', menu);
    assertIn('data-pact="view-split"${remote ? ` disabled', menu);
  });
});
