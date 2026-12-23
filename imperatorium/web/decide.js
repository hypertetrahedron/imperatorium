let ticks = 0;
async function tick(){
  watchStream();
  try {
    if (!streamUp) gotSessions((await get("/api/sessions")).sessions || []);
    // A session that never started is given up on even with no news.
    else if (provisional.some(p => p.until && Date.now() > p.until)) gotSessions(sessions.filter(x => !x.provisional));
    else if (!document.hidden) drawSessions();  // ages on the tiles keep counting between pushes
    // Hidden, the window keeps only its session list: the meter, approvals,
    // fleet, status panel and open tab (a git or transcript read each, the
    // Changes tab five git a time) wait until it is looked at again.
    if (!document.hidden) {
      if (ticks % 3 === 0) drawMeter();
      // The stream pushes a `pending` event when one is parked or answered:
      // while it is up the timer is only a fallback (2026-12-12 review, P8).
      if (ticks % (streamUp ? 10 : 2) === 0) drawPending();
      if (ticks % 2 === 1) loadFleet();
      if (ticks % 2 === 0) loadCons();
      if (ticks % 20 === 0) loadPrefs();
      if (ticks % 7 === 0) checkBoot(reloadForNewDispatcher);
      loadStatus(false);
      await refreshTab(false);
    }
    noteDown(false);
  } catch (e) { /* dispatcher restarting; the page keeps what it has */ if (e && e.down) noteDown(true); }
  ticks++;
  setTimeout(tick, 1500);
}
// Shown again: catch up at once rather than at the next tick.
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  try { drawSessions(); drawPending(); loadStatus(true); refreshTab(true); } catch (e) {}
});

async function loadPrefs(){
  try { const r = await get("/api/prefs"); Object.assign(prefs, r.prefs || {}); } catch (e) {}
  $("#group").value = prefs.group || "state";
}

// -- parked permission requests ---------------------------------------
// Only present when policy.json parks `ask` decisions for the window. The
// hook is blocked while one shows; it stays until it is answered, sent to
// the console, or the session stops waiting for it. One from a remote host
// says which host, first.
let pendingSig = "";
const hostTag = i => i.host ? `<span class="dqhost" title="a session on ${esc(i.host)}">${esc(i.host)}</span>` : "";
// Pure: the verdict a key gives the first permission request, if any.
function decisionKey(k, rowThere){
  if (!rowThere) return null;
  return k === "a" ? "allow" : k === "d" ? "deny" : null;
}
// The first permission request's button for a verdict: question cards
// (.dqq) carry data-dv buttons too, and A/D must never decline a question.
const permissionButton = verdict => `#decide .dq:not(.dqq) [data-dv${verdict ? `="${verdict}"` : ""}]`;
// When the bar last changed under the pointer: a click that lands right
// after a redraw was aimed at whatever was there before, so it is dropped.
let decideDrawnAt = 0, decideAsked = 0, decideApplied = 0;
const DECIDE_SETTLE_MS = 400;
async function drawPending(){
  let d;
  const my = ++decideAsked;
  try { d = await get("/api/pending"); } catch (e) { return; }
  // An older answer arriving after a newer one was drawn must not bring back
  // a request just decided (a newer poll that failed does not hold it up).
  if (my < decideApplied) return;
  decideApplied = my;
  const items = d.pending || [];
  const sig = JSON.stringify(items.map(i => i.id));
  if (sig === pendingSig) return;
  // A press is down in the bar: redraw after its release, not under it.
  if (held("#decide", () => drawPending())) return;
  pendingSig = sig;
  const asked = pendingNow.some(i => i.questions) || items.some(i => i.questions);
  const before = new Set(pendingNow.map(i => i.id));
  pendingNow = items;
  drawSessions();
  showAsker(items.filter(i => !before.has(i.id)));
  // A question's line in the chat says where to answer it.
  if (asked && typeof drawLog === "function") drawLog();
  $("#decide").hidden = !items.length;
  keepQuestions();
  $("#decide").innerHTML = items.map(i => i.questions ? questionHtml(i) : `<div class="dq" data-sk="${esc(i.session_id || "")}"><span title="${esc(i.input)}">${
    hostTag(i)}<b>${esc(folder(i.cwd))}</b> wants ${esc(i.tool)}: ${esc(i.input)}${i.reason ? " - " + esc(i.reason) : ""}</span>
    <button class="sm" data-dv="allow" data-di="${esc(i.id)}" title="A">Allow</button>
    <button class="sm danger" data-dv="deny" data-di="${esc(i.id)}" title="D">Deny</button>
    <button class="sm ghost" data-dv="pass" data-di="${esc(i.id)}" title="answer it in the session's console instead${
      i.host ? " (on " + esc(i.host) + ")" : ""}">Console</button>${
      i === items.find(x => !x.questions) ? `<span class="qkeys">A allow · D deny</span>` : ""}</div>`).join("");
  decideDrawnAt = performance.now();
  document.querySelectorAll("[data-dv]").forEach(b => b.onclick = async e => {
    if (e && e.isTrusted && performance.now() - decideDrawnAt < DECIDE_SETTLE_MS){
      $("#say").textContent = "the requests just changed - check which one and click again";
      return;
    }
    const card = b.closest(".dqq");
    const body = {id: b.dataset.di, verdict: b.dataset.dv, who: "window"};
    if (card && b.dataset.dv === "allow") body.answers = questionAnswers(card);
    const r = await post("/api/decide", body);
    const done = card ? {allow: "answer sent", pass: "left to the terminal", deny: "declined"}[b.dataset.dv]
      : b.dataset.dv === "pass" ? "left to the console" : b.dataset.dv + " sent";
    $("#say").textContent = r.ok ? done : "too late - it already expired";
    pendingSig = ""; drawPending();
  });
  document.querySelectorAll("#decide .dqq").forEach(wireQuestion);
}

// A request that has just arrived: its tile is scrolled into view, unless
// it is the open one. Only on arrival, so the list is not pulled about.
function showAsker(fresh){
  const k = (fresh.find(i => i.session_id && i.session_id !== selected) || {}).session_id;
  const s = k && sessions.find(x => key(x) === k);
  if (!s) return;
  const el = [...document.querySelectorAll("#sessions .s.asking")].find(e => e.dataset.k === k) ||
    [...document.querySelectorAll("#sessions .fam.asking")].find(e => e.dataset.fam === projectOf(s));
  if (el && el.scrollIntoView) el.scrollIntoView({block: "nearest"});
}
// Pointing at a card in the Decision Bar points out its tile too.
function pointTile(k, on){
  document.querySelectorAll("#sessions .s.asking").forEach(el =>
    el.classList.toggle("pointed", on && el.dataset.k === k));
}
$("#decide").addEventListener("mouseover", e => {
  const card = e.target.closest && e.target.closest("[data-sk]");
  pointTile(card ? card.dataset.sk : null, !!card);
});
$("#decide").addEventListener("mouseleave", () => pointTile(null, false));

// An AskUserQuestion parked by the permission hook: the same choices the
// terminal's dialog offers, answered here instead. "Other" is free text, as
// in the terminal; a multi-select answer is its labels joined with ", ".
// Like Claude Code's dialog it shows one question at a time (2026-11-16):
// with several, a row of tabs - one per question, ☐ until answered, then a
// Submit tab that reviews the answers - and ←/→ to move between them;
// picking a single-select choice moves on to the next. Number keys pick a
// choice while the card has focus.
function questionHtml(i){
  const n = i.questions.length, many = n > 1;
  const tabs = !many ? "" : `<div class="qtabs" role="tablist">` +
    `<button type="button" class="qnav" data-qstep="-1" title="previous question (←)" aria-label="previous question">&#8592;</button>` +
    i.questions.map((q, k) => `<button type="button" class="qtab${k ? "" : " on"}" role="tab" data-qtab="${k}" title="${
      esc(q.question)}"><span class="qbox">&#9744;</span>${esc(q.header || "Question " + (k + 1))}</button>`).join("") +
    `<button type="button" class="qtab qsubmit" role="tab" data-qtab="${n}" title="review and submit">&#10004; Submit</button>` +
    `<button type="button" class="qnav" data-qstep="1" title="next question (→)" aria-label="next question">&#8594;</button></div>`;
  const qs = i.questions.map((q, k) => `<div class="qq" data-k="${k}" data-multi="${q.multiSelect ? 1 : ""}"
      data-q="${esc(q.question)}"${k ? " hidden" : ""}>
    <div class="qt">${!many && q.header ? `<span class="chip">${esc(q.header)}</span>` : ""}${esc(q.question)}${
      q.multiSelect ? ` <small>(choose any)</small>` : ""}</div>
    <div class="qo">${q.options.map((o, m) => `<button type="button" data-opt="${esc(o.label)}"><span class="qn">${
      q.multiSelect ? "&#9744;" : (m + 1) + "."}</span>${esc(o.label)}${o.description ? `<small>${esc(o.description)}</small>` : ""}</button>`).join("")}
      <input type="text" class="qother" placeholder="Other - type your own answer" aria-label="Other answer"></div></div>`).join("");
  const review = !many ? "" : `<div class="qrev" data-k="${n}" hidden><div class="qt">Review your answers</div><div class="qrl"></div></div>`;
  return `<div class="dq dqq" data-di="${esc(i.id)}" data-sk="${esc(i.session_id || "")}" tabindex="-1"><div>${hostTag(i)}<b>${esc(folder(i.cwd))}</b> is asking you${
    many ? " " + n + " questions" : ""}:</div>${tabs}${qs}${review}
    <div class="qa"><button class="sm" data-dv="allow" data-di="${esc(i.id)}" disabled>Submit answer${many ? "s" : ""}</button>
    <button class="sm ghost" data-dv="pass" data-di="${esc(i.id)}" title="Show the question at the session's terminal now">Answer in terminal</button>
    <button class="sm danger" data-dv="deny" data-di="${esc(i.id)}" title="Tell Claude you declined to answer">Decline</button>
    <span class="qkeys">${many ? "&#8592;/&#8594; question · " : ""}1-9 choose · Enter ${many ? "next" : "submit"}</span></div></div>`;
}

// Pure: what each question of a card has been answered with, by question.
function questionAnswers(card){
  const out = {};
  card.querySelectorAll(".qq").forEach(qq => {
    const picked = [...qq.querySelectorAll("button.on")].map(b => b.dataset.opt);
    const other = qq.querySelector(".qother").value.trim();
    if (other) picked.push(other);
    if (picked.length) out[qq.dataset.q] = picked.join(", ");
  });
  return out;
}

// A card's page and choices, kept across a redraw of the Decision Bar (one
// more request arriving redraws it) by the request's id.
const questionKept = new Map();
function keepQuestions(){
  questionKept.clear();
  document.querySelectorAll("#decide .dqq").forEach(card => questionKept.set(card.dataset.di, {
    at: +(card.dataset.at || 0),
    qs: [...card.querySelectorAll(".qq")].map(qq => ({
      on: [...qq.querySelectorAll("button.on")].map(b => b.dataset.opt),
      other: qq.querySelector(".qother").value})),
  }));
}

function wireQuestion(card){
  const submit = card.querySelector('[data-dv="allow"]');
  const pages = [...card.querySelectorAll(".qq, .qrev")];
  const qqs = [...card.querySelectorAll(".qq")];
  const answered = qq => !!qq.querySelector("button.on") || !!qq.querySelector(".qother").value.trim();
  const check = () => {
    submit.disabled = Object.keys(questionAnswers(card)).length < qqs.length;
    qqs.forEach((qq, k) => {
      const box = card.querySelector(`[data-qtab="${k}"] .qbox`);
      if (box) box.innerHTML = answered(qq) ? "&#9746;" : "&#9744;";
      if (qq.dataset.multi) qq.querySelectorAll("button[data-opt] .qn").forEach(m =>
        m.innerHTML = m.parentNode.classList.contains("on") ? "&#9746;" : "&#9744;");
    });
  };
  const show = k => {
    const at = Math.max(0, Math.min(pages.length - 1, k));
    card.dataset.at = at;
    pages.forEach((p, i) => p.hidden = i !== at);
    card.querySelectorAll("[data-qtab]").forEach(t => {
      t.classList.toggle("on", +t.dataset.qtab === at);
      t.setAttribute("aria-selected", +t.dataset.qtab === at ? "true" : "false");
    });
    const rev = card.querySelector(".qrev");
    if (rev && !rev.hidden){
      const got = questionAnswers(card);
      rev.querySelector(".qrl").innerHTML = qqs.map((qq, i) => `<div class="qr" data-qtab="${i}" title="change this answer"><span class="qrq">${
        esc(qq.dataset.q)}</span><span class="${got[qq.dataset.q] ? "qra" : "qra none"}">${
        esc(got[qq.dataset.q] || "not answered")}</span></div>`).join("");
    }
  };
  const step = d => show(+(card.dataset.at || 0) + d);
  // The next page, or with the last one done, the answer goes.
  const onward = () => {
    if (+(card.dataset.at || 0) < pages.length - 1) step(1);
    else if (!submit.disabled) submit.click();
  };
  card.addEventListener("click", e => {
    const t = e.target.closest("[data-qtab]");
    if (t){ show(+t.dataset.qtab); return; }
    const n = e.target.closest("[data-qstep]");
    if (n) step(+n.dataset.qstep);
  });
  card.addEventListener("keydown", e => {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const inOther = e.target.classList && e.target.classList.contains("qother");
    if (inOther){
      if (e.key === "Enter"){ e.preventDefault(); onward(); }
      return;
    }
    if (e.key === "ArrowLeft"){ e.preventDefault(); step(-1); }
    else if (e.key === "ArrowRight"){ e.preventDefault(); step(1); }
    else if (/^[1-9]$/.test(e.key)){
      const page = pages[+(card.dataset.at || 0)];
      const opts = page && page.classList.contains("qq") ? page.querySelectorAll("button[data-opt]") : [];
      if (+e.key <= opts.length){ e.preventDefault(); opts[+e.key - 1].click(); }
      else if (+e.key === opts.length + 1){ e.preventDefault(); page.querySelector(".qother").focus(); }
    }
    else if (e.key === "ArrowDown" || e.key === "ArrowUp"){
      const page = pages[+(card.dataset.at || 0)];
      const opts = [...page.querySelectorAll("button[data-opt], .qother, .qr")];
      if (!opts.length) return;
      e.preventDefault();
      const i = opts.indexOf(document.activeElement);
      opts[wrapStep(i, e.key === "ArrowDown" ? 1 : -1, opts.length)].focus();
    }
  });
  qqs.forEach(qq => {
    const multi = !!qq.dataset.multi, other = qq.querySelector(".qother");
    qq.querySelectorAll("button[data-opt]").forEach(b => b.onclick = () => {
      if (!multi) { qq.querySelectorAll("button.on").forEach(x => x !== b && x.classList.remove("on")); other.value = ""; }
      b.classList.toggle("on");
      check();
      // A single choice is the whole answer: on to the next question, as the
      // terminal's dialog does. (One question alone waits for Submit.)
      if (!multi && b.classList.contains("on") && pages.length > 1) onward();
    });
    other.oninput = () => {
      if (!multi && other.value.trim()) qq.querySelectorAll("button.on").forEach(x => x.classList.remove("on"));
      check();
    };
  });
  // Back where it was before a redraw, choices and all.
  const kept = questionKept.get(card.dataset.di);
  if (kept){
    qqs.forEach((qq, k) => {
      const q = kept.qs[k];
      if (!q) return;
      qq.querySelectorAll("button[data-opt]").forEach(b => b.classList.toggle("on", q.on.includes(b.dataset.opt)));
      qq.querySelector(".qother").value = q.other || "";
    });
  }
  check();
  show(kept ? kept.at : 0);
}

// -- usage meter (the drawing is shared with the matrix) ---------------
async function drawMeter(){
  let u;
  try { u = await get("/api/usage"); } catch (e) { return; }
  const html = meterHtml(u);
  if ($("#meter").dataset.sig !== html){ $("#meter").innerHTML = html; $("#meter").dataset.sig = html; }
}

// A click opens the Meter Details and another folds them; remembered here.
let meterOpen = false;
try { meterOpen = localStorage.getItem("imperatorium.meterOpen") === "1"; } catch (e) {}
function foldMeter(open){
  meterOpen = open;
  $("#meter").classList.toggle("open", open);
  $("#meter").setAttribute("aria-expanded", String(open));
  try { localStorage.setItem("imperatorium.meterOpen", open ? "1" : "0"); } catch (e) {}
}
$("#meter").addEventListener("click", () => foldMeter(!meterOpen));
$("#meter").addEventListener("keydown", e => {
  if (e.key === "Enter" || e.key === " ") { e.preventDefault(); foldMeter(!meterOpen); }
});
foldMeter(meterOpen);

