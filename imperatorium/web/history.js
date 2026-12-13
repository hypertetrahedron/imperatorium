// -- history search --------------------------------------------------------
// History's filters (2026-11-23): a project folder (its worktrees with
// it), the order, and how recently active - narrowed by the dispatcher
// before its limit, so a folder's sessions are all there however many newer
// ones are elsewhere. Opened by /resume, it starts on that session's folder
// (historyFor).
let searchSeq = 0;
// Pure: the query string for the History search.
function historyQuery(q, folder, sort, days){
  return "/api/history?q=" + encodeURIComponent(q) + (folder ? "&folder=" + encodeURIComponent(folder) : "") +
    (sort && sort !== "modified" ? "&sort=" + encodeURIComponent(sort) : "") + (days ? "&days=" + encodeURIComponent(days) : "");
}
// Pure: the folder picker's options - every folder the dispatcher listed,
// and the chosen one even when it has none (yet).
function folderOptions(folders, chosen){
  const list = (folders || []).slice();
  if (chosen && !list.some(f => sameDir(f.folder, chosen))) list.unshift({folder: chosen, count: 0});
  return `<option value="">all folders</option>` + list.map(f =>
    `<option value="${esc(f.folder)}"${chosen && sameDir(f.folder, chosen) ? " selected" : ""} title="${esc(f.folder)}">${
      esc(folder(f.folder))} (${f.count})</option>`).join("");
}
// Pure: a hit's when-line - when it was last active and, if another day,
// when it started.
function histWhen(r){
  const mod = new Date(r.modified * 1000), made = r.created ? new Date(r.created * 1000) : null;
  return "active " + mod.toLocaleString() + (made && made.toDateString() !== mod.toDateString()
    ? " · started " + made.toLocaleDateString() : "");
}
// /resume (and History opened from a session) starts on its project folder.
function historyFor(s){
  const w = s && s.cwd ? managedWorktree(s.cwd) : null;
  const f = s && !s.remote && s.cwd ? (w ? w.main : s.cwd) : "";
  $("#hfolder").innerHTML = folderOptions([], f);
  $("#hfolder").value = f;
  $("#histbias").hidden = !f;
  $("#histbias").innerHTML = f ? `Sessions from <b>${esc(folder(f))}</b>, the folder of ${esc(nameOf(s))}.` +
    `<button class="ghost tiny" id="hall">Show all folders</button>` : "";
  if (!$("#histbox").hidden) return search();
  histBiased = true;
  openPopup("history", true);
}
let histBiased = false;
async function search(){
  const q = $("#hq").value.trim();
  const chosen = $("#hfolder").value;
  const seq = ++searchSeq;
  $("#hits").innerHTML = `<div class="note">searching…</div>`;
  let d;
  try { d = await get(historyQuery(q, chosen, $("#hsort").value, $("#hdays").value)); } catch (e) { return; }
  if (seq !== searchSeq) return;
  if (!d.ok){ $("#hits").innerHTML = `<div class="note">${esc(d.error)}</div>`; return; }
  if (d.folders){ $("#hfolder").innerHTML = folderOptions(d.folders, chosen); $("#hfolder").value = chosen; }
  if (!chosen) $("#histbias").hidden = true;
  $("#hits").innerHTML = (d.results.map(r => `<div class="hit">
      <div class="tt">${esc(r.title || r.first_prompt || r.session_id)}</div>
      <div class="sn">${esc(placeName(r.cwd))} · ${esc(histWhen(r))}${
        r.branch ? " · " + esc(r.branch) : ""}${r.live ? " · <b>live</b>" : ""}${r.where ? " · matched in " + esc(r.where) : ""}</div>
      ${r.snippet ? `<div class="sn">${esc(r.snippet)}</div>` : ""}
      <div class="btns">${r.live ? `<button class="sm" data-open="${esc(r.session_id)}">Open</button>` :
        `<button class="sm" data-rs="${esc(r.session_id)}" data-w="window">Resume</button>
         <button class="sm ghost" data-rs="${esc(r.session_id)}" data-w="background">Resume in bg</button>`}
        <button class="sm ghost" data-rs="${esc(r.session_id)}" data-w="window" data-fork="1">Fork</button>
        <button class="sm ghost" data-cp="claude --resume ${esc(r.session_id)}">Copy cmd</button>${
        r.live ? "" : `<button class="sm ghost" data-hread="${esc(r.session_id)}" title="read it here, without resuming it">Read</button>`}</div>
      <div class="hprev" hidden></div>
    </div>`).join("") || `<div class="note">${chosen || $("#hdays").value ? "nothing found with these filters" : "nothing found"}</div>`) +
    (d.complete ? "" : `<div class="note">still indexing older sessions - search again for complete results</div>`);
  document.querySelectorAll("[data-open]").forEach(b => b.onclick = () => {
    openPopup("history", false); pick(b.dataset.open); });
  document.querySelectorAll("[data-rs]").forEach(b => b.onclick = async () => {
    const r = await spawnFrom(b.dataset.fork ? "fork" : "resume", b.dataset.w, {session_id: b.dataset.rs, prompt: ""});
    // Started: History gets out of the way of the session it opened (it
    // stayed over it: persona runs, 2026-11-24). Refused: it says why here.
    if (r && r.ok){ openPopup("history", false); say(spawnOutcome(r)); }
    else if (r && r.error) b.parentNode.insertAdjacentHTML("beforeend", `<small>${esc(r.error)}</small>`);
  });
  document.querySelectorAll("[data-hread]").forEach(b => b.onclick = async () => {
    const box = b.closest(".hit").querySelector(".hprev");
    if (!box.hidden){ box.hidden = true; b.textContent = "Read"; return; }
    box.hidden = false; b.textContent = "Hide";
    box.innerHTML = `<div class="note">reading…</div>`;
    let d;
    try { d = await get("/api/conversation?session=" + encodeURIComponent(b.dataset.hread) + "&limit=80"); }
    catch (e) { d = {error: "the dispatcher did not answer"}; }
    box.innerHTML = d.items ? previewHtml(d.items) : `<div class="note">${esc(d.error || "it could not be read")}</div>`;
  });
  document.querySelectorAll("[data-cp]").forEach(b => b.onclick = async () => {
    try { await navigator.clipboard.writeText(b.dataset.cp); b.textContent = "copied"; } catch (e) { b.textContent = b.dataset.cp; } });
}

// History from the keyboard (2026-12-07, user request): Down in the search
// box goes to the first result's first button; Up and Down move from result
// to result, wrapping through the search box; Left and Right move between
// one result's buttons; Enter presses.
$("#histbox").addEventListener("keydown", e => {
  if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const t = e.target, inHit = t.tagName === "BUTTON" && t.closest(".hit .btns");
  const first = h => h.querySelector(".btns button");
  if ((e.key === "ArrowDown" || e.key === "ArrowUp") && (t.id === "hq" || inHit)){
    const stops = [$("#hq"), ...arrowItems($("#hits"), ".hit").map(first).filter(Boolean)];
    const at = t.id === "hq" ? 0 : stops.indexOf(first(t.closest(".hit")));
    e.preventDefault();
    stops[wrapStep(at, e.key === "ArrowDown" ? 1 : -1, stops.length)].focus();
  } else if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && inHit){
    const bs = arrowItems(t.closest(".btns"), "button");
    e.preventDefault();
    bs[wrapStep(bs.indexOf(t), e.key === "ArrowRight" ? 1 : -1, bs.length)].focus();
  }
});

// Pure: a past conversation, read-only, for History's preview: what you
// asked and what Claude said, tool calls counted, the latest last. (A past
// session could not be looked at without resuming it.)
function previewHtml(items){
  const out = [];
  let tools = 0;
  const flush = () => { if (tools){ out.push(`<div class="pv tools">${plural(tools, "tool call")}</div>`); tools = 0; } };
  for (const it of items || []){
    const blocks = it.blocks || [];
    const text = blocks.filter(b => b.kind === "text").map(b => b.text || "").join("\n").trim();
    tools += blocks.filter(b => b.kind === "tool").length;
    if (!text || (it.speaker !== "you" && it.speaker !== "claude")) continue;
    flush();
    out.push(`<div class="pv ${it.speaker === "you" ? "you" : "cl"}"><b>${it.speaker === "you" ? "you" : "Claude"}</b> ${
      esc(text.length > 600 ? text.slice(0, 600) + "…" : text)}</div>`);
  }
  flush();
  return out.join("") || `<div class="note">nothing said in it</div>`;
}

// -- insights: cost and failures --------------------------------------
async function loadInsights(){
  $("#errs").innerHTML = `<div class="note">reading recent sessions…</div>`;
  loadCosts();
  let d;
  try { d = await get("/api/errors?days=" + ($("#days").value || 7)); } catch (e) { return; }
  if (!d.ok){ $("#errs").innerHTML = `<div class="note">${esc(d.error)}</div>`; return; }
  const rate = (e, n) => n ? (100 * e / n).toFixed(1) + "%" : "-";
  const cats = Object.entries(d.by_category).sort((a,b) => b[1] - a[1]);
  const tools = Object.entries(d.by_tool).filter(([,v]) => v[1]).sort((a,b) => b[1][1] - a[1][1]);
  const projs = Object.entries(d.by_project).filter(([,v]) => v.calls).sort((a,b) => b[1].errors - a[1].errors);
  $("#errs").innerHTML = `<div class="kv">${d.sessions} sessions · ${d.calls} tool calls · ${d.errors} failed (${rate(d.errors, d.calls)})</div>
    <table class="t"><tr><th>why it failed</th><th>count</th><th>example</th></tr>${cats.map(([c,n]) =>
      `<tr><td>${esc(c)}</td><td class="n">${n}</td><td><small>${esc((d.examples[c] || "").slice(0,140))}</small></td></tr>`).join("")}</table>
    <table class="t"><tr><th>tool</th><th>failed</th><th>calls</th><th>rate</th></tr>${tools.map(([t,[n,e]]) =>
      `<tr><td>${esc(t)}</td><td class="n">${e}</td><td class="n">${n}</td><td class="n">${rate(e,n)}</td></tr>`).join("")}</table>
    <table class="t"><tr><th>project</th><th>sessions</th><th>failed</th><th>calls</th><th>rate</th></tr>${projs.map(([p,v]) =>
      `<tr><td>${esc(p)}</td><td class="n">${v.sessions}</td><td class="n">${v.errors}</td><td class="n">${v.calls}</td><td class="n">${rate(v.errors,v.calls)}</td></tr>`).join("")}</table>`;
}

// What a successful dispatch actually did. "inject" alone read as "done", but
// it only means the session's inbox took the message: Claude Code's own
// inbound policy still decides, and on the Pi it once held one out of sight.
function outcome(r){
  const where = r.host ? " on " + r.host : "";
  const id = r.bg_id ? " · " + r.bg_id : "";
  if (r.action === "inject" && r.via === "mod")
    return "handed to " + (r.session_name || "the session") + "'s mod" + where +
           " - it goes in as your own words once the session is idle";
  if (r.action === "inject")
    return "delivered to the inbox of " + (r.session_name || "the session") +
           where + " - it runs once the session accepts it";
  if (r.action === "remote") return "started in the background" + where + id;
  if (r.action === "background") return "started in the background" + id +
    (r.branch ? " · worktree " + r.branch + " from " + r.base : "");
  if (r.action === "launch") return "opened a new session window";
  if (r.action === "typed")
    return "typed into " + (r.session_name || "the session") + "'s prompt" +
           (r.cleaned ? " (made one line)" : "");
  if (r.action === "command" && r.via === "mod")
    return (r.turn ? "started a turn with " : "ran ") + r.command + " in " + (r.session_name || "the session");
  if (r.action === "command")
    return "typed " + r.command + " into " + (r.session_name || "the session") + "'s terminal";
  return r.action + id;
}

