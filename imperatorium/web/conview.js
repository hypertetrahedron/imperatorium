// -- constellations ---------------------------------------------------------------
// A flow constellation in the session list (2026-12-22, user request: a
// constellation is opened and then prompted, as a session is). Each flow
// that is waiting for its task, running, or over within CON_KEEP_S is a row
// under Fleet; picked, it takes the chat's place (`view` is
// "constellation"): each run's task as your turn, each agent's answer under
// it, and the prompt box gives it its task - the first, or the next run's,
// whose agents keep their conversations. A led constellation needs no row:
// its lead is a session of its own.
// The same view reads a conversation whose session has no row any more - a
// finished member's, a finished Helper's from the Map - read-only, with
// Resume (2026-12-22, user request: closing on its answer left nothing to
// see).
let conList = [], conPick = null, conDetail = null, conReading = null, conBusy = false;
// How long a finished flow keeps its row.
const CON_KEEP_S = 6 * 3600;
const CON_FINAL = new Set(["done", "approved", "unresolved", "failed", "stopped", "ended", "over_budget"]);
const CON_HELPER_FINAL = new Set(["done", "failed", "stopped", "over_budget"]);
const CON_PH_FIRST = "its task - what should it do? (Enter starts it)";
const CON_PH_NEXT = "a follow-up - it runs again, and its agents remember what they did";

// Pure: the flows the session list shows, the newest run first.
function conRows(list, now){
  return (list || []).filter(c => c.mode === "flow" && !c.dismissed &&
      (!CON_FINAL.has(c.state) || now - (c.ended_at || c.run_started_at || c.started_at || 0) <= CON_KEEP_S))
    .sort((a, b) => (b.run_started_at || b.started_at || 0) - (a.run_started_at || a.started_at || 0));
}
// Pure: its agents at work now, by name.
function conWorking(c){
  return Object.entries((c && c.members) || {}).filter(([, m]) => m.state && !CON_HELPER_FINAL.has(m.state)).map(([n]) => n);
}
// Pure: where it stands: its dot, its words, whether it waits for you.
function conStateOf(c){
  const st = (c && c.state) || "";
  if (st === "waiting") return {dot: "d-ready", text: "waiting for its task", attn: true};
  if (!CON_FINAL.has(st)){
    const w = conWorking(c);
    return {dot: "d-busy", text: w.length ? w.join(" and ") + " working" : "between steps"};
  }
  const words = {done: "done", approved: "approved", unresolved: "unresolved: the reviewers still asked for changes",
    failed: "failed", stopped: "stopped", ended: "ended", over_budget: "over its budget"};
  const dot = st === "done" || st === "approved" ? "d-comp" : st === "stopped" || st === "ended" ? "d-done" : "d-fail";
  return {dot, text: words[st] || st};
}
// Pure: one row of the session list.
function conRowHtml(c, on){
  const st = conStateOf(c);
  const task = c.task ? c.task.replace(/\s+/g, " ") : "no task yet";
  return `<div class="conrow${on ? " on" : ""}${st.attn ? " attn" : ""}" role=button tabindex=0 data-conrow="${esc(c.id)}" title="${
    esc("constellation " + c.name + " (" + c.id + ") - click to see its agents' answers and give it its next task")}">` +
    `<div class=frow><span class=fname>${esc(c.name)}</span><span class=csum><span class="dot ${st.dot}"></span>${esc(st.text.split(":")[0])}</span></div>` +
    `<div class=fsub>${esc(task)}</div></div>`;
}
// Pure: what a step was, in words.
function conStepWords(st){
  const r = st.round ? " (round " + st.round + ")" : "";
  if (st.kind === "check") return "the check" + r + (st.ok ? " passed" : " failed");
  if (st.kind === "review") return "review" + r + ": " + (st.approved ? "approved" : st.verdict_given === false ? "gave no verdict" : "asked for changes");
  if (st.kind === "fix") return "fix" + r + (st.after === "check" ? ", after the check" : "");
  return st.kind === "parallel" ? "at the same time as the others" : "";
}
// Pure: its runs, the one now last: {task, state, error, steps, current}.
function conRuns(c){
  const runs = (c.runs || []).map(r => Object.assign({}, r, {current: false}));
  // Waiting is before its first run only: after one it is over, not waiting.
  if (c.state !== "waiting") runs.push({task: c.task, state: c.state, error: c.error, steps: c.steps || [], current: true});
  return runs;
}
// Pure: the view's conversation - each run's task as your turn, then each
// agent's answer, the last one open, then how the run ended.
function conLogHtml(c){
  if (!c) return `<div class=note>reading the constellation…</div>`;
  const members = c.members || {};
  const runs = conRuns(c);
  const agents = Object.entries(members).map(([n, m]) => n + (m.label ? " (" + m.label + ")" : "")).join(", ");
  if (!runs.length)
    return `<div class=note><b>${esc(c.name)}</b> is waiting for its task: type it below and it starts.` +
      (agents ? `<br>Its agents: ${esc(agents)}.` : "") + `</div>`;
  const out = [];
  runs.forEach((run, ri) => {
    out.push(`<div class="turn you-turn"><div class="who you">${esc(SPEAKER.you || "you")}${runs.length > 1 ? " · run " + (ri + 1) : ""}</div><div class=txt>${esc(run.task || "")}</div></div>`);
    const steps = (run.steps || []).filter(st => st.kind === "check" || st.member);
    const lastAnswer = steps.map(st => !!st.answer).lastIndexOf(true);
    steps.forEach((st, si) => {
      if (st.kind === "check"){ out.push(`<div class=conline>${esc(conStepWords(st))}</div>`); return; }
      const m = members[st.member] || {};
      const head = `<b>${esc(st.member)}</b>${m.label ? ` <span class=cmodel>${esc(m.label)}</span>` : ""}` +
        (conStepWords(st) ? ` <span class=cstep>${esc(conStepWords(st))}</span>` : "") +
        (st.state && st.state !== "done" ? ` <span class=cbad>${esc(st.state)}</span>` : "");
      const open = m.session ? `<button class="sm ghost" data-conread="${esc(m.session)}" data-conname="${esc(c.name + " · " + st.member)}" title="everything this agent did: its tool calls and replies, read-only">Open conversation</button>` : "";
      const body = st.answer ? `<div class="md">${renderText(st.answer)}</div>` : `<div class=note>no answer${st.state ? " (" + esc(st.state) + ")" : ""}</div>`;
      out.push(`<details class="turn constep"${si === lastAnswer ? " open" : ""}><summary class=who>${head}</summary>${body}${open ? `<div class=btns>${open}</div>` : ""}</details>`);
    });
    if (run.current && !CON_FINAL.has(run.state)) out.push(`<div class=conline><span class="dot d-busy"></span>${esc(conStateOf(c).text)}</div>`);
    else {
      const st = conStateOf({state: run.state});
      out.push(`<div class="conline conend"><span class="dot ${st.dot}"></span>run ${ri + 1}: ${esc(st.text)}${run.error ? " - " + esc(run.error) : ""}</div>`);
    }
  });
  return out.join("");
}
// Pure: the bar over it - its agents, and what can be done now.
function conBarHtml(c){
  if (!c) return "";
  const running = !CON_FINAL.has(c.state) && c.state !== "waiting";
  const who = Object.entries(c.members || {}).map(([n, m]) => {
    const w = m.state && !CON_HELPER_FINAL.has(m.state);
    return m.session && !w
      ? `<button class="tiny ghost" data-conread="${esc(m.session)}" data-conname="${esc(c.name + " · " + n)}" title="${esc((m.label || "") + " - open its conversation, read-only")}">${esc(n)}</button>`
      : `<span class="cagent${w ? " on" : ""}" title="${esc((m.label || "") + (m.session ? "" : " - not started yet"))}">${w ? `<span class="dot d-busy"></span>` : ""}${esc(n)}</span>`;
  }).join("");
  const btns = (running ? `<button class="sm ghost danger" data-conact=stop>Stop</button>` : `<button class="sm ghost" data-conact=dismiss title="take it off the session list">Close</button>`) +
    `<button class="sm ghost" data-conact=map title="its agents, each a card">Show on Map</button>`;
  return `<span class=cagents>${who}</span><span class=btns>${btns}</span>`;
}
// Pure: the bar over a conversation read here.
function conReadBarHtml(r){
  return `<span class=note>Read-only: this session is not running.</span><span class=btns>` +
    `<button class=sm data-conact=resume title="open it again in a new terminal tab, where it carries on from here">Resume</button>` +
    (r.back ? `<button class="sm ghost" data-conact=back>Back to the constellation</button>` : "") + `</span>`;
}
// Pure: a conversation's turns, as the chat draws them, read-only.
function conTurnsHtml(items){
  toolNames = new Map(); toolResults = new Map();
  for (const it of items) for (const b of it.blocks || [])
    if (b.kind === "tool" && b.id) toolNames.set(b.id, b.name); else if (b.kind === "result" && b.id) toolResults.set(b.id, b.text);
  const none = new Set();
  return items.map((it, i) => {
    const body = shapeBlocks(it, i, none);
    if (!body) return "";
    return `<div class="turn${it.speaker === "you" ? " you-turn" : ""}${it.note ? " sys" : ""}"><div class="who ${esc(it.speaker || it.role || "")}">${
      esc(it.note || SPEAKER[it.speaker] || it.speaker || it.role || "")}</div>${body}</div>`;
  }).join("") || `<div class=note>nothing in it yet</div>`;
}

function drawConRows(){
  const now = Date.now() / 1000;
  setHtml("#conrows", conRows(conList, now).map(c => conRowHtml(c, view === "constellation" && !conReading && conPick === c.id)).join(""));
}
async function loadCons(){
  let d;
  try { d = await get("/api/constellations"); } catch (e) { return; }
  if (!d || !d.ok) return;
  conList = d.constellations || [];
  drawConRows();
  if (view === "constellation" && conPick && !conReading) loadConDetail();
}
async function loadConDetail(){
  const id = conPick;
  let d;
  try { d = await get("/api/constellation?id=" + encodeURIComponent(id)); } catch (e) { return; }
  if (id !== conPick || !d || !d.ok) return;
  conDetail = d;
  drawCon();
}
function drawCon(){
  if (view !== "constellation") return;
  if (conReading) return;
  const c = conDetail && conDetail.id === conPick ? conDetail : conList.find(x => x.id === conPick);
  setText($("#title"), c ? c.name : "constellation");
  const sub = c ? ["flow constellation " + c.id, c.state === "waiting" ? "" : conStateOf(c).text, c.cost ? fmtMoney(c.cost) : "",
    c.worktree ? "worktree " + String(c.worktree).split(/[\\/]/).pop() : ""].filter(Boolean).join(" · ") : "";
  setText($("#sub"), sub);
  setHtml("#conbar", conBarHtml(c));
  const log = $("#conlog"), end = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  setHtml("#conlog", conLogHtml(conDetail && conDetail.id === conPick ? conDetail : null));
  if (end) log.scrollTop = log.scrollHeight;
  const first = !c || c.state === "waiting";
  $("#prompt").placeholder = first ? CON_PH_FIRST : CON_PH_NEXT;
  $("#send").disabled = conBusy || (!!c && !CON_FINAL.has(c.state) && c.state !== "waiting");
  $("#send").title = first ? "start it with this task (Enter)" : "run it again with this (Enter); it takes one while it is not running";
}
// Into the view: a constellation's (`id`), or a conversation read here
// (`read`: {sid, name, back}).
function enterConView(){
  if (view === "constellation") return;
  if (view === "fleet") leaveFleet();
  if (typeof leaveSysView === "function") leaveSysView();
  closeTask();
  if (!$("#findpop").hidden) openFind(false);
  view = "constellation";
  $("#app").classList.add("conv");
  $("#sessionpane").hidden = true;
  $("#conview").hidden = false;
  $("#send").textContent = "Send";
}
function openConView(id){
  conPick = id;
  conReading = null;
  if (!conDetail || conDetail.id !== id) conDetail = null;
  enterConView();
  $("#conview").classList.remove("reading");
  syncDraft();
  drawCon();
  drawConRows();
  drawSessions();
  loadConDetail();
  $("#prompt").focus();
}
async function openConversation(sid, name, back){
  enterConView();
  conReading = {sid, name, back: back || null};
  $("#conview").classList.add("reading");
  setText($("#title"), name || "conversation");
  setText($("#sub"), "session " + sid);
  setHtml("#conbar", conReadBarHtml(conReading));
  setHtml("#conlog", `<div class=note>reading its conversation…</div>`);
  $("#prompt").placeholder = "read-only - Resume opens it again to carry on";
  $("#send").disabled = true;
  drawConRows();
  let d;
  try { d = await get("/api/conversation?session=" + encodeURIComponent(sid)); } catch (e) { d = {error: "the dispatcher did not answer"}; }
  if (!conReading || conReading.sid !== sid) return;
  setHtml("#conlog", Array.isArray(d.items) && d.items.length ? conTurnsHtml(d.items) : `<div class=note>${esc(d.error || "no conversation found for it")}</div>`);
}
function leaveConView(){
  if (view !== "constellation") return;
  view = "session";
  conReading = null;
  $("#app").classList.remove("conv");
  $("#conview").hidden = true;
  $("#sessionpane").hidden = false;
  $("#prompt").placeholder = PROMPT_PH;
  $("#send").textContent = "Send";
  $("#send").title = "Enter";
  $("#send").disabled = false;
  drawConRows();
}
// The prompt box, while a constellation shows: its task.
async function conSend(){
  const text = $("#prompt").value.trim();
  if (conReading){ say("this conversation is read-only: Resume opens it again"); return; }
  if (!text || !conPick || conBusy) return;
  const id = conPick;
  conBusy = true;
  $("#send").disabled = true;
  say("giving it its task…");
  let r;
  try { r = await post("/api/constellation/task", {id, task: text}); } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  conBusy = false;
  if (r.ok){ clearPrompt("con:" + id, text); say("run " + r.run + " started"); }
  else say(r.error || "refused");
  await loadCons();
  if (view === "constellation" && conPick === id) loadConDetail();
}
async function conAct(act){
  const id = conPick;
  let r = {ok: true};
  if (act === "back"){ const b = conReading && conReading.back; if (b) openConView(b); return; }
  if (act === "map"){ if (typeof showOnMap === "function") showOnMap(id); return; }
  if (act === "resume"){
    const sid = conReading && conReading.sid;
    try { r = await post("/api/resume", {session_id: sid, where: "window"}); } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
    say(r.ok ? "resuming it in a new terminal tab" : r.error || "it did not resume");
    return;
  }
  try { r = await post(act === "stop" ? "/api/constellation/stop" : "/api/constellation/dismiss", {id}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  say(r.ok ? (act === "stop" ? "stopping it" : "closed") : r.error || "refused");
  await loadCons();
  if (r.ok && act === "dismiss"){ if (selected) select(selected); else setView("session"); }
}
$("#conrows").addEventListener("click", e => {
  const row = e.target.closest("[data-conrow]");
  if (row) openConView(row.dataset.conrow);
});
$("#conrows").addEventListener("keydown", e => {
  const row = e.target.closest("[data-conrow]");
  if (row && (e.key === "Enter" || e.key === " ")){ e.preventDefault(); openConView(row.dataset.conrow); }
});
$("#conview").addEventListener("click", e => {
  const read = e.target.closest("[data-conread]");
  if (read){ openConversation(read.dataset.conread, read.dataset.conname, conReading ? conReading.back : conPick); return; }
  const act = e.target.closest("[data-conact]");
  if (act) conAct(act.dataset.conact);
});
