// -- keyboard ----------------------------------------------------------------
// j/k move through the list as shown, n goes to the next session waiting for
// you, / filters; alt+1-9, alt+N and ctrl+K work from inside the prompt box too.
const typing = e => { const t = e.target;
  return !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)); };
const visibleKeys = () => [...document.querySelectorAll("#sessions .s")].map(el => el.dataset.k);

// Pure: how urgently a session wants you: 0 blocked (a permission request,
// a question, input), 1 failed, 2 finished, 3 not at all.
function wantRank(s){ return !s.attention ? 3 : s.attention_kind === "complete" ? 2 : s.attention_kind === "failure" ? 1 : 0; }
// Pure: the next session waiting for you after `current`: blocked ones
// first, then failed, then finished, the longest waiting first in each,
// wrapping round. (By age alone, 16 sessions took 6-11 presses to reach
// the one blocked on a permission request: persona runs, 2026-11-24.)
function nextWaiting(list, current){
  const w = list.filter(s => s.attention).sort((a, b) => wantRank(a) - wantRank(b) ||
    (a.attention_since || 0) - (b.attention_since || 0) || nameOf(a).localeCompare(nameOf(b)));
  if (!w.length) return null;
  const i = w.findIndex(s => key(s) === current);
  return key(w[(i + 1) % w.length]);
}

function pick(k){
  if (!k) return;
  select(k);
  const el = [...document.querySelectorAll("#sessions .s")].find(x => x.dataset.k === k);
  if (el) el.scrollIntoView({block: "nearest"});
}
function stepSession(dir){
  const ks = visibleKeys();
  if (!ks.length) return;
  const i = ks.indexOf(selected);
  pick(ks[i < 0 ? 0 : (i + dir + ks.length) % ks.length]);
}
function goWaiting(){
  const k = nextWaiting(sessions, selected);
  if (k) pick(k); else $("#say").textContent = "nothing is waiting for you";
}

// ctrl+K: jump to any session by name.
let jsel = 0;
function jumpHits(){
  const q = $("#jq").value.trim().toLowerCase();
  return sessions.filter(s => !q || [nameOf(s), s.project, s.cwd, s.window_title, s.doing, s.host]
    .some(v => String(v || "").toLowerCase().includes(q))).slice(0, 50);
}
function drawJump(){
  const hit = jumpHits();
  jsel = Math.max(0, Math.min(jsel, hit.length - 1));
  $("#jlist").innerHTML = hit.map((s, i) => {
    const [dot, label] = stateOf(s);
    return `<div class="ji${i === jsel ? " on" : ""}" data-jk="${esc(key(s))}"><span class="dot ${dot}"></span><span class="jn">${
      esc(nameOf(s))}</span><span class="jw">${esc(label)}${s.window_title ? " · " + esc(s.window_title) : ""}</span></div>`;
  }).join("") || `<div class="note">no match</div>`;
  const on = $("#jlist .ji.on");
  if (on) on.scrollIntoView({block: "nearest"});
  return hit;
}
function openJump(show){
  $("#jumpbox").hidden = !show;
  if (show){ $("#jq").value = ""; jsel = 0; drawJump(); $("#jq").focus(); }
}

// -- heavy sessions ------------------------------------------------------------
// A full context, or one behind an expired prompt cache, makes the next
// prompt expensive: a full context is said above the prompt box, a cold
// cache in a bar at the chat's bottom edge (coldHtml), neither on the tile. How large a
// context the cold cache is said for is a setting (chat.cold_cache_tokens),
// carried on the row as work.cold_tokens; 0 says it for any.
// The cache clock runs from the last main-chain reply, so a working turn
// keeps it warm with each step; it can still lapse under one long tool call
// or a foreground subagent, but then the turn's own next step pays the
// rewrite and there is no prompt to warn about - so it is said only once the
// session is not working (2026-11-21: a >1h turn showed "cache expired").
const CTX_WARN = 85;
function heavyWarnings(s, now){
  const out = [], w = s.work || {}, ctx = (s.usage || {}).context_pct;
  if (ctx != null && ctx >= CTX_WARN)
    out.push({kind: "context", short: "ctx " + Math.round(ctx) + "%",
      text: `context ${Math.round(ctx)}% full - consider /compact or a fresh session before more work`});
  const tok = w.context_tokens, working = !!RUNNING[s.status] || s.state === "working";
  if (!working && tok != null && tok >= (w.cold_tokens || 0) && w.cache_expires_at && w.cache_expires_at <= now)
    out.push({kind: "cold", short: "cold " + fmtTokens(tok),
      text: `prompt cache expired: the next prompt re-sends ${fmtTokens(tok)} tokens of context at the full cache-write price`});
  return out;
}
// A cold cache is not said above the prompt box but in its own bar at the
// chat's bottom edge, where a permission or a question shows (2026-12-03:
// it was a box in the chat with a New session button; people use /clear).
function drawHeavy(s){
  const html = (s ? heavyWarnings(s, Date.now() / 1000) : []).filter(h => h.kind !== "cold")
    .map(h => `<div>${esc(h.text)}</div>`).join("");
  if ($("#heavy").dataset.sig !== html){ $("#heavy").innerHTML = html; $("#heavy").dataset.sig = html; }
  drawCold(s);
}

// Dismissed, the bar stays away for that expiry: it is back only once the
// cache has been warmed and has gone cold again.
let coldGone = {};
const coldKey = s => key(s) + "@" + (s.work || {}).cache_expires_at;

// Pure: the cold-cache bar for row `s`, or "" while its cache is warm, it
// is small, it is not on this machine, or it was dismissed (in `gone`).
function coldHtml(s, now, gone){
  if (!s || s.remote || !heavyWarnings(s, now).some(h => h.kind === "cold")) return "";
  if ((gone || coldGone)[coldKey(s)]) return "";
  const w = s.work, cost = w.resume_cost_usd;
  return `<div class="cb" role="group" aria-label="prompt cache expired"><span><b>Prompt cache expired.</b> ` +
    `The next prompt re-sends ${esc(fmtTokens(w.context_tokens))} tokens of context` +
    (cost != null ? ` - about ${esc(fmtMoney(cost))} at the cache-write price` : " at the full cache-write price") +
    `. Carry on as usual, or send /clear to start afresh.</span>` +
    `<button class="sm ghost" data-coldact="dismiss" title="it comes back only when the cache next expires">Dismiss</button></div>`;
}
function drawCold(s){
  const bar = $("#coldbar");
  if (!bar) return;
  const html = coldHtml(s, Date.now() / 1000);
  if (bar.dataset.sig !== html){ bar.innerHTML = html; bar.dataset.sig = html; bar.hidden = !html; }
}
// -- find in the conversation ----------------------------------------------------
let finds = {q: "", filter: "", hits: [], at: -1};
const blockText = b => b.kind === "tool" ? (b.name || "") + " " + (b.summary || "") : String(b.text || "");

// Pure: the indexes of the items that match. "tool" looks only at tool calls
// and "fail" only at failed results (all of them when `q` is empty); with no
// filter every block `shown` lets through is searched, and "" finds nothing.
function findHits(items, q, filter, shown){
  q = String(q || "").toLowerCase();
  if (!q && !filter) return [];
  const out = [];
  items.forEach((it, i) => {
    if ((it.blocks || []).some(b => {
      if (shown && !shown(it, b)) return false;
      if (filter === "tool" && b.kind !== "tool") return false;
      if (filter === "fail" && !(b.kind === "result" && b.is_error)) return false;
      return !q || blockText(b).toLowerCase().includes(q);
    })) out.push(i);
  });
  return out;
}
const blockShown = (it, b) => shapeOf(it.note === SUMMARY_NOTE ? "system" : categoryOf(it, b)) !== "hidden";

function runFind(){
  finds.q = $("#cfind").value.trim();
  finds.filter = $("#cfilter").value;
  finds.hits = findHits(logItems, finds.q, finds.filter, blockShown);
  finds.at = finds.hits.length;   // the first step lands on the newest
  drawLog();
  goFind(-1);
}
function resetFind(){
  finds = {q: "", filter: "", hits: [], at: -1};
  $("#cfind").value = ""; $("#cfilter").value = ""; $("#cfcount").textContent = "";
}
function goFind(dir){
  const n = finds.hits.length;
  if (!n){ $("#cfcount").textContent = finds.q || finds.filter ? "0" : ""; return; }
  finds.at = ((finds.at + dir) % n + n) % n;
  const i = finds.hits[finds.at];
  if (i < logStart(logItems.length, logShown)){ logShown = logItems.length - i + 2; drawLog(); }
  $("#cfcount").textContent = `${finds.at + 1}/${n}`;
  markFinds();
  const el = [...document.querySelectorAll("#log .turn[data-i]")].find(t => +t.dataset.i === i);
  if (!el) return;
  const q = finds.q.toLowerCase();
  el.querySelectorAll("details.cmp:not([open]),details.tgroup:not([open])").forEach(d => {
    if (!q || d.textContent.toLowerCase().includes(q)){ d.open = true; opened.add(d.dataset.k); }
  });
  const m = el.querySelector("mark.cur") || el;
  $("#log").scrollTop = Math.max(0, logY(m) - $("#log").clientHeight / 3);
}
// Highlights every match in the drawn turns, and the current one strongest.
function markFinds(){
  const q = finds.q.toLowerCase(), cur = finds.hits[finds.at];
  document.querySelectorAll("#log .turn.found").forEach(t => {
    if (q && !t.dataset.marked){ wrapMatches(t, q); t.dataset.marked = "1"; }
    t.classList.toggle("cur-find", +t.dataset.i === cur);
  });
  document.querySelectorAll("#log mark.cur").forEach(m => m.classList.remove("cur"));
  const ct = $("#log .turn.cur-find mark");
  if (ct) ct.classList.add("cur");
}
function wrapMatches(root, q){
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT), nodes = [];
  while (walk.nextNode()) nodes.push(walk.currentNode);
  for (const n of nodes){
    const text = n.nodeValue, low = text.toLowerCase();
    if (!low.includes(q)) continue;
    const frag = document.createDocumentFragment();
    let at = 0, i;
    while ((i = low.indexOf(q, at)) >= 0){
      frag.append(text.slice(at, i));
      const m = document.createElement("mark");
      m.textContent = text.slice(i, i + q.length);
      frag.append(m);
      at = i + q.length;
    }
    frag.append(text.slice(at));
    n.replaceWith(frag);
  }
}

// -- diff rows, for line comments -------------------------------------------------
// Pure: each line of a unified diff with its class and, for lines inside a
// hunk, the file and line it is on - the new side for added and context
// lines, the old side for removed ones.
function diffRows(text){
  let file = null, oldN = 0, newN = 0, inHunk = false;
  return String(text || "").split("\n").map(l => {
    if (l.startsWith("diff --git")){
      inHunk = false;
      const m = / b\/(.*)$/.exec(l);
      file = m ? m[1] : null;
      return {cls: "f", text: l};
    }
    if (!inHunk && l.startsWith("+++ ")){ const p = l.slice(4); if (p !== "/dev/null") file = p.replace(/^b\//, ""); return {cls: "", text: l}; }
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(l);
    if (h){ oldN = +h[1]; newN = +h[2]; inHunk = true; return {cls: "hh", text: l}; }
    if (!inHunk || !file || l.startsWith("\\")) return {cls: "", text: l};
    if (l.startsWith("+")) return {cls: "a", text: l, file, line: newN++, side: "new"};
    if (l.startsWith("-")) return {cls: "r", text: l, file, line: oldN++, side: "old"};
    if (l.startsWith(" ")){ oldN++; return {cls: "", text: l, file, line: newN++, side: "new"}; }
    inHunk = false;
    return {cls: "", text: l};
  });
}

// Pure: the comments as one prompt for the session.
function reviewPrompt(list){
  return "Review comments on your uncommitted changes, left on the diff in Imperatorium's " +
    "Changes tab. Please address each one:\n\n" + list.map(c => {
      const where = c.side === "old" ? `${c.file} (removed line ${c.line})` : `${c.file}:${c.line}`;
      const code = String(c.code || "").trim();
      return `- \`${where}\`${code ? " - `" + code.slice(0, 160).replace(/`/g, "'") + "`" : ""}\n  ${
        c.text.replace(/\n/g, "\n  ")}`;
    }).join("\n");
}

// -- cost history ------------------------------------------------------------------
const niceMax = v => { const p = Math.pow(10, Math.floor(Math.log10(v)));
  return [1, 2, 2.5, 5, 10].map(m => m * p).find(m => m >= v); };
const dayLabel = s => { const [y, m, d] = s.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString([], {month: "short", day: "numeric"}); };

// Pure: daily cost as SVG bars - one series, so no legend; each bar's hover
// target is its whole column and says the day, cost and tokens.
function costChart(days){
  if (!days || !days.length) return "";
  const W = 720, H = 150, L = 44, B = 20, T = 8, n = days.length;
  const top = niceMax(Math.max(0.01, ...days.map(d => d.cost)));
  const slot = (W - L) / n, bw = Math.max(1, slot - 2);
  const y = v => T + (H - T - B) * (1 - v / top);
  const grid = [0, top / 2, top].map(v => `<line class="ax" x1="${L}" x2="${W}" y1="${y(v).toFixed(1)}" y2="${
    y(v).toFixed(1)}"${v ? ' stroke-dasharray="2 3"' : ""}/><text x="${L - 6}" y="${(y(v) + 4).toFixed(1)}" text-anchor="end">$${
    !v || v >= 10 ? Math.round(v) : v.toFixed(1)}</text>`).join("");
  const bars = days.map((d, i) => {
    const x = L + i * slot + 1, top_ = y(d.cost), h = H - B - top_, r = Math.min(4, bw / 2, h);
    const path = h > 0.5 ? `<path class="bar" d="M${x.toFixed(1)},${H - B}V${(top_ + r).toFixed(1)}Q${x.toFixed(1)},${
      top_.toFixed(1)} ${(x + r).toFixed(1)},${top_.toFixed(1)}H${(x + bw - r).toFixed(1)}Q${(x + bw).toFixed(1)},${
      top_.toFixed(1)} ${(x + bw).toFixed(1)},${(top_ + r).toFixed(1)}V${H - B}Z"/>` : "";
    return `<g><title>${esc(dayLabel(d.date) + " · " + fmtMoney(d.cost) + " · " + fmtTokens(d.tokens) + " tokens")}</title><rect class="hit" x="${
      (L + i * slot).toFixed(1)}" y="${T}" width="${slot.toFixed(1)}" height="${H - T - B}"/>${path}</g>`;
  }).join("");
  // The end labels align to the chart's edges so neither is cut off.
  const xl = [...new Set([0, Math.floor((n - 1) / 2), n - 1])].map(i => {
    const [x, anchor] = i === 0 ? [L, "start"] : i === n - 1 ? [W, "end"] : [L + i * slot + slot / 2, "middle"];
    return `<text x="${x.toFixed(1)}" y="${H - 5}" text-anchor="${anchor}">${esc(dayLabel(days[i].date))}</text>`;
  }).join("");
  return `<svg class="chart" viewBox="0 0 ${W} ${H}" role="img" aria-label="estimated cost per day">${grid}${bars}${xl}</svg>`;
}

async function loadCosts(){
  $("#costs").innerHTML = `<div class="note">reading transcripts…</div>`;
  let d;
  try { d = await get("/api/costs?days=" + ($("#cdays").value || 30)); } catch (e) { return; }
  if (!d.ok){ $("#costs").innerHTML = `<div class="note">${esc(d.error || "unavailable")}</div>`; return; }
  const row = (name, x, extra) => `<tr><td>${esc(name)}</td>${extra || ""}<td class="n">${fmtTokens(x.tokens)}</td><td class="n">${fmtMoney(x.cost)}</td></tr>`;
  $("#costs").innerHTML = `<div class="kv">${fmtMoney(d.total)} over ${d.window_days} days · ${fmtTokens(d.total_tokens)} tokens${
      d.complete ? "" : " · still reading older transcripts - reopen for the rest"}</div>
    ${costChart(d.days)}
    <table class="t"><tr><th>project</th><th>sessions</th><th>tokens</th><th>est. cost</th></tr>${
      d.projects.map(p => row(p.project, p, `<td class="n">${p.sessions}</td>`)).join("")}</table>
    <table class="t"><tr><th>model</th><th>tokens</th><th>est. cost</th></tr>${d.models.map(m => row(m.model, m)).join("")}</table>
    <small>What these tokens would cost at API list prices, from the transcripts (subagents included) - an estimate, and
      notional on a subscription. A live session's cost in its status panel is Claude Code's own figure.${
      d.unpriced_tokens ? " " + fmtTokens(d.unpriced_tokens) + " tokens from models not in the price table are left out." : ""}</small>`;
}

