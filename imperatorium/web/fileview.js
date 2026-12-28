// -- the file viewer (2026-12-25) ---------------------------------------------------
// User request: agents write their reports as .md files and say "report
// written to docs/report.md"; reading one meant another program. A path in
// the chat now offers View in window / View split screen (the Path Menu,
// boot.js), and the file shows in the dock (dock.js), in the chat's place or
// beside it:
//   Markdown       rendered as the chat renders Claude's text, with a
//                  Contents list; its links to other files and headings work
//   source code    highlighted, numbered, opened at the chat's :line
//   logs and text  numbered, with failures, passes and warnings marked
//   diffs          added and removed lines told apart
//   JSON, JSONL    pretty-printed (a record per line for JSON Lines)
//   CSV, TSV       a table, numbers right-aligned
// Raw shows the file as it is where the rendering differs. The file is read
// again as it changes (an agent still writing its report), every 2 s while
// it shows. /api/read_file reads it: only the window, only this machine's
// files, at most 2 MB, never a binary.

// Pure: what the viewer shows a path as, by its extension ("" for a file it
// leaves to Open: images, documents, programs).
const VIEW_EXT = {
  md: "md", markdown: "md", mdx: "md", mkd: "md", mdown: "md",
  txt: "text", text: "text", log: "text", out: "text", err: "text", rst: "text", adoc: "text",
  diff: "diff", patch: "diff",
  json: "json", jsonc: "json", json5: "json", geojson: "json", ipynb: "json",
  jsonl: "jsonl", ndjson: "jsonl",
  csv: "csv", tsv: "tsv",
};
const VIEW_CODE = new Set(("py pyi pyw js mjs cjs jsx ts tsx mts cts java c h cc cpp cxx hpp hh cs go rs kt kts swift " +
  "php css scss sass less dart scala sh bash zsh fish ps1 psm1 psd1 bat cmd yml yaml toml ini cfg conf properties " +
  "html htm xml xsd xsl svg vue svelte sql rb lua r pl pm ex exs erl hs ml fs fsx clj gradle cmake mk lock env " +
  "gitignore gitattributes editorconfig dockerignore proto graphql gql tf hcl nix zig").split(" "));
const VIEW_NAMES = {dockerfile: "code", makefile: "code", license: "text", readme: "text", changelog: "text",
  procfile: "code", gemfile: "code", rakefile: "code", "cmakelists.txt": "code"};
// The language codeHtml highlights an extension as (LANG_OF covers the rest).
const VIEW_LANG = {pyw: "py", mts: "c", cts: "c", cxx: "c", hpp: "c", hh: "c", kts: "c", sass: "c", less: "c",
  zsh: "sh", fish: "sh", psm1: "ps", psd1: "ps", bat: "", cmd: "", cfg: "yaml", conf: "yaml", properties: "yaml",
  htm: "html", xsd: "html", xsl: "html", svelte: "html", env: "sh", gitignore: "sh", gitattributes: "sh",
  editorconfig: "yaml", dockerignore: "sh", tf: "c", hcl: "c", zig: "c", proto: "c", graphql: "c", gql: "c",
  gradle: "c", lock: "yaml", ipynb: "json", geojson: "json", json5: "json"};

// Pure: `raw` without the :line, :line:col or :a-b the chat puts after a
// path (opener::strip_line), and the lines it names.
function viewTarget(raw){
  let s = String(raw || "").trim().replace(/^[`"']+|[`"']+$/g, "");
  // The number next to the path is the line ("a.rs:12:4": 12, its column dropped).
  let m = null;
  for (let n = 0; n < 2; n++){
    const k = /:(\d+)(?:-(\d+))?$/.exec(s);
    if (!k || k.index < 2) break;
    m = k;
    s = s.slice(0, k.index);
  }
  const line = m ? +m[1] : 0, end = m && m[2] ? +m[2] : 0;
  return {path: s, line, end: end >= line ? end : 0};
}
function viewName(p){ return String(p).replace(/[\\/]+$/, "").split(/[\\/]/).pop() || String(p); }
function viewExt(p){
  const name = viewName(p).toLowerCase(), i = name.lastIndexOf(".");
  return i < 0 ? "" : name.slice(i + 1);
}
function viewKind(raw){
  const p = viewTarget(raw).path, name = viewName(p).toLowerCase(), ext = viewExt(p);
  if (VIEW_NAMES[name]) return VIEW_NAMES[name];
  if (/^\.env(?:\.|$)/.test(name)) return "code";
  if (VIEW_EXT[ext]) return VIEW_EXT[ext];
  return VIEW_CODE.has(ext) ? "code" : "";
}
function viewLang(p){
  const ext = viewExt(p), name = viewName(p).toLowerCase();
  if (name === "dockerfile" || name === "makefile" || name === "procfile" || /^\.env(?:\.|$)/.test(name)) return "sh";
  if (ext in VIEW_LANG) return VIEW_LANG[ext];
  return LANG_OF[ext] || "";
}

// -- drawing a file -----------------------------------------------------------------
// Past this much text, code is not highlighted (the tokenizer is per page
// load, and a 2 MB file would hold the window up).
const VIEW_HL_MAX = 400000;
const VIEW_ROWS_MAX = 5000;
const VIEW_RECS_MAX = 2000;

// Pure: lines of drawn html (one per source line, as codeHtml, markPlain and
// diffCodeHtml give them) numbered, the lines `line`..`end` marked.
function numbered(htmlLines, line, end, cls){
  const last = end || line;
  return `<pre class="code fvl${cls ? " " + cls : ""}">` + htmlLines.map((h, i) => {
    const n = i + 1, hit = line && n >= line && n <= last;
    return `<span class="fl${hit ? " hit" : ""}" data-n="${n}">${h}\n</span>`;
  }).join("") + "</pre>";
}
const viewLines = s => String(s).replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n");
function rawHtml(text, lang, line, end){
  const src = viewLines(text).join("\n");
  return numbered(codeHtml(src, src.length > VIEW_HL_MAX ? "" : lang).split("\n"), line, end);
}

// Pure: Markdown as the chat draws it, each heading given an anchor; and
// the headings, for the Contents list. A YAML front matter block shows as
// code above it.
function mdDoc(text){
  let src = String(text).replace(/\r\n?/g, "\n"), front = "";
  const fm = /^---\n([\s\S]*?)\n(?:---|\.\.\.)\n/.exec(src);
  if (fm){ front = `<pre class="code fvfront" data-lang="yaml">${codeHtml(fm[1], "yaml")}</pre>`; src = src.slice(fm[0].length); }
  const heads = [], seen = {};
  const html = renderText(src).replace(/<div class="h h([1-6])">([\s\S]*?)<\/div>/g, (_, lvl, inner) => {
    const text = unHtml(inner);
    let slug = slugOf(text) || "section";
    if (seen[slug] !== undefined) slug += "-" + (++seen[slug]); else seen[slug] = 0;
    heads.push({level: +lvl, text, slug});
    return `<div class="h h${lvl}" id="fvh-${esc(slug)}">${inner}</div>`;
  });
  return {html: `<div class="fvmd">${front}${html}</div>`, heads};
}
// Pure: the text of drawn html.
const unHtml = h => String(h).replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">")
  .replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, "&").trim();

// Pure: CSV (RFC 4180: quoted fields, "" inside them, line breaks inside
// quotes) or TSV rows.
function parseDelimited(text, sep){
  const rows = [], s = String(text).replace(/^﻿/, "");
  let row = [], cell = "", q = false;
  for (let i = 0; i < s.length; i++){
    const c = s[i];
    if (q){
      if (c === '"'){ if (s[i + 1] === '"'){ cell += '"'; i++; } else q = false; }
      else cell += c;
    } else if (c === '"' && cell === "") q = true;
    else if (c === sep){ row.push(cell); cell = ""; }
    else if (c === "\n" || c === "\r"){
      if (c === "\r" && s[i + 1] === "\n") i++;
      row.push(cell); rows.push(row); row = []; cell = "";
    } else cell += c;
  }
  if (cell !== "" || row.length) { row.push(cell); rows.push(row); }
  return rows;
}
const NUMERIC = /^\s*[-+]?(?:\d[\d,]*(?:\.\d*)?|\.\d+)(?:[eE][-+]?\d+)?\s*%?\s*$/;
function tableDoc(text, sep){
  const rows = parseDelimited(text, sep);
  if (!rows.length) return {html: `<div class="fvnote">empty</div>`, note: ""};
  const head = rows[0], body = rows.slice(1, 1 + VIEW_ROWS_MAX);
  const width = Math.max(head.length, ...body.map(r => r.length));
  const num = Array.from({length: width}, (_, c) => {
    const vals = body.map(r => r[c]).filter(v => v !== undefined && v.trim() !== "");
    return vals.length > 0 && vals.every(v => NUMERIC.test(v));
  });
  const cell = (tag, v, c) => `<${tag}${num[c] ? ' class="n"' : ""}>${esc(v === undefined ? "" : v)}</${tag}>`;
  const tr = (tag, r) => "<tr>" + Array.from({length: width}, (_, c) => cell(tag, r[c], c)).join("") + "</tr>";
  const more = rows.length - 1 - body.length;
  return {
    html: `<div class="tbl fvtbl"><table><thead>${tr("th", head)}</thead><tbody>${body.map(r => tr("td", r)).join("")}</tbody></table></div>`,
    note: `${(rows.length - 1).toLocaleString()} row${rows.length === 2 ? "" : "s"} · ${width} column${width === 1 ? "" : "s"}` +
      (more > 0 ? ` · showing the first ${VIEW_ROWS_MAX.toLocaleString()} (Raw shows them all)` : ""),
  };
}
function jsonDoc(text, line, end){
  try {
    const v = JSON.parse(String(text).replace(/^﻿/, ""));
    return {html: rawHtml(JSON.stringify(v, null, 2), "json"), note: "pretty-printed (Raw: as written)"};
  } catch (e) {
    return {html: rawHtml(text, "json", line, end), note: `not strict JSON (${e.message}): shown as written`, warn: true};
  }
}
function jsonlDoc(text){
  const lines = viewLines(text);
  let shown = 0, bad = 0;
  const recs = [];
  for (let i = 0; i < lines.length && shown < VIEW_RECS_MAX; i++){
    const l = lines[i];
    if (!l.trim()) continue;
    shown++;
    try {
      const pretty = JSON.stringify(JSON.parse(l), null, 2);
      recs.push(`<div class="fvrec"><div class="fvrh">line ${i + 1}</div><pre class="code" data-lang="json">${codeHtml(pretty, pretty.length > VIEW_HL_MAX ? "" : "json")}</pre></div>`);
    } catch (e) {
      bad++;
      recs.push(`<div class="fvrec bad"><div class="fvrh">line ${i + 1}: not JSON (${esc(e.message)})</div><pre class="code">${esc(l)}</pre></div>`);
    }
  }
  const total = lines.filter(l => l.trim()).length;
  return {html: recs.join("") || `<div class="fvnote">empty</div>`,
    note: `${total.toLocaleString()} record${total === 1 ? "" : "s"}` + (bad ? ` · ${bad} not JSON` : "") +
      (total > shown ? ` · showing the first ${VIEW_RECS_MAX.toLocaleString()} (Raw shows them all)` : ""), warn: !!bad};
}

// Pure: a file drawn as `kind` ({html, note, warn, heads}); `raw` draws it
// as written, numbered.
function viewDoc(kind, text, o){
  const {raw, line, end, path} = o || {};
  const lang = kind === "md" ? "" : kind === "json" || kind === "jsonl" ? "json" : viewLang(path || "");
  if (raw) return {html: rawHtml(text, kind === "code" ? lang : kind === "diff" ? "" : kind === "json" ? "json" : "", line, end)};
  if (kind === "md") return mdDoc(text);
  if (kind === "code") return {html: rawHtml(text, lang, line, end)};
  if (kind === "diff") return {html: numbered(diffCodeHtml(viewLines(text).join("\n")).split("\n"), line, end, "dif")};
  if (kind === "json") return jsonDoc(text, line, end);
  if (kind === "jsonl") return jsonlDoc(text);
  if (kind === "csv" || kind === "tsv") return tableDoc(text, kind === "csv" ? "," : "\t");
  return {html: numbered(viewLines(text).map(markPlain), line, end, "fvtext")};
}
// Kinds whose drawing differs from the file as written: they get Raw.
const VIEW_HAS_RAW = new Set(["md", "json", "jsonl", "csv", "tsv"]);

// Pure: `rel` (a link in a file) from the folder of `file` it is in.
function viewJoin(file, rel){
  const r = String(rel).split("#")[0];
  if (!r) return file;
  if (/^(?:[A-Za-z]:[\\/]|[\\/]|~[\\/])/.test(r)) return r;
  const win = /\\/.test(file) || /^[A-Za-z]:/.test(file), sep = win ? "\\" : "/";
  const parts = String(file).split(/[\\/]/);
  parts.pop();
  for (const seg of r.split(/[\\/]/)){
    if (seg === "" || seg === ".") continue;
    if (seg === ".." && parts.length > 1 && parts[parts.length - 1] !== "..") parts.pop();
    else parts.push(seg);
  }
  return parts.join(sep);
}
const viewSize = n => n < 1024 ? n + " B" : n < 1048576 ? (n / 1024).toFixed(n < 10240 ? 1 : 0) + " KB" : (n / 1048576).toFixed(1) + " MB";

// -- the viewer ---------------------------------------------------------------------
// `fv`: the file showing - as asked (`asked`, with its :line) and as read
// (`path`, on this machine), its session, kind, text, when it was written,
// Raw, and the files it was reached from (Back).
let fv = null, fvBusy = false;

// Show `raw` (a path as the chat wrote it, relative to `session`'s folder)
// in the dock, `layout` "full" or "split". `within`: reached from the file
// showing (a link in it), so Back returns there.
async function viewFile(raw, session, layout, within){
  const t = viewTarget(raw), kind = viewKind(raw) || "text";
  const back = within && fv ? [...fv.back, {asked: fv.asked, session: fv.session, top: $("#dockbody").scrollTop}] : [];
  const body = dockOpen({owner: "file", layout, title: viewName(t.path), sub: t.path, onClose: () => { fv = null; }});
  body.innerHTML = `<div class="fvwait">reading ${esc(viewName(t.path))}&#8230;</div>`;
  fv = {asked: raw, path: t.path, session, kind, text: "", mtime: 0, raw: false, line: t.line, end: t.end,
        back, size: 0, truncated: false, gone: "", read: 0};
  fvTools();
  const me = fv;
  let r;
  try { r = await post("/api/read_file", {path: raw, session_id: session}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (fv !== me) return;
  if (!r.ok){
    fvTools();
    body.innerHTML = `<div class="fvnote warn">${esc(r.error || "could not read it")}</div>`;
    return;
  }
  Object.assign(fv, {path: r.path, text: r.text, mtime: r.mtime, size: r.size, truncated: !!r.truncated, read: Date.now()});
  fvDraw(true);
}
// Back to the file the one showing was reached from, where it was scrolled to.
async function viewBack(){
  if (!fv || !fv.back.length) return;
  const prev = fv.back[fv.back.length - 1], rest = fv.back.slice(0, -1);
  await viewFile(prev.asked, prev.session, dockNow ? dockNow.layout : "split", false);
  if (!fv) return;
  fv.back = rest;
  fvTools();
  $("#dockbody").scrollTop = prev.top;
}

function fvTools(){
  if (!fv) return;
  const doc = fv.doc || {};
  const heads = (doc.heads || []).filter(h => h.level <= 3);
  const toc = heads.length >= 2 && !fv.raw ? `<select class="tiny" data-fv="toc" title="go to a heading" aria-label="contents">` +
    `<option value="">Contents</option>` + heads.map(h =>
      `<option value="${esc(h.slug)}">${" ".repeat(h.level - 1)}${esc(h.text.slice(0, 80))}</option>`).join("") + `</select>` : "";
  const ready = !!fv.read;
  dockTools(
    (fv.back.length ? `<button class="ghost sm" data-fv="back" title="back to ${esc(viewName(viewTarget(fv.back[fv.back.length - 1].asked).path))}">&#8592; Back</button>` : "") +
    toc +
    (ready && VIEW_HAS_RAW.has(fv.kind) ? `<button class="ghost sm${fv.raw ? " on" : ""}" data-fv="raw" aria-pressed="${fv.raw}" ` +
      `title="${fv.raw ? "show it rendered" : "show the file as written"}">${fv.raw ? "Rendered" : "Raw"}</button>` : "") +
    `<button class="ghost sm" data-fv="reload" title="read it again now (it is read again by itself when it changes)">Reload</button>` +
    `<button class="ghost sm" data-fv="open" title="open it with the program its type is associated with">Open</button>` +
    `<button class="ghost sm" data-fv="reveal" title="open the folder it is in, with it selected">Folder</button>` +
    `<button class="ghost sm" data-fv="copy" title="copy its path">Copy path</button>`);
}
function fvSub(){
  if (!fv) return;
  const bits = [fv.path];
  if (fv.read) bits.push(viewSize(fv.size));
  if (fv.gone) bits.push(fv.gone);
  dockHead(viewName(fv.path), bits.join(" · "), fv.path);
}
// Draw the file. `jump`: scroll to its :line (or the top) - else keep the
// place, as a live reload must.
function fvDraw(jump){
  if (!fv) return;
  const body = $("#dockbody"), top = body.scrollTop;
  const doc = fv.doc = viewDoc(fv.kind, fv.text, {raw: fv.raw, line: fv.line, end: fv.end, path: fv.path});
  const notes = [];
  if (fv.truncated) notes.push([`only the first ${viewSize(fv.text.length)} of ${viewSize(fv.size)} is shown - Open shows all of it`, true]);
  if (doc.note) notes.push([doc.note, !!doc.warn]);
  body.className = "fv-" + fv.kind + (fv.raw ? " fv-raw" : "");
  body.innerHTML = notes.map(([n, w]) => `<div class="fvnote${w ? " warn" : ""}">${esc(n)}</div>`).join("") + doc.html;
  fvTools();
  fvSub();
  if (!jump){ body.scrollTop = top; return; }
  const hit = body.querySelector(".fl.hit");
  if (hit) hit.scrollIntoView({block: "center"}); else body.scrollTop = 0;
}

// Read it again when it has changed (`force`: whether or not).
async function fvRefresh(force){
  if (!fv || !fv.read || fvBusy) return;
  const me = fv;
  fvBusy = true;
  let r;
  try { r = await post("/api/read_file", force ? {path: me.path} : {path: me.path, if_mtime: me.mtime}); }
  catch (e) { r = null; }
  finally { fvBusy = false; }
  if (fv !== me || !r) return;
  if (!r.ok){
    const was = me.gone;
    me.gone = /^not found/.test(r.error || "") ? "deleted - showing what it was" : (r.error || "could not read it");
    if (was !== me.gone) fvSub();
    return;
  }
  me.gone = "";
  if (r.same){ fvSub(); return; }
  Object.assign(me, {text: r.text, mtime: r.mtime, size: r.size, truncated: !!r.truncated, read: Date.now()});
  fvDraw(false);
}
whileVisible(2000, () => { if (fv && dockShown("file")) fvRefresh(false); });

$("#docktools").addEventListener("click", e => {
  const b = e.target.closest("[data-fv]");
  if (!b || !fv || !dockShown("file")) return;
  const what = b.dataset.fv;
  if (what === "back") viewBack();
  else if (what === "raw"){ fv.raw = !fv.raw; fvDraw(true); }
  else if (what === "reload") fvRefresh(true);
  else if (what === "copy")
    navigator.clipboard.writeText(fv.path).then(() => { $("#say").textContent = "copied: " + fv.path; }, () => {});
  else if (what === "open" || what === "reveal"){
    const path = fv.path;
    post("/api/open_path", {path, reveal: what === "reveal"}).then(r => {
      $("#say").textContent = r.ok ? (what === "reveal" ? "shown in its folder: " : "opened: ") + (r.path || path) : (r.error || "could not open it");
    }, () => { $("#say").textContent = "the dispatcher did not answer"; });
  }
});
$("#docktools").addEventListener("change", e => {
  const s = e.target.closest("[data-fv=toc]");
  if (!s || !s.value) return;
  const h = document.getElementById("fvh-" + s.value);
  if (h) h.scrollIntoView({block: "start"});
  s.value = "";
});
// In the file: a link to a heading goes there; a path opens the Path Menu,
// a link (.mdlink) from the file's own folder and a path in its text from its
// session's (as the chat names them), both already resolved here.
$("#dockbody").addEventListener("click", e => {
  if (!fv || !dockShown("file")) return;
  const a = e.target.closest && e.target.closest("a.anc");
  if (a){
    e.preventDefault();
    const h = document.getElementById("fvh-" + a.dataset.anchor);
    if (h) h.scrollIntoView({block: "start"});
    return;
  }
  const pth = e.target.closest && e.target.closest(".pth");
  if (!pth || String(getSelection() || "")) return;
  if (!pth.classList.contains("mdlink") && !document.documentElement.classList.contains("hl-prose")) return;
  e.preventDefault();
  const p = pth.dataset.copy || pth.textContent;
  if (pth.classList.contains("mdlink") && p[0] === "#") return;
  const s = sessions.find(x => key(x) === fv.session);
  const t = viewTarget(p);
  const tail = p.slice(t.path.length);
  const abs = pth.classList.contains("mdlink") ? viewJoin(fv.path, t.path) + tail
    : s && s.cwd ? viewJoin(s.cwd.replace(/[\\/]*$/, "/x"), t.path) + tail : p;
  openPathMenu(abs, e.clientX, e.clientY, {session: fv.session});
});
// A link to a heading in the chat has no file to go to: it stays put.
document.addEventListener("click", e => {
  const a = e.target.closest && e.target.closest("a.anc");
  if (a && !$("#dockbody").contains(a)) e.preventDefault();
});
