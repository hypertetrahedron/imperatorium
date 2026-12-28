// -- tabs ------------------------------------------------------------------
// `view` is what the main column shows: a session (with tabs), history
// search, or insights. `tab` is which face of the session.
let view = "session", tab = "log";
const PROMPT_PH = $("#prompt").placeholder;

// History and Insights are pop-ups over the window (2026-11-16), as the
// New Session dialog is: the chat stays where it was behind them, and Esc,
// their ✕ or a click outside them goes back to it. They used to take the
// main area's place, with no plain way back. `view` stays "session".
const POPUPS = {history: "#histbox", insights: "#insightbox", project: "#projbox", hooks: "#hookbox", slash: "#slashbox"};
function openPopup(which, open){
  const box = $(POPUPS[which]);
  if (!box || box.hidden === !open) return;
  box.hidden = !open;
  document.querySelectorAll("[data-view]").forEach(b => b.classList.toggle("on", b.dataset.view === which && open));
  // Project Changes opens on the selected session's project unless asked
  // for another (openProject).
  if (!open){ if (which === "project") projFor = null; return; }
  closeMenus();
  for (const [w, sel] of Object.entries(POPUPS)) if (w !== which){ $(sel).hidden = true; if (w === "project" && which !== "project") projFor = null; }
  if (which === "history"){
    // From the menu it shows every folder; /resume narrows it (historyFor).
    if (!histBiased){ $("#hfolder").value = ""; $("#histbias").hidden = true; }
    histBiased = false;
    $("#hq").focus(); search();
  }
  else if (which === "project"){ $("#pjrefresh").focus(); loadProject(); }
  else if (which === "hooks") drawHookHelp();
  else if (which === "slash") {}
  else { $("#cdays").focus(); loadInsights(); }
}
// Kept for its callers: "session" closes the pop-ups and leaves Fleet, the
// Chat Matrix and the Map; "fleet" shows Fleet where the chat goes, "matrix"
// the Chat Matrix and "map" the Task Map (views.js, loaded after this file).
function setView(v){
  if (v !== "session" && typeof dockYield === "function") dockYield();
  for (const w of Object.keys(POPUPS)) openPopup(w, w === v);
  if (v === "fleet") openFleetView(); else leaveFleet();
  if (v !== "constellation" && typeof leaveConView === "function") leaveConView();
  if (typeof openSysView === "function"){ if (v === "matrix" || v === "map") openSysView(v); else leaveSysView(); }
}

function setTab(t){
  if (t !== "log") closeTask();
  tab = t;
  $("#tabpick").value = t;
  ["log","changes","activity","worktrees"].forEach(n => $("#" + n).hidden = n !== t);
  // Find and prompt jump only mean anything in the conversation.
  $("#findbar").hidden = $("#jump").hidden = t !== "log";
  if (t !== "log" && !$("#findpop").hidden) openFind(false);
  drawCurrent();
  loadProcs();
  refreshTab(true);
}

let tabAt = 0;
async function refreshTab(force){
  if (view !== "session") return;
  if (tab === "log" || (current() || {}).provisional) return loadLog(force);
  // The other faces cost a git or transcript read; every few seconds is plenty.
  const now = Date.now();
  if (!force && now - tabAt < (tab === "activity" ? 3000 : 6000)) return;
  tabAt = now;
  if (tab === "changes") return loadChanges();
  if (tab === "activity") return loadActivity();
  if (tab === "worktrees") return loadWorktrees();
}

function diffHtml(text){
  return text.split("\n").map(l => {
    const c = l.startsWith("diff --git") ? "f" : l.startsWith("@@") ? "h" :
      l.startsWith("+") && !l.startsWith("+++") ? "a" : l.startsWith("-") && !l.startsWith("---") ? "r" : "";
    return c ? `<span class="${c}">${esc(l)}</span>` : esc(l);
  }).join("\n");
}

async function loadChanges(){
  const s = current();
  if (!s){ $("#changes").innerHTML = `<div class="note">select a session</div>`; return; }
  // Another session's diff must not stand under this one's title while
  // this one loads (it did for about a second, and a click on it did
  // nothing: persona runs, 2026-11-24).
  if (changesFor !== key(s)){
    changesFor = key(s); changesView = null; editing = null;
    $("#changes").innerHTML = `<div class="note">reading ${esc(nameOf(s))}'s changes…</div>`;
    $("#changes").dataset.sig = "";
  }
  let d;
  try { d = await get("/api/changes?session=" + encodeURIComponent(key(s))); } catch (e) { return; }
  if (key(s) !== selected || tab !== "changes") return;
  if (!d.ok){ $("#changes").innerHTML = `<div class="note">${esc(d.error)}</div>`; return; }
  if (!d.repo){ $("#changes").innerHTML = `<div class="note">not a git repository</div>`; return; }
  const track = [d.upstream, d.ahead ? d.ahead + " ahead" : "", d.behind ? d.behind + " behind" : ""]
    .filter(Boolean).join(" · ");
  const files = d.files.map(f => `<div><span class="code">${esc(f.code)}</span>${esc(f.path)}${
    f.added != null ? ` <span class="add">+${f.added}</span> <span class="del">-${f.removed}</span>` : ""}</div>`).join("");
  const recent = (d.recent || []).map(c => `<div><span class="code">${esc(c.hash)}</span>${esc(c.subject)} <small>${age(c.when)}</small></div>`).join("");
  const sig = JSON.stringify([d.files, textHash(d.diff), d.branch, d.recent, reviewSig()]);
  if ($("#changes").dataset.sig === sig) return;
  $("#changes").dataset.sig = sig;
  changesView = {key: key(s), d, track, files, recent};
  drawChanges();
}

// Pure: a short fingerprint of a text (djb2), so a view can tell that a diff
// changed when an edit left its length alone.
function textHash(t){
  t = String(t == null ? "" : t);
  let h = 5381;
  for (let i = 0; i < t.length; i++) h = ((h * 33) ^ t.charCodeAt(i)) | 0;
  return t.length + ":" + (h >>> 0).toString(36);
}

// Line comments on the diff: click a line to comment, then send them all to
// the session as one prompt. Kept per session in this browser until sent.
let changesView = null, editing = null, changesFor = null;
let reviews = {};
try { reviews = JSON.parse(localStorage.getItem("imperatorium.review") || "{}") || {}; } catch (e) { reviews = {}; }
const saveReviews = () => { try { localStorage.setItem("imperatorium.review", JSON.stringify(reviews)); } catch (e) {} };
// Not the text being typed: a poll must not redraw under the comment box.
const reviewSig = () => JSON.stringify([reviews[selected] || [], editing && [editing.file, editing.line, editing.side]]);
const sameSpot = (a, b) => a.file === b.file && a.line === b.line && a.side === b.side;

function drawChanges(){
  const v = changesView;
  if (!v || v.key !== selected) return;
  const d = v.d, list = reviews[v.key] || [];
  const rows = d.diff ? diffRows(d.diff) : [];
  const placed = new Set();
  const body = rows.map((r, i) => {
    const spot = r.file && r.line ? {file: r.file, line: r.line, side: r.side} : null;
    let html = `<div class="dl${r.cls ? " " + r.cls : ""}"${spot ? ` data-r="${i}" title="click to comment on this line"` : ""}>${esc(r.text) || " "}</div>`;
    if (!spot) return html;
    list.forEach((c, j) => {
      if (!sameSpot(c, spot)) return;
      placed.add(j);
      html += `<div class="rv"><span class="rx" data-rx="${j}" title="remove">✕</span>${esc(c.text)}</div>`;
    });
    if (editing && sameSpot(editing, spot))
      html += `<div class="rv"><textarea id="rvtext" placeholder="comment for the session on this line">${esc(editing.text)}</textarea>
        <div class="btns"><button class="sm" id="rvadd">Add comment</button><button class="sm ghost" id="rvcancel">Cancel</button></div></div>`;
    return html;
  }).join("");
  const orphans = list.map((c, j) => [c, j]).filter(([, j]) => !placed.has(j));
  const review = list.length ? `<div id="review"><b>${plural(list.length, "comment")}</b> on this diff${
      orphans.length ? orphans.map(([c, j]) => `<div class="orph">${esc(c.file)}:${c.line} (no longer in the diff): ${
        esc(c.text)} <span class="rx" data-rx="${j}" style="cursor:pointer">✕</span></div>`).join("") : ""}
    <div class="btns"><button class="sm" id="rvsend" ${current() && !current().remote ? "" : "disabled"}>Send to session</button>
      <button class="sm ghost" id="rvbox">Put in prompt box</button><button class="sm ghost" id="rvclear">Clear</button></div></div>` : "";
  $("#changes").innerHTML = `${review}<div class="kv">branch <b>${esc(d.branch || "?")}</b>${v.track ? " · " + esc(v.track) : ""} · ${
      d.files.length} changed file${d.files.length === 1 ? "" : "s"}${rows.length ? " · click a line in the diff to comment on it" : ""}</div>
    <div class="files">${v.files || "<div class='note'>working tree clean</div>"}</div>
    ${d.diff ? `<div class="diff">${body}${d.truncated ? "\n… (truncated)" : ""}</div>` : ""}
    ${v.recent ? `<div class="kv" style="margin-top:12px">recent commits</div><div class="files">${v.recent}</div>` : ""}`;
  const box = $("#rvtext");
  if (box){ box.focus(); box.setSelectionRange(box.value.length, box.value.length);
    box.oninput = () => { editing.text = box.value; };
    box.onkeydown = e => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)){ e.preventDefault(); addReview(); }
                           if (e.key === "Escape"){ e.preventDefault(); editing = null; redrawChanges(); } }; }
}

function redrawChanges(){ $("#changes").dataset.sig = ""; drawChanges(); }

function addReview(){
  if (!editing) return;
  const text = editing.text.trim(), k = changesView && changesView.key;
  if (text && k){
    (reviews[k] = reviews[k] || []).push({file: editing.file, line: editing.line, side: editing.side,
      code: editing.code, text});
    saveReviews();
  }
  editing = null;
  redrawChanges();
}

function clearReviews(k){ delete reviews[k]; saveReviews(); redrawChanges(); }

async function sendReview(toBox){
  const s = current(), list = reviews[selected] || [];
  if (!s || !list.length) return;
  const text = reviewPrompt(list);
  if (toBox){
    const box = $("#prompt");
    box.value = (box.value.trim() ? box.value.replace(/\s*$/, "\n\n") : "") + text;
    noteDraft(); clearReviews(key(s)); box.focus();
    return;
  }
  say("sending review…", key(s));
  const r = await post("/api/dispatch", {session_id: key(s), project: s.cwd, prompt: text, confirm: true, mode: "auto"});
  say(r.ok ? outcome(r) + (tab === "log" ? "" : " - the answer shows on the Conversation tab") : (r.error || "refused"), key(s));
  if (r.ok) clearReviews(key(s));
}

$("#changes").addEventListener("click", e => {
  const t = e.target;
  if (t.closest("#rvadd")) return addReview();
  if (t.closest("#rvcancel")){ editing = null; return redrawChanges(); }
  if (t.closest("#rvsend")) return sendReview(false);
  if (t.closest("#rvbox")) return sendReview(true);
  if (t.closest("#rvclear")) return clearReviews(selected);
  const x = t.closest("[data-rx]");
  if (x){ (reviews[selected] || []).splice(+x.dataset.rx, 1); saveReviews(); return redrawChanges(); }
  const row = t.closest(".dl[data-r]");
  if (!row || !changesView || getSelection().toString()) return;
  const r = diffRows(changesView.d.diff)[+row.dataset.r];
  if (!r) return;
  editing = {file: r.file, line: r.line, side: r.side, code: r.text.slice(1), text: ""};
  redrawChanges();
});

async function loadActivity(){
  const s = current();
  if (!s){ $("#activity").innerHTML = `<div class="note">select a session</div>`; $("#activity").dataset.sig = ""; return; }
  let d;
  try { d = await get("/api/activity?session=" + encodeURIComponent(key(s))); } catch (e) { return; }
  if (key(s) !== selected || tab !== "activity") return;
  if (!d.ok){ $("#activity").innerHTML = `<div class="note">${esc(d.error)}</div>`; $("#activity").dataset.sig = ""; return; }
  const t = d.tally;
  const tools = Object.entries(t.by_tool).sort((a,b) => b[1][0] - a[1][0])
    .map(([k,[n,e]]) => `${esc(k)} ${n}${e ? ` <span style="color:var(--fail)">(${e} failed)</span>` : ""}`).join(" · ");
  const src = d.source === "hooks" ? "live, from tool hooks" :
    d.source === "conversation" ? "from the conversation (no times - install the tool hooks for live timing)" : (d.note || "");
  const rows = d.timeline.slice().reverse().map(e => {
    const mark = e.ok === true ? `<span class="ok">✓</span>` : e.ok === false ? `<span class="bad">✗</span>` :
      `<span class="run">…</span>`;
    const when = e.start ? clock(e.start) : "";
    const dur = e.start && e.end ? " " + Math.max(0, e.end - e.start).toFixed(1) + "s" : "";
    return `<div class="ev"><span class="t">${when}</span>${mark}<span class="x"><b>${esc(e.tool)}</b> ${esc(e.summary)}${
      esc(dur)}${e.error ? `<span class="err">${esc(e.error)}</span>` : ""}</span></div>`;
  }).join("");
  const html = `<div class="kv">${t.calls} tool calls · ${t.errors} failed · ${esc(src)}</div>
    <div class="kv">${tools}</div>${rows || `<div class="note">no tool calls yet</div>`}`;
  if ($("#activity").dataset.sig !== html){ $("#activity").innerHTML = html; $("#activity").dataset.sig = html; }
}

async function loadWorktrees(){
  const s = current();
  if (!s || s.remote){ $("#worktrees").innerHTML = `<div class="note">${s ? "only for sessions on this machine" : "select a session"}</div>`; return; }
  let d;
  try { d = await get("/api/worktrees?project=" + encodeURIComponent(s.cwd || "")); } catch (e) { return; }
  if (key(s) !== selected || tab !== "worktrees") return;
  if (!d.ok){ $("#worktrees").innerHTML = `<div class="note">${esc(d.error)}</div>`; return; }
  if (!d.repo){ $("#worktrees").innerHTML = `<div class="note">not a git repository</div>`; return; }
  const cards = d.worktrees.map(w => `<div class="card">
      <h3>${esc(w.branch || "(detached)")}</h3>
      <small>${esc(w.path)}</small>
      <div class="kv" style="margin:4px 0 0">${worktreeWho(w)} · ${
        w.ahead || 0} ahead of ${esc(w.base || d.base)}${w.base_recorded ? " (made from it)" : ""}${w.behind ? " · " + w.behind + " behind" : ""}${w.dirty ? " · <b>uncommitted changes</b>" : ""}${
        w.subject ? " · last: " + esc(w.subject) : ""}</div>
      <div class="btns"><button class="sm ghost" data-wd="${esc(w.path)}">Diff</button>${w.agent ? `
        <button class="sm" data-wa="merge" data-wp="${esc(w.path)}" ${w.ahead && !changedTracked(w) ? "" : "disabled"}>Merge into ${esc(w.base || d.base)}</button>
        <button class="sm ghost" data-wa="mergeremove" data-wp="${esc(w.path)}" ${w.ahead && !changedTracked(w) ? "" : "disabled"} title="merge, then remove the worktree and its branch">Merge + remove</button>
        <button class="sm ghost" data-wa="pr" data-wp="${esc(w.path)}" ${changedTracked(w) ? "disabled" : ""}>Push + open PR</button>
        <button class="sm danger" data-wa="discard" data-wp="${esc(w.path)}">Discard</button>` : ""}</div>${worktreeNoteHtml(worktreeNotes[w.path])}
      <div class="wdiff" data-for="${esc(w.path)}"></div></div>`).join("");
  const sig = JSON.stringify([d.worktrees, worktreeNotes]);
  if ($("#worktrees").dataset.sig === sig) return;
  $("#worktrees").dataset.sig = sig;
  $("#worktrees").innerHTML = `<div class="kv">worktrees of ${esc(d.main)} (base ${esc(d.base)})</div>${
    cards || `<div class="note">no linked worktrees - a new session gets one under .claude/worktrees when another is already running in the folder</div>`}`;
  document.querySelectorAll("[data-wpick]").forEach(b => b.onclick = () => pick(b.dataset.wpick));
  document.querySelectorAll("[data-wd]").forEach(b => b.onclick = async () => {
    const r = await get("/api/worktree_diff?project=" + encodeURIComponent(s.cwd) + "&path=" + encodeURIComponent(b.dataset.wd));
    const box = [...document.querySelectorAll(".wdiff")].find(x => x.dataset.for === b.dataset.wd);
    box.innerHTML = r.ok ? `<pre class="files">${esc(r.log)}</pre><div class="diff">${diffHtml(r.diff)}${r.truncated ? "\n… (truncated)" : ""}</div>`
      : `<div class="note">${esc(r.error)}</div>`;
  });
  const infoOf = p => { const w = d.worktrees.find(x => x.path === p) || {}; return {ahead: w.ahead || 0, dirty: !!w.dirty, base: w.base || d.base}; };
  document.querySelectorAll("[data-wa]").forEach(b => b.onclick = () => finishWorktree(s, b.dataset.wa, b.dataset.wp, false, infoOf(b.dataset.wp)));
}

// Who a worktree card says works in it: the live sessions there (a click
// selects one), or that none does.
function worktreeWho(w){
  if (!w.agent) return "made by hand - not managed here";
  const here = sessions.filter(x => !x.remote && !x.resumable && sameDir(x.cwd, w.path));
  return here.length ? "worked in by " + here.map(x =>
    `<button class="sm ghost" data-wpick="${esc(key(x))}" title="select it">${esc(nameOf(x))}</button>`).join(" ")
    : "no session running in it";
}

// Pure: the one question a worktree action asks, saying up front what a
// discard loses (it asked twice: a confirm, a refusal for unmerged commits,
// a second confirm - persona runs, 2026-11-24). `info`: {ahead, dirty, base}
// as the card shows them; `force` is whether the answer covers the loss.
function worktreeAsk(action, info){
  const i = info || {}, base = i.base || "its base";
  const loses = [i.ahead ? plural(i.ahead, "commit") + " not in " + base : "", i.dirty ? "uncommitted changes" : ""].filter(Boolean);
  if (action === "merge") return {text: "Merge this branch into " + base + "?", force: false, yes: "Merge"};
  if (action === "mergeremove") return {text: "Merge this branch into " + base + ", then remove the worktree and its branch?", force: false, yes: "Merge and remove"};
  if (action === "pr") return {text: "Push this branch to origin and open a pull request?", force: false, yes: "Push and open PR"};
  return {text: "Remove this worktree and delete its branch?" + (loses.length ? " Its " + loses.join(" and ") + " will be lost." : ""),
          force: loses.length > 0, yes: "Remove"};
}
// What each worktree action came to, shown on its card until the next one.
const worktreeNotes = {};
// Changes to tracked files block Merge and Push; new untracked files alone
// do not (they stay where they are), as the base checkout's own check has it.
const changedTracked = w => !!w.dirty && !w.untracked_only;
async function finishWorktree(s, action, path, force, info){
  const ask = worktreeAsk(action, info);
  if (!force && !await askYes("Worktree", ask.text, ask.yes, ask.force ? "danger" : "")) return;
  const merging = action === "merge" || action === "mergeremove";
  let r = await post("/api/worktree", {project: s.cwd, path, action: merging ? "merge" : action, force: !!force || ask.force});
  if (!r.ok && r.needs_force){
    // Something the card did not know of (it was a few seconds old).
    if (await askYes("Worktree", r.error + ". Discard anyway?", "Discard", "danger")) return finishWorktree(s, action, path, true, info);
    return;
  }
  let note = r.ok ? (action === "pr" && r.url ? "opened " + r.url : merging ? "merged into " + ((info && info.base) || "its base") + (r.branch ? " (" + r.branch + ")" : "") : "removed")
    : (r.error || "refused");
  if (r.ok && action === "mergeremove"){
    const gone = await post("/api/worktree", {project: s.cwd, path, action: "discard", force: false});
    note += gone.ok ? ", and the worktree removed" : " - the worktree stays: " + (gone.error || "refused");
  }
  worktreeNotes[path] = {ok: !!r.ok, text: note};
  $("#say").textContent = (r.ok ? "" : action + ": ") + note;
  $("#worktrees").dataset.sig = ""; loadWorktrees();
  return r;
}
// Pure: a card's note on what its last action came to.
function worktreeNoteHtml(n){
  return n ? `<div class="wres${n.ok ? "" : " bad"}">${esc(n.text)}</div>` : "";
}

// -- Project Changes (2026-11-17) ---------------------------------------------
// One pop-up per project: the main checkout, each worktree and each branch
// ahead of its base without one, the sessions working in each, and first the
// files more than one of them touches - where a merge meets another's work.
// Read when opened and on Refresh, never polled.
let projFor = null, projData = null;

// Pure: the projects there are sessions on this machine in, by name, each
// with a folder to ask about - the main checkout's when a session is in it.
function projectChoices(list){
  const by = new Map();
  for (const s of list){
    if (s.remote || !s.cwd) continue;
    const name = s.project || s.cwd.split(/[\\/]/).filter(Boolean).pop();
    const had = by.get(name);
    if (!had || (had.worktree && !s.worktree)) by.set(name, {name, cwd: s.cwd, worktree: !!s.worktree});
  }
  return [...by.values()].map(({name, cwd}) => ({name, cwd})).sort((a, b) => a.name.localeCompare(b.name));
}

// Pure: for each line of work, the sessions working in it - each session in
// the line whose folder is, or holds, its own, the deepest such.
function lineSessions(lines, list){
  const out = lines.map(() => []);
  for (const s of list){
    if (s.remote || !s.cwd) continue;
    const c = normDir(s.cwd);
    let best = -1, depth = -1;
    lines.forEach((l, i) => {
      const p = normDir(l.path);
      if (p && (c === p || c.startsWith(p + "/")) && p.length > depth){ best = i; depth = p.length; }
    });
    if (best >= 0) out[best].push(s);
  }
  return out;
}

// Pure: what a line is called.
function lineName(l){
  const leaf = String(l.path || "").split(/[\\/]/).filter(Boolean).pop() || "";
  return l.kind === "main" ? "main checkout" + (l.branch ? " · " + l.branch : "")
    : l.kind === "worktree" ? (l.branch || "(detached)") + " · worktree " + leaf
    : l.branch + " · branch, no worktree";
}

function openProject(cwd){
  if (cwd) projFor = cwd;
  openPopup("project", true);
}

async function loadProject(){
  const choices = projectChoices(sessions);
  const s = current();
  if (!projFor) projFor = s && !s.remote && s.cwd ? s.cwd : (choices[0] || {}).cwd || null;
  const pick = $("#pjpick");
  const here = choices.find(c => normDir(c.cwd) === normDir(projFor));
  pick.innerHTML = (here ? "" : `<option value="${esc(projFor || "")}">${esc(projFor || "no project")}</option>`) +
    choices.map(c => `<option value="${esc(c.cwd)}">${esc(c.name)}</option>`).join("");
  pick.value = projFor || "";
  const pane = $("#projpane");
  if (!projFor){ pane.innerHTML = `<div class="note">no session on this machine to take a project from</div>`; return; }
  pane.innerHTML = `<div class="note">reading every worktree and branch…</div>`;
  const asked = projFor;
  let d;
  try { d = await get("/api/project_changes?project=" + encodeURIComponent(asked)); } catch (e) { d = {ok: false, error: "the dispatcher did not answer"}; }
  if (asked !== projFor || $("#projbox").hidden) return;
  projData = d;
  drawProject();
}

function drawProject(){
  const d = projData, pane = $("#projpane");
  if (!d.ok){ pane.innerHTML = `<div class="note">${esc(d.error || "could not read it")}</div>`; return; }
  if (!d.repo){ pane.innerHTML = `<div class="note">not a git repository</div>`; return; }
  const lines = d.lines || [], who = lineSessions(lines, sessions);
  const shared = new Set((d.overlaps || []).map(o => o.path));
  const HOW = {committed: "committed", uncommitted: "not committed", both: "committed and not"};
  const ov = (d.overlaps || []).map(o => `<details class="pjov" data-file="${esc(o.path)}"><summary><b>${esc(o.path)}</b> <span class="kv">${
      o.in.map(x => esc(lineName(lines[x.line])) + " (" + HOW[x.how] + ")").join(" · ")}</span></summary><div class="pjdiffs"></div></details>`).join("");
  const cards = lines.map((l, i) => {
    const mine = who[i], pr = mine.map(s => s.pr).find(Boolean);
    const files = [...new Set([...(l.committed || []), ...(l.uncommitted || [])])].sort();
    const un = new Set(l.uncommitted || []);
    const blocked = un.size > 0 && !l.untracked_only;
    const stats = [
      un.size ? `<b>${un.size} not committed</b>` : "nothing uncommitted",
      l.kind === "main" && !l.base ? (l.upstream ? `${l.ahead || 0} ahead, ${l.behind || 0} behind ${esc(l.upstream)}` : "")
        : `${l.ahead || 0} ahead${l.behind ? ", " + l.behind + " behind" : ""} of ${esc(l.base || d.base || "?")}`,
      l.subject ? "last: " + esc(l.subject) : "",
    ].filter(Boolean).join(" · ");
    // Its commits are all in another line: branched from it, or merged in.
    const held = (l.held_by || []).map(k => lines[k]).filter(Boolean);
    const heldNote = held.length && (l.committed || []).length
      ? `<div class="kv">its commits are all in ${held.map(h => esc(lineName(h))).join(", ")}</div>` : "";
    const chips = mine.map(s => `<button class="sm ghost pjs" data-pjs="${esc(key(s))}" title="open this session">${esc(nameOf(s))}</button>`).join("");
    const acts = l.kind === "worktree" && l.agent ? `<div class="btns">
        <button class="sm" data-pja="merge" data-pjp="${esc(l.path)}" ${l.ahead && !blocked ? "" : "disabled"}>Merge into ${esc(l.base || d.base)}</button>
        <button class="sm ghost" data-pja="mergeremove" data-pjp="${esc(l.path)}" ${l.ahead && !blocked ? "" : "disabled"} title="merge, then remove the worktree and its branch">Merge + remove</button>
        <button class="sm ghost" data-pja="pr" data-pjp="${esc(l.path)}" ${blocked ? "disabled" : ""}>Push + open PR</button>
        <button class="sm danger" data-pja="discard" data-pjp="${esc(l.path)}">Discard</button></div>${worktreeNoteHtml(worktreeNotes[l.path])}` : "";
    const list = files.map(f => `<div class="pjf${shared.has(f) ? " shared" : ""}" data-pjf="${esc(f)}" data-pjl="${i}" title="show its diff">${
        un.has(f) ? "<span class=code>~</span>" : "<span class=code>+</span>"}${esc(f)}${shared.has(f) ? " <span class=kv>· also elsewhere</span>" : ""}</div><div class="pjfd" hidden></div>`).join("");
    return `<div class="card pjline${shared.size && files.some(f => shared.has(f)) ? " meets" : ""}">
      <h3>${esc(lineName(l))}${prBadge(pr)}</h3>
      ${l.path ? `<small>${esc(l.path)}</small>` : ""}
      <div class="kv" style="margin:4px 0 0">${stats}${l.error ? " · <b>" + esc(l.error) + "</b>" : ""}</div>
      ${heldNote}
      ${chips ? `<div class="pjwho">${chips}</div>` : `<div class="kv">no session working here</div>`}
      ${files.length ? `<details class="pjfiles"><summary>${files.length} file${files.length > 1 ? "s" : ""}${l.truncated ? " (list cut short)" : ""}</summary><div class="files">${list}</div></details>` : ""}
      ${acts}</div>`;
  }).join("");
  const more = d.unlisted_branches ? `<div class="note">${d.unlisted_branches} older branches not looked at</div>` : "";
  pane.innerHTML = `<div class="kv">${esc(d.main)} · base ${esc(d.base || "none")} · ${lines.length} line${lines.length === 1 ? "" : "s"} of work</div>
    <div class="card"><h3>Files in more than one line of work</h3>${ov ||
      `<div class="kv">none - no two lines of work touch the same file</div>`}</div>${cards}${more}`;
  pane.querySelectorAll("[data-pjs]").forEach(b => b.onclick = () => { openPopup("project", false); pick(b.dataset.pjs); });
  pane.querySelectorAll(".pjov").forEach(el => el.addEventListener("toggle", () => {
    if (!el.open || el.dataset.read) return;
    el.dataset.read = "1";
    const o = d.overlaps.find(x => x.path === el.dataset.file);
    const box = el.querySelector(".pjdiffs");
    box.innerHTML = o.in.map(x => `<div class="pjdh">${esc(lineName(lines[x.line]))}</div><div class="pjd" data-i="${x.line}">reading…</div>`).join("");
    o.in.forEach(x => fileDiff(lines[x.line], o.path).then(h => {
      const slot = box.querySelector(`.pjd[data-i="${x.line}"]`);
      if (slot) slot.innerHTML = h;
    }));
  }));
  pane.querySelectorAll("[data-pjf]").forEach(el => el.onclick = async () => {
    const box = el.nextElementSibling;
    box.hidden = !box.hidden;
    if (!box.hidden && !box.innerHTML) box.innerHTML = await fileDiff(lines[+el.dataset.pjl], el.dataset.pjf);
  });
  pane.querySelectorAll("[data-pja]").forEach(b => b.onclick = async () => {
    const l = lines.find(x => x.path === b.dataset.pjp) || {};
    await finishWorktree({cwd: d.main}, b.dataset.pja, b.dataset.pjp, false,
      {ahead: l.ahead || 0, dirty: !!(l.uncommitted || []).length, base: l.base || d.base});
    loadProject();
    // Focus back inside the pop-up, so Esc still closes it.
    $("#pjrefresh").focus();
  });
}

// One file's diff in one line of work, as HTML.
async function fileDiff(l, file){
  const at = l.kind === "branch" ? l.branch : l.path;
  let r;
  try {
    r = await get("/api/project_file_diff?project=" + encodeURIComponent(projFor) + "&kind=" + encodeURIComponent(l.kind) +
      "&at=" + encodeURIComponent(at) + "&file=" + encodeURIComponent(file));
  } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (!r.ok) return `<div class="note">${esc(r.error || "could not read it")}</div>`;
  if (r.untracked) return `<div class="note">a new file, not added to git yet</div>`;
  return r.diff ? `<div class="diff">${diffHtml(r.diff)}${r.truncated ? "\n… (truncated)" : ""}</div>` : `<div class="note">no difference</div>`;
}

// The tile's ✕ (2026-11-23): ends the session - its terminal tab with it,
// or for a background one `claude stop`, which its supervisor honours (a
// killed one it starts again) - and takes the tile off the list either way.
// The chat says what is happening while the dispatcher works on it.
// Pure: the question before closing `s`, or null when nothing is lost.
function closeAsk(s){
  if (!(s.status === "busy" || s.state === "working" || RUNNING[s.status])) return null;
  return (s.kind === "background" ? "Stop the background session " : "Close ") + nameOf(s) +
    "? It is working right now - its turn will be interrupted. The conversation can be resumed from History.";
}
async function closeSession(k){
  const s = sessions.find(x => key(x) === k);
  const bg = !!s && s.kind === "background";
  if (!s || closing.has(k)) return;
  // Asked only when it would cut work short: an idle session's conversation
  // resumes from History, and four steps per close was the cost of asking
  // every time (persona runs, 2026-11-24).
  const ask = closeAsk(s);
  if (ask && !await askYes(bg ? "Stop session" : "Close session", ask, bg ? "Stop it" : "Close it", "danger")) return;
  const n = addNote(k, bg ? "Stopping this background session…" : "Closing this session and its terminal tab…");
  closing.add(k);
  say("closing " + nameOf(s) + "…", k);
  drawSessions();
  let r;
  try { r = await post("/api/close", {session_id: k}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  closing.delete(k);
  if (!r.ok){
    // Said on the tile, with Remove anyway: the prompt box's line was out of
    // sight and left no way to get rid of the tile (2026-12-08).
    setNote(n, "Could not close it: " + (r.error || "refused"), "failed");
    closeFailed.set(k, r.error || "refused");
    drawSessions();
    return;
  }
  dropNote(n);
  closeFailed.delete(k);
  removeTile(k, r.how === "gone" ? nameOf(s) + " had already ended; its tile is gone"
    : r.how === "killed" ? nameOf(s) + " had to be ended forcibly, so its tab is still open"
    : r.how === "exit" && r.tab_closed === false ? nameOf(s) + " has exited; its tab is still open"
    : (r.how === "stopped" ? "stopped " : "closed ") + nameOf(s));
}

// A tile's ✕ when nothing is running: no process to end, so the dispatcher
// only takes it off the list until it starts again.
async function dismissSession(k){
  const s = sessions.find(x => key(x) === k);
  if (!s || closing.has(k) || !await askYes("Remove session", "Remove " + nameOf(s) + " from the list? Nothing is running. " +
      "The conversation can be resumed from History.", "Remove")) return;
  closing.add(k);
  drawSessions();
  let r;
  try { r = await post("/api/dismiss", {session_id: k}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  closing.delete(k);
  if (!r.ok){ say("could not remove " + nameOf(s) + ": " + (r.error || "refused"), k); drawSessions(); return; }
  // The dispatcher also dropped it from the archive, so the prefs follow.
  await loadPrefs();
  removeTile(k, "removed " + nameOf(s));
}

// Remove anyway: off the list though its process may still run (a close
// that failed, or a host that is not answering). Nothing is ended; it comes
// back if it is started again, and History still resumes it.
async function forceRemove(k){
  const s = sessions.find(x => key(x) === k);
  if (!s || closing.has(k) || !await askYes("Remove anyway", forceAsk(s), "Remove", "danger")) return;
  closing.add(k);
  drawSessions();
  let r;
  try { r = await post("/api/dismiss", {session_id: k, force: true}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  closing.delete(k);
  if (!r.ok){ closeFailed.set(k, r.error || "refused"); drawSessions(); return; }
  closeFailed.delete(k);
  await loadPrefs();
  removeTile(k, "removed " + nameOf(s) + (r.pid ? " - its process (pid " + r.pid + ") was left running" : ""));
}
// A tile's Show terminal: its terminal in front, to answer what it asks.
async function showTerminal(k){
  let r;
  try { r = await post("/api/focus", {session_id: k}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  const s = sessions.find(x => key(x) === k);
  say(r.ok ? (r.note || "raised its terminal - answer it there") : "could not raise its terminal: " + (r.error || "refused"), k);
  if (!r.ok && s) notice("Could not raise its terminal", nameOf(s) + ": " + (r.error || "refused") +
    ". Find its tab in Windows Terminal and answer the question there.");
}
// Pure: what Remove anyway asks before taking `s` off the list.
function forceAsk(s){
  const where = s.remote ? (s.host || "its host") : "";
  return "Remove " + nameOf(s) + " from the list? Nothing is ended" +
    (where ? ": whatever runs on " + where + " is left alone, and the tile comes back once it answers with that session started again."
      : s.pid ? ": its process (pid " + s.pid + ") keeps running until it exits or you end it (taskkill /PID " + s.pid + " /T /F). " +
        "The tile comes back only if the session is started again."
      : ".") + " The conversation can be resumed from History.";
}

// Off the list now, and kept off for a moment against a list fetched
// before the dispatcher dropped it.
const CLOSED_HOLD = 15000;
function removeTile(k, said){
  closedAt.set(k, Date.now());
  sessions = sessions.filter(x => key(x) !== k);
  delete chatNotes[k];
  drawSessions();
  say(said);
  if (selected) refreshTab(true);
}
// Pure: `list` without the sessions closed less than `hold` ms ago (unless
// one has a new process: it was started again).
function withoutClosed(list, closed, now, hold){
  return list.filter(s => { const at = closed.get(key(s)); return !at || now - at > hold; });
}

