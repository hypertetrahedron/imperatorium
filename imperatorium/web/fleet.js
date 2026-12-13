// -- fleet ----------------------------------------------------------------
// Fleet (2026-11-20; docs/research-super-agent.md): ask about every session
// at once, the watches the dispatcher checks itself (no model in the loop),
// and what an agent or Ask has proposed. Nothing proposed is watched or run
// until it is confirmed here - the dispatcher takes a confirmation only from
// this page - and a confirmed prompt still reaches its session framed as
// someone else's, never as yours.
// Since 2026-11-21 it is the first row of the session list rather than a
// pop-up in the menu: picking it shows Fleet where the chat goes (`view` is
// "fleet"), with the watches folded at the top, and the prompt box asks.
let fleetBook = null, fleetFired = null, fleetAsking = false, fleetChat = [];
const WATCH_NUM = {waiting: ["minutes", "10"], spend: ["dollars", "5"]};
const FLEET_PH = "ask about every session… who needs me? what finished while I was away? which one is costing the most?";
let fleetWatchesOpen = false;
try { fleetWatchesOpen = localStorage.getItem("imperatorium.fleetWatches") === "1"; } catch (e) {}

// A session by its key, or - as Ask sometimes cites one - by its name or
// an id prefix of 6 or more (only when that names exactly one).
function sessionByKey(k){
  const exact = sessions.find(s => pkey(s) === k || key(s) === k);
  if (exact || !k) return exact;
  const t = k.toLowerCase();
  const hits = sessions.filter(s => [nameOf(s), s.name].some(n => n && n.toLowerCase() === t)
    || (t.length >= 6 && [pkey(s), key(s)].some(id => id && id.toLowerCase().startsWith(t))));
  return hits.length === 1 ? hits[0] : undefined;
}
// Ask names sessions as [[session:KEY]]; each becomes a link that opens it.
// One that names no session here stays as plain text, never a dead link.
function citeHtml(html){
  return html.replace(/\[\[session:([^\]\s<]+)\]\]/g, (m, k) => {
    const s = sessionByKey(k);
    return s ? `<a href="#" class=cite data-cite="${esc(pkey(s))}">${esc(nameOf(s))}</a>` : esc(k);
  });
}
function fleetWhen(t){ const a = age(t); return a ? a + " ago" : ""; }
function proposalHtml(x, kind){
  const why = x.reason || x.note;
  return `<div class=flitem><div class=flwhat><b>${esc(kind === "watch" ? "Watch: " + x.text : x.text)}</b>
    <small>proposed by ${esc(x.source || "?")} ${esc(fleetWhen(x.created_at))}</small>${
    why ? `<div class=flwhy>${esc(why)}</div>` : ""}${
    x.prompt ? `<div class=flprompt title="${x.action === "request"
      ? "a request from that session: delivered when its turn ends, as another session's, and its reply goes back to the session that asked"
      : "delivered when its turn ends, framed as another session's message"}">${esc(x.prompt)}</div>` : ""}</div>
    <div class=btns><button class=sm data-fl="${kind}:confirm:${esc(x.id)}">${kind === "watch" ? "Watch" : x.action === "request" ? "Send it" : "Run it"}</button>
    <button class="ghost sm" data-fl="${kind}:${kind === "watch" ? "remove" : "decline"}:${esc(x.id)}">Decline</button></div></div>`;
}
function watchHtml(w){
  const st = w.status === "active" ? "" : ` <small class=flst>${esc(w.status)}</small>`;
  const fired = w.fired_count ? ` <small>fired ${w.fired_count}x, last ${esc(fleetWhen(w.last_fired_at))}</small>` : "";
  const flip = w.status === "active" ? ["pause", "Pause"] : ["resume", w.status === "fired" ? "Again" : "Resume"];
  return `<div class=flitem><div class=flwhat>${esc(w.text)}${st}${fired}</div><div class=btns>
    <button class="ghost sm" data-fl="watch:${flip[0]}:${esc(w.id)}">${flip[1]}</button>
    <button class="ghost sm" data-fl="watch:remove:${esc(w.id)}">Remove</button></div></div>`;
}
function fleetTargets(){
  const projects = [...new Set(sessions.map(s => s.project).filter(Boolean))].sort();
  return `<option value="">every session</option>` +
    projects.map(p => `<option value="p:${esc(p)}">project ${esc(p)}</option>`).join("") +
    sessions.map(s => `<option value="s:${esc(pkey(s))}">${esc(nameOf(s))}</option>`).join("");
}
// Pure: the Fleet row's two lines, from the book - what waits for you
// on the right, then how many watches are on (or what it is for).
function fleetRowText(b){
  const n = b ? b.proposed || 0 : 0;
  const on = b ? (b.watches || []).filter(w => w.status === "active").length : 0;
  return {sum: n ? n + " to confirm" : "", sub: on ? on + (on === 1 ? " watch on" : " watches on") : "ask about every session", attn: n > 0};
}
function drawFleetRow(){
  const r = fleetRowText(fleetBook), row = $("#fleetrow");
  setText($("#fleetsum"), r.sum);
  setText($("#fleetsub"), r.sub);
  row.classList.toggle("attn", r.attn);
  row.classList.toggle("on", view === "fleet");
}
// Pure: one Ask exchange as two chat turns - the question, then the answer
// (or that it is being asked).
function askTurnHtml(t){
  return `<div class="turn you-turn"><div class="who you">${esc(SPEAKER.you || "you")}</div><div class=txt>${esc(t.q)}</div></div>` +
    `<div class="turn"><div class="who claude">Ask</div>${t.html ||
      `<small>asking - a model reads a snapshot of every session; this takes a few seconds and uses your plan's usage</small>`}</div>`;
}
function drawFleet(){
  const b = fleetBook || {watches: [], actions: [], fired: []};
  const props = b.watches.filter(w => w.status === "proposed").map(w => proposalHtml(w, "watch"))
    .concat(b.actions.filter(a => a.status === "proposed").map(a => proposalHtml(a, "action")));
  const ph = props.join("") || `<small>Nothing waiting. An agent with Imperatorium's tools, or Ask, can propose a watch or an action; it shows here until you answer it.</small>`;
  if ($("#flprop").dataset.sig !== ph){ $("#flprop").innerHTML = ph; $("#flprop").dataset.sig = ph; }
  const live = b.watches.filter(w => w.status !== "proposed");
  const wh = live.map(watchHtml).join("") || `<small>No watches yet.</small>`;
  if ($("#flwatch").dataset.sig !== wh){ $("#flwatch").innerHTML = wh; $("#flwatch").dataset.sig = wh; }
  const on = live.filter(w => w.status === "active").length;
  setText($("#flwcount"), live.length ? `(${on} on${live.length > on ? ", " + (live.length - on) + " off" : ""})` : "");
  const recent = b.fired.slice(0, 12).map(f => ({at: f.at, text: f.text, cls: "ok"}))
    .concat(b.actions.filter(a => a.status !== "proposed" && a.answered_at).map(a => ({at: a.answered_at,
      text: a.text + " - " + a.status + (a.status === "failed" && a.result && a.result.error ? ": " + a.result.error : ""),
      cls: a.status === "failed" ? "bad" : "run"})))
    .sort((x, y) => y.at - x.at).slice(0, 15);
  setHtml("#flfired", recent.map(r => `<div class=ev><span class=t>${esc(fleetWhen(r.at))}</span><span class="${r.cls} x" title="${esc(r.text)}">${esc(r.text)}</span></div>`).join("")
    || `<small>Nothing yet.</small>`);
  setHtml("#flchat", fleetChat.map(askTurnHtml).join(""));
  const pick = $("#wtarget"), had = pick.value, opts = fleetTargets();
  if (pick.dataset.sig !== opts){ pick.innerHTML = opts; pick.dataset.sig = opts; pick.value = had; }
  const num = WATCH_NUM[$("#wkind").value];
  $("#wnum").hidden = !num;
  if (num){ $("#wnum").placeholder = num[0]; $("#wnum").title = num[0]; }
}
function fleetBadge(){
  const n = fleetBook ? fleetBook.proposed || 0 : 0, b = $("#fleetbtn");
  b.hidden = !n;
  b.textContent = n + " to confirm";
  drawFleetRow();
}
// A watch that fired since the last look: said in the window, and on the
// desktop when the window is not in front (as a session waiting is).
function fleetNews(book){
  const latest = (book.fired[0] || {}).at || 0;
  if (fleetFired !== null) for (const f of book.fired.filter(f => f.at > fleetFired).slice(0, 3)){
    $("#say").textContent = "watch: " + f.text;
    if (deskNotify && "Notification" in window && Notification.permission === "granted"
        && !(document.visibilityState === "visible" && document.hasFocus())){
      const n = new Notification("Imperatorium watch", {body: f.text, tag: "imperatorium-watch-" + f.watch + "-" + f.at});
      n.onclick = () => { window.focus(); const s = sessionByKey(f.session); if (s) select(key(s)); n.close(); };
    }
  }
  fleetFired = Math.max(fleetFired || 0, latest);
}
async function loadFleet(){
  let d;
  try { d = await get("/api/fleet/book"); } catch (e) { return; }
  if (!d || !d.ok) return;
  fleetNews(d);
  fleetBook = d;
  fleetBadge();
  if (view === "fleet") drawFleet();
}
async function fleetDo(kind, op, id){
  const r = await post(kind === "watch" ? "/api/fleet/watch" : "/api/fleet/action", {op, id});
  if (!r.ok) $("#flnote").textContent = r.error || (r.result && r.result.error) || "refused";
  else $("#flnote").textContent = kind === "action" && op === "confirm" ? "done" : "";
  await loadFleet();
}
async function addWatch(){
  const kind = $("#wkind").value, t = $("#wtarget").value, body = {op: "add", kind};
  if (t.startsWith("s:")) body.session = t.slice(2); else if (t.startsWith("p:")) body.project = t.slice(2);
  const num = WATCH_NUM[kind];
  if (num && $("#wnum").value.trim()) body[num[0]] = +$("#wnum").value;
  const r = await post("/api/fleet/watch", body);
  $("#flnote").textContent = r.ok ? "" : r.error || "refused";
  if (r.ok) $("#wnum").value = "";
  await loadFleet();
}
// Ask, from the prompt box while Fleet is showing: the question and its
// answer join the Fleet chat (this page only; at most the last 20).
async function askFleet(){
  const q = $("#prompt").value.trim();
  if (!q || fleetAsking) return;
  fleetAsking = true;
  $("#send").disabled = true;
  clearPrompt("fleet");
  const turn = {q, html: ""};
  fleetChat.push(turn);
  if (fleetChat.length > 20) fleetChat.shift();
  drawFleet();
  fleetScroll();
  let r;
  try { r = await post("/api/ask", {question: q}, undefined, 200000); } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  fleetAsking = false;
  if (view === "fleet") $("#send").disabled = false;
  if (!r.ok) turn.html = `<div class=flerr>${esc(r.error || "no answer")}</div>`;
  else {
    const meta = [r.model, r.seconds != null ? r.seconds + " s" : "", typeof r.cost_usd === "number" ? "~" + fmtMoney(r.cost_usd) : ""].filter(Boolean).join(" - ");
    const extra = (r.proposals || []).length ? `<div class=flwhy>${r.proposals.length} proposal${r.proposals.length === 1 ? "" : "s"} above, waiting for you to confirm</div>` : "";
    const refused = (r.refused || []).length ? `<div class=flwhy>not proposed: ${esc(r.refused.join("; "))}</div>` : "";
    turn.html = `<div class="flans md">${citeHtml(renderText(r.answer))}</div>${extra}${refused}<small>${esc(meta)}</small>`;
  }
  await loadFleet();
  drawFleet();
  fleetScroll();
}
function fleetScroll(){ const l = $("#fllog"); l.scrollTop = l.scrollHeight; }
// Into Fleet and out of it. The session stays selected behind it, so
// leaving (a tile, j/k, a link in an answer) goes straight back to one.
function openFleetView(){
  if (view !== "fleet"){
    if (typeof leaveSysView === "function") leaveSysView();
    closeTask();
    if (!$("#findpop").hidden) openFind(false);
    view = "fleet";
    $("#app").classList.add("fleet");
    $("#sessionpane").hidden = true;
    $("#fleetview").hidden = false;
    setText($("#title"), "Fleet");
    $("#sub").innerHTML = "every session at once - ask in the box below; nothing proposed happens until you confirm it here";
    $("#sub").dataset.sig = "";
    $("#sub").title = "";
    $("#prompt").placeholder = FLEET_PH;
    $("#send").textContent = "Ask";
    $("#send").title = "a model with no tools reads a snapshot of every session and answers (Enter)";
    $("#send").disabled = fleetAsking;
    $("#flwfold").open = fleetWatchesOpen;
    drawSessions();
  }
  drawFleet();
  fleetScroll();
  loadFleet();
  $("#prompt").focus();
}
function leaveFleet(){
  if (view !== "fleet") return;
  view = "session";
  $("#app").classList.remove("fleet");
  $("#fleetview").hidden = true;
  $("#sessionpane").hidden = false;
  $("#prompt").placeholder = PROMPT_PH;
  $("#send").textContent = "Send";
  $("#send").title = "Enter";
  drawFleetRow();
}
$("#fleetview").addEventListener("click", e => {
  const b = e.target.closest("[data-fl]");
  if (b){ const [kind, op, ...id] = b.dataset.fl.split(":"); b.disabled = true; fleetDo(kind, op, id.join(":")); return; }
  const c = e.target.closest("[data-cite]");
  if (c){
    e.preventDefault();
    const s = sessionByKey(c.dataset.cite);
    if (s) select(key(s));
  }
});
$("#flwfold").addEventListener("toggle", () => {
  fleetWatchesOpen = $("#flwfold").open;
  try { localStorage.setItem("imperatorium.fleetWatches", fleetWatchesOpen ? "1" : "0"); } catch (e) {}
});
$("#wkind").onchange = drawFleet;
$("#wadd").onclick = addWatch;
$("#fleetbtn").onclick = openFleetView;
$("#fleetrow").onclick = openFleetView;
$("#fleetrow").addEventListener("keydown", e => {
  if (e.key === "Enter" || e.key === " "){ e.preventDefault(); openFleetView(); }
});

