// -- how each kind of text is shown ----------------------------------------
// Full is the whole block, as it always was; Compact folds a block to its
// first line, opened by a click; Hidden leaves it out. Kept in this browser,
// the same for every session.
const SHAPES = [["prompt", "Prompts"], ["reply", "Replies"], ["thinking", "Thinking"],
  ["tool", "Tool calls"], ["result", "Tool results"], ["system", "System"]];
const MODES = ["full", "compact", "hidden"];
const SUMMARY_NOTE = "earlier conversation, summarised";
let shape = {};
try { shape = JSON.parse(localStorage.getItem("imperatorium.shape") || "{}") || {}; } catch (e) { shape = {}; }
function shapeOf(cat){ return MODES.includes(shape[cat]) ? shape[cat] : "full"; }
// View > Display Times: each block of the chat says when it was written, so
// "done in 10 minutes" can be read against a clock. Off unless turned on.
let showTimes = false;
try { showTimes = localStorage.getItem("imperatorium.times") === "1"; } catch (e) {}
// View > Group tool calls: each run of tool calls and their results, one
// after another in a turn, is folded into one group, collapsed until opened.
// Each group opens on its own. Off unless turned on.
let groupTools = false;
try { groupTools = localStorage.getItem("imperatorium.group") === "1"; } catch (e) {}

function stampHtml(b){
  const t = showTimes && blockTime(b.at, Date.now(), timeZone);
  return t ? `<span class=bt title="${esc(t.title)}">${esc(t.text)}</span>` : "";
}

function categoryOf(it, b){
  if (it.note) return "system";
  if (b.kind === "text") return it.speaker === "you" || it.speaker === "peer" ? "prompt" : "reply";
  return b.kind;
}

function oneLine(b){
  const mates = b.kind === "text" && teammateParts(b.text);
  if (mates) return teammateLine(mates);
  const text = b.kind === "tool" ? b.summary : b.text;
  return String(text || "").split("\n").map(l => l.trim()).find(l => l) || "";
}

function compactBlock(b, k, open){
  const tag = b.kind === "tool" ? b.name : b.kind === "result" ? (b.is_error ? "error" : "result")
            : b.kind === "thinking" ? "thinking" : "";
  return `<details class="cmp" data-k="${k}"${open ? " open" : ""}><summary>${
    tag ? `<span class="k${b.is_error ? " err" : ""}">${esc(tag)}</span>` : ""}<span class="ln">${
    esc(oneLine(b))}</span></summary>${renderBlock(b)}</details>`;
}

// What Group tool calls folds together: calls and results. A question card
// is not folded away, since it waits on you.
const groupable = b => (b.kind === "tool" && !b.questions) || b.kind === "result";

// Pure: a group's one line - how many calls, which tools, how many failed.
function groupLine(bs){
  const names = new Map();
  let calls = 0, failed = 0;
  for (const b of bs){
    if (b.kind === "tool"){ calls++; names.set(b.name, (names.get(b.name) || 0) + 1); }
    else if (b.is_error) failed++;
  }
  return {calls, failed, list: [...names].map(([n, c]) => c > 1 ? n + " ×" + c : n).join(", ")};
}

function groupHtml(bs, inner, k, open){
  const g = groupLine(bs);
  return `<details class="tgroup" data-k="${k}"${open ? " open" : ""}><summary><span class="k">${
    g.calls} tool call${g.calls === 1 ? "" : "s"}</span><span class="ln">${esc(g.list)}</span>${
    g.failed ? `<span class="gf">${g.failed} failed</span>` : ""}</summary><div class="gb">${inner}</div></details>`;
}

// -- turns from other sessions (2026-12-14) -------------------------------------
// A request another session sent, the reply to one this session sent, or a
// message Imperatorium delivered for someone else is not the person's: the
// dispatcher gives it speaker `peer` and says who in `from`, and it is drawn
// in a colour of its own. In a Helper's own conversation, its prompts are
// the starting session's (`helperOf`, its name).
function peerFrom(it, helperOf){
  if (it.note) return "";
  if (it.speaker === "peer") return it.from || SPEAKER.peer;
  if (it.speaker === "you" && helperOf && !mateTurn(it)) return "from " + helperOf;
  return "";
}
// Pure-ish: the name of the session that started Helper session `s`, or "".
function helperStarter(s){
  if (!s || !s.helper) return "";
  const p = parentKey(s), parent = p && sessions.find(x => key(x) === p);
  return parent ? nameOf(parent) : (s.helper.parent_name || "the session that started it");
}

// -- copying a block -----------------------------------------------------------
// Every block of the chat has a copy button, and so does each code block in
// it (2026-12-14, user request: no selecting and ctrl+C). It copies the
// block's own text - a reply's Markdown, not the page drawn from it; a tool
// call's command or argument; a result as the window has it (cut short if
// the dispatcher cut it).
const COPY_ICON = `<svg viewBox="0 0 16 16" width=12 height=12 aria-hidden=true><rect x=5.5 y=5.5 width=8 height=9 rx=1.5 /><path d="M10.5 3.5v-1a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h1" /></svg>`;
const COPIED_ICON = `<svg viewBox="0 0 16 16" width=12 height=12 aria-hidden=true><path d="M3 8.5l3.2 3.2L13 4.8" stroke-linecap=round stroke-linejoin=round /></svg>`;
const copyButton = (attr, what) =>
  `<button type=button class=cpb ${attr} title="copy ${what}" aria-label="copy ${what}">${COPY_ICON}</button>`;

// Pure: what a block's button says it copies.
function copyWhat(it, b){
  if (b.kind === "tool") return b.questions && b.questions.length ? "the questions"
    : SHELL_TOOLS.test(b.name) ? "the command" : "the call";
  if (b.kind === "result") return b.truncated ? "the result (as cut short here)" : "the result";
  if (it.speaker === "peer") return "the message";
  return {prompt: "the prompt", reply: "the reply", thinking: "the thinking", system: "the text"}[categoryOf(it, b)] || "the text";
}

// Pure: the text a block's button copies.
function blockSource(b){
  if (b.kind === "text"){
    const mates = teammateParts(b.text);
    return mates ? mates.map(p => p.text || p.summary || "").filter(Boolean).join("\n\n") : String(b.text == null ? "" : b.text);
  }
  if (b.kind === "tool"){
    if (b.questions && b.questions.length)
      return b.questions.map(q => [q.question].concat((q.options || []).map(o => "- " + (o.label || ""))).join("\n")).join("\n\n");
    return [String(b.summary || b.name || ""), b.diff || ""].filter(Boolean).join("\n\n");
  }
  return String(b.text == null ? "" : b.text);
}

// Pure: each code block in `html` with a copy button of its own.
function withCodeCopy(html){
  return html.replace(/<pre class="code[\s\S]*?<\/pre>/g, m => `<div class=cwrap>${copyButton("data-cpc", "the code")}${m}</div>`);
}

// Pure: block `b` of turn `it`, drawn as `html`, with its copy button. `k`
// is its place ("turn.block"), which the button names.
function blockWrap(it, b, k, html){
  return `<div class=blk>${copyButton(`data-cpb="${k}"`, copyWhat(it, b))}${withCodeCopy(html)}</div>`;
}

// Pure: the text a copy button in the chat names, from the conversation
// (`items`) and the prompts on their way (`pend`); null when it is gone.
function copySource(attrs, items, pend){
  if (attrs.cpb != null){
    const [i, j] = String(attrs.cpb).split(".").map(Number);
    const b = items[i] && (items[i].blocks || [])[j];
    return b ? blockSource(b) : null;
  }
  if (attrs.cpp != null){
    const p = (pend || []).find(x => String(x.id) === String(attrs.cpp));
    return p ? String(p.text || "") : null;
  }
  return null;
}

// A copy button was clicked: copy, and show it was done on the button.
async function copyClicked(btn){
  const pre = btn.dataset.cpc != null && btn.parentElement && btn.parentElement.querySelector("pre");
  const text = pre ? pre.textContent : copySource(btn.dataset, logItems, pendingSent[selected]);
  if (text == null) return say("that block is no longer here");
  const ok = await copyText(text);
  say(ok ? "copied" : "the browser would not copy it");
  if (!ok) return;
  btn.innerHTML = COPIED_ICON; btn.classList.add("done");
  setTimeout(() => { btn.innerHTML = COPY_ICON; btn.classList.remove("done"); }, 1200);
}

// One turn's blocks as the controls say. `k` names a block by its place in
// the conversation, so one opened by hand stays open across repaints; a
// group is named "g" + its first block's.
function shapeBlocks(it, i, opened){
  const one = (b, j) => {
    const m = shapeOf(categoryOf(it, b));
    if (m === "hidden") return "";
    const k = i + "." + j;
    return stampHtml(b) + blockWrap(it, b, k, m === "compact" ? compactBlock(b, k, opened.has(k)) : renderBlock(b));
  };
  if (!groupTools) return it.blocks.map(one).join("");
  let out = "", run = [];
  const flush = () => {
    if (!run.length) return;
    const inner = run.map(([b, j]) => one(b, j)).join(""), bs = run.map(([b]) => b), k = "g" + i + "." + run[0][1];
    run = [];
    if (!inner) return;
    out += bs.some(b => b.kind === "tool") ? groupHtml(bs, inner, k, opened.has(k)) : inner;
  };
  it.blocks.forEach((b, j) => {
    if (groupable(b)){ run.push([b, j]); return; }
    // Something hidden between two calls does not end the run.
    if (shapeOf(categoryOf(it, b)) === "hidden") return;
    flush();
    out += one(b, j);
  });
  flush();
  return out;
}

function drawShape(){
  // The View menu's button is lit while any kind of text is not shown in full.
  $("#viewmenu>summary").classList.toggle("mod", groupTools || SHAPES.some(([cat]) => shapeOf(cat) !== "full"));
  $("#shape").innerHTML = SHAPES.map(([cat, label]) => {
    const m = shapeOf(cat);
    return `<label>${label}<select class="tiny${m === "full" ? " full" : ""}" data-shape="${cat}">${
      MODES.map(x => `<option value="${x}"${x === m ? " selected" : ""}>${
        x[0].toUpperCase() + x.slice(1)}</option>`).join("")}</select></label>` + (cat !== "result" ? "" :
      `<label title="fold each run of tool calls and their results into one group, collapsed until you open it">Group tool calls<input type=checkbox data-group${
        groupTools ? " checked" : ""}></label>`);
  }).join("") + `<label title="show when each part of the chat was written">Display Times<input type=checkbox data-times${
    showTimes ? " checked" : ""}></label>`;
}

let logItems = [], opened = new Set(), openedFor = null;
// A long session is thousands of elements, and building them all was most of
// what switching to it cost, so the newest turns are drawn first and earlier
// ones on request. `logShown` is how many, per selected session.
const LOG_WINDOW = 60, LOG_STEP = 200;
let logShown = LOG_WINDOW;
// Pure: the index of the first item drawn.
const logStart = (n, shown) => Math.max(0, n - shown);

// Recently viewed sessions' items, so switching back paints at once and the
// poll that follows only has to confirm nothing changed.
const CONV_KEEP = 8;
const convCache = new Map();  // session key -> {items, sig}, oldest first
function rememberConv(k, items, sig){
  convCache.delete(k);
  convCache.set(k, {items, sig});
  while (convCache.size > CONV_KEEP) convCache.delete(convCache.keys().next().value);
}

function setLog(items, sig, force){
  lastSig = sig;
  logItems = items;
  // New turns can match an open search; earlier indexes stay where they were.
  if (finds.q || finds.filter){
    finds.hits = findHits(items, finds.q, finds.filter, blockShown);
    finds.at = Math.min(Math.max(finds.at, 0), finds.hits.length - 1);
  }
  drawLog(force);
  const asked = items.filter(it => (it.speaker === "you" || it.speaker === "peer") && !mateTurn(it)).pop();
  currentPrompt = asked ? asked.blocks.filter(b => b.kind === "text").map(b => b.text).join("\n\n") : "";
  drawCurrent();
}

// A tile was clicked: show what this page last had for it, if anything.
function showCached(){
  resetFind();
  logFollow = true;
  logFresh = null;
  const hit = convCache.get(selected);
  if (hit){ setLog(hit.items, hit.sig, true); return; }
  lastSig = "";
  logItems = [];
  $("#log").innerHTML = `<div class="note">loading…</div>`;
}

function showEarlier(all){
  const log = $("#log"), below = log.scrollHeight - log.scrollTop;
  logShown = all ? logItems.length : logShown + LOG_STEP;
  drawLog();
  log.scrollTop = log.scrollHeight - below;  // keep what was in view in view
}

// Pure: how the turns drawn (`have`, each {i, sig}) differ from the ones
// wanted: indexes no longer wanted, new ones, and ones whose signature moved.
function logDiff(have, want){
  const was = new Map(have.map(n => [n.i, n.sig]));
  const keep = new Set(want.map(n => n.i));
  return {gone: have.filter(n => !keep.has(n.i)).map(n => n.i),
          fresh: want.filter(n => !was.has(n.i)).map(n => n.i),
          changed: want.filter(n => was.has(n.i) && was.get(n.i) !== n.sig).map(n => n.i)};
}

// What #log holds, as drawLog left it: the "show earlier" bar, one element
// per turn and the end marker. Anything else that writes into the log (a
// note, another session) makes it stale, and the next draw starts over.
const NEWEST = `<div class="newest"><div class="float">` +
  `<button data-newest="1" title="go to the end and follow it again">Show Most Recent</button></div></div>`;
let logDom = null;   // {for, earlier: {html, el}|null, nodes: [{i, sig, el}], newest}
const htmlEl = html => { const t = document.createElement("template"); t.innerHTML = html; return t.content.firstElementChild; };

function patchLog(log, earlier, want){
  let d = logDom;
  const intact = d && d.for === selected && d.newest.parentNode === log &&
    d.nodes.every(n => n.el.parentNode === log) && (!d.earlier || d.earlier.el.parentNode === log) &&
    log.children.length === d.nodes.length + 1 + (d.earlier ? 1 : 0);
  if (!intact){
    // From nothing: one parse for the lot, then each piece found again.
    log.innerHTML = earlier + want.map(w => w.html).join("") + NEWEST;
    const kids = [...log.children], n = want.length + 1 + (earlier ? 1 : 0);
    if (kids.length !== n){ logDom = null; return; }   // markup that does not nest: drawn, not tracked
    let at = 0;
    logDom = {for: selected, earlier: earlier ? {html: earlier, el: kids[at++]} : null,
      nodes: want.map(w => ({i: w.i, sig: w.sig, el: kids[at++]})), newest: kids[at]};
    return;
  }
  const diff = logDiff(d.nodes, want), gone = new Set(diff.gone), changed = new Set(diff.changed);
  d.nodes = d.nodes.filter(n => { if (gone.has(n.i)) n.el.remove(); return !gone.has(n.i); });
  let prev = null;
  if (earlier){
    if (!d.earlier || d.earlier.html !== earlier){
      const el = htmlEl(earlier);
      if (d.earlier) d.earlier.el.replaceWith(el); else log.insertBefore(el, log.firstChild);
      d.earlier = {html: earlier, el};
    }
    prev = d.earlier.el;
  } else if (d.earlier){ d.earlier.el.remove(); d.earlier = null; }
  const have = new Map(d.nodes.map(n => [n.i, n]));
  d.nodes = want.map(w => {
    let n = have.get(w.i);
    if (!n) n = {i: w.i, sig: w.sig, el: htmlEl(w.html)};
    else if (changed.has(w.i)){ const el = htmlEl(w.html); n.el.replaceWith(el); n = {i: w.i, sig: w.sig, el}; }
    const at = prev ? prev.nextSibling : log.firstChild;
    if (n.el !== at) log.insertBefore(n.el, at);
    prev = n.el;
    return n;
  });
  if (log.lastElementChild !== d.newest) log.append(d.newest);
}

function drawLog(force){
  if (!selected) return;
  // A busy session repaints the log on every change; not under a press.
  if (held("#log", () => drawLog(force))) return;
  const log = $("#log");
  if (openedFor !== selected){ opened = new Set(); openedFor = selected; logShown = LOG_WINDOW; logDom = null; }
  if (force) logFollow = true;
  const start = logStart(logItems.length, logShown);
  const earlier = start ? `<div class="earlier"><button data-earlier="1">show ${Math.min(start, LOG_STEP)} earlier</button>${
    start > LOG_STEP ? ` <button data-earlier="all">show all ${start}</button>` : ""}</div>` : "";
  const findSet = new Set(finds.hits);
  // A Helper's own prompts come from the session that started it.
  const helperOf = helperStarter(current());
  toolNames = new Map(); toolResults = new Map();
  for (const it of logItems) for (const b of it.blocks){
    if (b.kind === "tool" && b.id){ toolNames.set(b.id, b.name); if (b.questions) b.session = selected; }
    if (b.kind === "result" && b.id) toolResults.set(b.id, b.text);
  }
  // Each turn is its own element, kept while what it would be drawn from is
  // unchanged: a busy session adds a turn or finishes the last one, and the
  // rest of a long conversation stays as it is (scroll, selection, hover,
  // marks and open blocks included). Its signature is the html itself, so
  // anything a turn is drawn from - the shape controls, the blocks opened by
  // hand, the tool a result answers - changes it - plus the search, whose
  // marks are put into the element.
  const want = [];
  logItems.slice(start).forEach((it, j) => {
    const i = start + j;
    // Where the session compacted: the summary that replaced everything above
    // it, folded away, since the real conversation is now shown in full.
    let html;
    if (it.note === SUMMARY_NOTE)
      html = shapeOf("system") === "hidden" ? "" : `<details class="compact"><summary>compacted here - show the summary it kept</summary>${
        it.blocks.map((b, j) => blockWrap(it, b, i + "." + j, renderBlock(b))).join("")}</details>`;
    else if (helperHead(it))
      html = helperTurnHtml(it, helperHead(it), shapeBlocks(it, i, opened), i, findSet.has(i));
    else {
      const body = shapeBlocks(it, i, opened);
      const mate = mateTurn(it);
      const from = peerFrom(it, helperOf);
      html = !body ? "" : `<div class="turn${mate ? " mate-turn" : from ? " peer-turn" : it.speaker === "you" ? " you-turn" : ""}${it.note ? " sys" : ""}${findSet.has(i) ? " found" : ""}" data-i="${i}"><div class="who ${mate ? "mate" : from ? "peer" : esc(it.speaker || it.role)}">${
        esc(mate ? "teammate" : from || it.note || SPEAKER[it.speaker] || it.speaker || it.role)}${it.via && !from ? ` <span class="via" title="arrived through the session inbox: the window, the palette, impctl or another session">via inbox</span>` : ""}</div>${body}</div>`;
    }
    if (html) want.push({i, html, sig: findSet.has(i) ? html + "\0" + finds.q : html});
  });
  // Prompts sent from here that the conversation does not have yet, after it.
  pendingSent[selected] = settlePending(pendingSent[selected] || [], logItems);
  pendingSent[selected].forEach((p, j) => {
    const html = pendingHtml(p);
    want.push({i: logItems.length + j, html, sig: html});
  });
  (chatNotes[selected] || []).forEach((n, j) => {
    const html = noteHtml(n);
    want.push({i: logItems.length + pendingSent[selected].length + j, html, sig: html});
  });
  if (!want.length){
    log.innerHTML = earlier + `<div class="note">${logItems.length ? "everything here is hidden - see the display settings below" : "nothing yet"}</div>` + NEWEST;
    logDom = null;
  } else patchLog(log, earlier, want);
  drawCold(current());
  markFinds();
  if (logFollow) log.scrollTop = log.scrollHeight;
  markAway();
}

// -- a prompt just sent ------------------------------------------------------
// Shown at the end of the chat the moment it is sent, marked as on its way,
// until the conversation has it. Each one waits for one more turn of yours
// than the conversation had when it was sent (`base`, counting the ones
// already waiting). One that was not sent stays, marked, until dismissed or
// until you go on: another prompt sent after it was refused, or one more turn
// of yours in the conversation (typed at the terminal) - 2026-11-18: a bare
// /model's refusal stayed up through the prompts after it.
// Counted in prompts, not turns: prompts with no reply between them come back
// as one turn of yours - a stopped one leaves no reply (2026-11-17: two
// sends, each stopped with Esc, then a third, came back as two turns, and
// the third's note stayed for good) - but each keeps its own text.
const pendingSent = {};   // session key -> [{id, text, base, counted, state, note, after}]
let pendingSeq = 0;
const yourTurns = items => items.reduce((n, it) => it.speaker !== "you" || it.note ? n :
  n + (it.blocks || []).filter(b => b.kind === "text" && !teammateParts(b.text) &&
    !/^\[Request interrupted/.test(b.text)).length, 0);

// Pure: the prompts still waiting, given the conversation's items now.
function settlePending(list, items){
  const n = yourTurns(items);
  return list.filter(p => p.state !== "failed" ? n <= p.base
    : !list.some(x => x.id > p.after && x.state !== "failed") && !(p.counted && n > p.base));
}

function pendingHtml(p){
  const note = p.state === "sending" ? "sending…" : p.state === "failed" ? "not sent - " + p.note : p.note;
  return `<div class="turn you-turn pend ${p.state}" data-pend="${p.id}"><div class="who you">${esc(SPEAKER.you)}<span class="pnote">${
    esc(note)}</span>${p.state === "sending" ? "" : `<button class="ghost tiny" data-unpend="${p.id}" title="${
    p.state === "failed" ? "dismiss - the text is still in the prompt box" : "stop showing this here - it was sent"}" aria-label="dismiss">&#10005;</button>`}${
    p.state === "failed" && p.show ? `<button class="ghost tiny" data-showwin title="bring this session's terminal window to the front, to run it there">Show Window</button>` : ""}</div><div class=blk>${
    copyButton(`data-cpp="${p.id}"`, "the prompt")}${withCodeCopy(renderText(p.text))}</div></div>`;
}

function addPending(k, text){
  const list = pendingSent[k] || (pendingSent[k] = []);
  const p = {id: ++pendingSeq, text, state: "sending", note: "", counted: k === selected,
    base: (k === selected ? yourTurns(logItems) : 0) + list.filter(x => x.state !== "failed").length};
  list.push(p);
  if (k === selected){ logFollow = true; drawLog(); }
  return p;
}

// The dispatcher's answer: sent (waiting for Claude) or not. One that was
// not sent no longer counts towards the ones after it.
function settleSend(k, p, r, how){
  if (r.ok){ p.state = "sent"; p.note = how + " - waiting for Claude to respond"; }
  else {
    p.state = "failed"; p.note = r.error || "refused"; p.after = pendingSeq;
    for (const x of pendingSent[k] || []) if (x.id > p.id && x.state !== "failed") x.base--;
  }
  if (k === selected) drawLog();
}

function dropPending(id){
  for (const k in pendingSent) pendingSent[k] = pendingSent[k].filter(p => p.id !== id);
  drawLog();
}

// -- following the end of the conversation ---------------------------------
// The log follows new text while its end is in view. Only the reader's own
// scrolling changes that: scrolling up stops it, scrolling back to the end
// (or Show Most Recent) starts it again. Whether to follow is not re-measured
// on each redraw, because the log also shrinks under the reader - the process
// drawer opening, the status panel unfolding, the prompt box growing - and
// that pushed the end out of view and quietly stopped it following.
let logFollow = true;
const LOG_END = 24;  // px from the end that still counts as at the end
const logAtEnd = log => log.scrollHeight - log.scrollTop - log.clientHeight <= LOG_END;
function markAway(){
  const log = $("#log");
  log.classList.toggle("away", !logAtEnd(log));
}

// -- reviewed -----------------------------------------------------------------
// A session waiting on you is reviewed once its current conversation has
// been on screen, read to the end, for REVIEW_MS with this window in front:
// the dispatcher stops flagging it (diamond, bar, Matrix outline, Stream
// Deck, notifications) until it next needs you. Sent once per wait.
// Looking is enough (2026-11-30, user request): no click, key or wheel turn
// in the chat is needed any more. The window must be visible and have the
// focus, so a session finishing in a window left behind others is not
// reviewed; the moment on screen keeps a quick pass down the list (j/k, a
// tile clicked by mistake) from clearing every session it crosses.
// Only finished work: a session working, waiting on its own tasks (shells,
// monitors, subagents, wakeups) or blocked on a permission or a question
// cannot be reviewed yet - the dispatcher refuses it too.
// Not reviewed (the tile's ↺, unreview below) puts a session back to what it
// was and holds it from this until you have opened another session: you
// looked, but it still wants you later.
let logFresh = null;
const reviewedSent = {};
const REVIEW_MS = 1500;
let lookedAt = null, lookedSince = 0, lookTimer = null;
let reviewHeld = (() => { try { return localStorage.getItem("imperatorium.reviewheld") || null; } catch (e) { return null; } })();
function holdReview(k){
  reviewHeld = k;
  try { if (k) localStorage.setItem("imperatorium.reviewheld", k); else localStorage.removeItem("imperatorium.reviewheld"); } catch (e) {}
}
// The dispatcher's answer (registry.in_progress, sent as `in_progress`),
// plus what only the window knows: a permission card it is showing.
function inProgress(s){
  return !!s.in_progress ||
    pendingNow.some(p => p.session_id === key(s) || p.session_id === s.sessionId);
}
// Whether `s` is in front of you now: its fresh conversation shown to the
// end, in a visible window that has the focus.
function inView(s){
  return !!s && view === "session" && tab === "log" && logFresh === key(s) &&
    !document.hidden && document.hasFocus() && logAtEnd($("#log"));
}
// Guarded: it can run while the script is still loading, before `view` and
// `tab` exist.
function maybeReviewed(){ try { reviewedCheck(); } catch (e) {} }
function reviewedCheck(){
  const s = current();
  // Opening another session lets go of the one you marked not reviewed.
  if (reviewHeld && (!s || key(s) !== reviewHeld)) holdReview(null);
  if (!s || !s.attention || inProgress(s) || key(s) === reviewHeld || !inView(s)){ lookedAt = null; return; }
  const k = key(s), since = s.attention_since || s.status_changed_at || 0;
  if (reviewedSent[k] === since) return;
  // On screen since when; checked again once the moment is up.
  const at = k + "|" + since;
  if (lookedAt !== at){ lookedAt = at; lookedSince = Date.now(); }
  const left = REVIEW_MS - (Date.now() - lookedSince);
  if (left > 0){ clearTimeout(lookTimer); lookTimer = setTimeout(maybeReviewed, left + 20); return; }
  lookedAt = null;
  reviewedSent[k] = since;
  post("/api/reviewed", {session_id: k}).then(r => {
    if (!r || !r.ok || !r.reviewed) return;
    const row = sessions.find(x => key(x) === k);
    if (row && row.attention){ row.attention = false; row.reviewed = true; drawSessions(); }
  }).catch(() => { delete reviewedSent[k]; });
}
// The tile's ↺: a reviewed session goes back to waiting for you, as it was
// before you looked, and stays so while you are still on it.
async function unreview(k){
  holdReview(k);
  delete reviewedSent[k];
  let r;
  try { r = await post("/api/unreviewed", {session_id: k}); } catch (e) { r = null; }
  if (!r || !r.ok){ say((r && r.error) || "the dispatcher did not answer", k); return; }
  const row = sessions.find(x => key(x) === k);
  if (row && row.reviewed){
    row.reviewed = false; row.attention = true;
    document.title = titleFor(sessions.filter(x => x.attention).length);
    drawFavicon(sessions);
    drawSessions();
  }
  say("marked not reviewed - it waits for you again", k);
}
function showNewest(){
  const log = $("#log");
  logFollow = true;
  log.scrollTop = log.scrollHeight;
  markAway();
}

// Forget the signature of the chat on screen and read it again in full.
function reloadLog(){ lastSig = ""; loadLog(true); }
async function loadLog(force){
  if (!selected) { $("#log").innerHTML = `<div class="note">select a session</div>`; return; }
  // Still starting: nothing to read yet, only its note.
  if ((current() || {}).provisional){ lastSig = ""; logItems = []; drawLog(force); return; }
  let data;
  // The whole conversation, as the terminal shows it; the dispatcher answers
  // "unchanged" when what this page already has is current - including
  // what it had cached from an earlier visit.
  const want = selected;
  // `delta`: when the dispatcher has the version this page holds, it sends
  // only the items from the first that changed (`from`), spliced on here -
  // not the whole conversation on every append (2026-12-12 review, P3).
  const known = lastSig ? "&known=" + encodeURIComponent(lastSig) + "&delta=1" : "";
  const had = logItems;
  try { data = await get("/api/conversation?session=" + encodeURIComponent(want) + known); }
  catch (e) { return; }
  if (typeof data.from === "number"){
    // Only onto the very items it was asked against.
    if (want !== selected || had !== logItems || data.from > had.length){ lastSig = ""; return; }
    data.items = had.slice(0, data.from).concat(data.items || []);
  }
  // A reply for a session no longer selected (a poll still in flight when a
  // tile was clicked) must not paint over the new one.
  if (want !== selected) {
    if (data.items && data.sig) rememberConv(want, data.items, data.sig);
    return;
  }
  if (data.unchanged){ logFresh = want; markAway(); maybeReviewed(); return; }
  if (data.error && !(data.items && data.items.length)){
    $("#log").innerHTML = `<div class="note">${esc(data.error)}</div>`;
    return;
  }
  if (!Array.isArray(data.items)) return;   // an answer with no conversation in it: keep what is shown
  // Only repaint when something changed, so the scroll position survives.
  const sig = data.sig || (JSON.stringify(data.items).length + ":" + data.items.length);
  rememberConv(want, data.items, sig);
  logFresh = want;
  if (!force && sig === lastSig){ markAway(); maybeReviewed(); return; }
  setLog(data.items, sig, force);
  maybeReviewed();
}

