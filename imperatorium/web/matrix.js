

// Tiles are 1 wide by 1.5 high: a chat reads down, so a tile is a column.
const RATIO = 1.5, GAP = 8, EDGE = 10;

// The grid with the biggest tiles that fit: every column count is tried, each
// with as many rows as it needs, and the tile is as large as the tighter of
// width and height allows at that ratio. On a tie the grid with fewer empty
// cells wins. Empty cells only ever fall at the end of the last row, since a
// grid of `cols` columns never needs more than `cols - 1` of them.
function layout(n, W, H, gap = GAP, ratio = RATIO){
  n = Math.max(1, n);
  let best = null;
  for (let cols = 1; cols <= n; cols++){
    const rows = Math.ceil(n / cols);
    const w = Math.min((W - gap * (cols - 1)) / cols, (H - gap * (rows - 1)) / rows / ratio);
    if (!(w > 0)) continue;
    const spare = rows * cols - n;
    if (!best || w > best.w + 0.5 || (w > best.w - 0.5 && spare < best.spare))
      best = {cols, rows, w, h: w * ratio, spare};
  }
  return best || {cols: 1, rows: 1, w: 0, h: 0, spare: 0};
}

// What a working session with no step in flight is waiting on: the same
// counts as the main window's tile (subagents / background shells / monitors
// / shell processes), in words. "" when it is not working or has none, so a
// session waiting on a long build is not mistaken for one stuck.
const WORK = [["agents", "subagent"], ["shells", "background shell"],
              ["monitors", "monitor"], ["processes", "process"]];
function waitingOn(t){
  const dot = stateOf(t)[0];
  if (t.current || (dot !== "d-busy" && dot !== "d-idle")) return "";
  const w = t.work || {};
  return WORK.filter(([k]) => w[k] > 0)
    .map(([k, word]) => `${w[k]} ${word}${w[k] === 1 ? "" : word.endsWith("s") ? "es" : "s"}`).join(" · ");
}

// In a turn with nothing in flight and nothing it started to wait on: Claude
// is writing, or between one step and the next. Without a line for it the
// tile showed no sign of work at all. Not for a session idle between turns
// with a background task: that one is waiting, and says so.
function agentWorking(t){
  return !t.current && stateOf(t)[0] === "d-busy" && (!!RUNNING[t.status] || t.state === "working");
}

// Claude's replies, a rule between turns, and under them the step in flight.
function tileBody(t){
  let html = "", turn = null;
  for (const r of t.replies || []){
    const rule = turn !== null && r.turn !== turn;
    turn = r.turn;
    html += `<div class="rp${rule ? " newturn" : ""}">${renderText(r.text)}</div>`;
  }
  if (!html && !t.current)
    html = `<div class="none">${esc(t.error || "no replies yet")}</div>`;
  const c = t.current;
  if (c && c.kind === "tool")
    html += `<div class="cur" title="${esc(c.name + " " + (c.summary || ""))}"><span class="spin"></span>` +
      `<b>${esc(c.name)}</b><span class="what">${esc(c.summary || "")}</span>` +
      (c.more ? `<span class="more" title="more calls running">+${c.more}</span>` : "") + `</div>`;
  else if (c && c.kind === "thinking")
    html += `<div class="cur thought"><span class="spin"></span><span class="what">thinking${
      c.text ? " · " + esc(c.text) : ""}</span></div>`;
  const wait = waitingOn(t);
  if (wait)
    html += `<div class="cur wait" title="working, waiting on what it started"><span class="spin"></span>` +
      `<span class="what">waiting on ${esc(wait)}</span></div>`;
  else if (agentWorking(t))
    html += `<div class="cur wait" title="in a turn - writing or about to call a tool"><span class="spin"></span>` +
      `<span class="what">Agent working</span></div>`;
  return html;
}

function tileHead(t){
  const [dot, label] = stateOf(t);
  const meta = [fmtMoney(t.cost_usd),
    typeof t.context_pct === "number" ? Math.round(t.context_pct) + "%" : ""].filter(Boolean).join(" · ");
  // The dispatcher names the project (a worktree's is its repository's).
  const where = t.project || folder(t.cwd, "");
  return `<span class="dot ${dot}" title="${esc(label)}"></span>` +
    `<span class="nm" title="${esc(t.name || "")}${where ? " - " + esc(where) : ""}">${
      esc(t.name || t.sessionId || "")}</span>` +
    (meta ? `<span class="meta" title="the whole session's estimated cost · context used">${meta}</span>` : "");
}

function statusTile(sp){
  sp = sp || {tokens: {}, each: [], limits: {}};
  const tk = sp.tokens || {};
  // The sidebar's meters and model mix, open, at the top.
  const meters = meterHtml({limits: sp.limits, plan: sp.plan, providers: sp.providers, unseen: sp.unseen,
                            spend: sp.global ? {global: sp.global, current: {models: sp.models}} : null},
                           {lines: false});
  const rows = (sp.each || []).map(e => `<tr><td>${esc(e.name || "")}</td>` +
    `<td class="n">${fmtTokens(e.tokens)}</td><td class="n">${fmtMoney(e.cost_usd) || "-"}</td></tr>`).join("");
  const n = sp.sessions || 0;
  // Global: this machine's sends in the account's windows, open or not.
  const wins = ((sp.global || {}).windows || []).map(w => `<tr title="${esc(windowTitle(w) + "\n" + spendDetail(w))}">` +
    `<td>${esc(SPAN_TITLES[w.name] || w.name)}</td><td class="n">${fmtTokens(w.total_tokens)}</td>` +
    `<td class="n">${fmtMoney(w.cost_usd || 0)}</td></tr>`).join("");
  return `${meters ? `<div class="meters top">${meters}</div>` : ""}
    <h2>Current sessions</h2>
    <div class="big">${fmtMoney(sp.cost_usd || 0)}</div>
    <div class="sub">${n} open session${n === 1 ? "" : "s"}, each over its whole life${
      sp.costed < n ? ` · cost known for ${sp.costed}` : ""}${sp.complete === false ? " · counting…" : ""}</div>
    <div class="big tok">${fmtTokens(sp.total_tokens)} tokens</div>
    <div class="sub">in ${fmtTokens(tk.input)} · out ${fmtTokens(tk.output)} · cache read ${
      fmtTokens(tk.cache_read)} · cache write ${fmtTokens(tk.cache_write)}</div>
    ${wins ? `<div class="sec" title="${esc(SPEND_NOTE)}"><h2>Global</h2><table>${wins}</table></div>` : ""}
    ${rows ? `<div class="sec"><h2>By session</h2><table>${rows}</table></div>` : ""}`;
}

// -- the matrix, wherever it shows ------------------------------------------------
// Where the chat goes in the main window (views.js), or popped out in a
// window of its own (/matrix, matrixpage.js): the grid fills #mx either way.
// The page that shows it sets what a double click on a tile does
// (matrixHost.open) and what a reconnected stream does (matrixHost.reopened).
const matrixHost = {open: sid => {}, reopened: () => {}};
let mxData = {tiles: [], spend: null};

// Tiles are kept between polls and only refilled when what they show changes,
// so a tile someone has scrolled up in stays where they put it.
function drawMatrix(){
  const grid = $("#grid"), box = $("#mx");
  // Hidden (the main window showing something else): nothing to fit.
  if (!box.clientWidth || !box.clientHeight) return;
  const W = box.clientWidth - 2 * EDGE, H = box.clientHeight - 2 * EDGE;
  const tiles = mxData.tiles || [];
  // With the status tile always shown, it is laid out as one more tile.
  const always = mxData.status_always !== false;
  // The ratio picks the grid; then the tiles grow to fill the window, giving
  // up the ratio rather than leaving bands of empty space around it.
  const L = layout(tiles.length + (always ? 1 : 0), W, H);
  const cw = Math.max(0, (W - GAP * (L.cols - 1)) / L.cols);
  const rh = Math.max(0, (H - GAP * (L.rows - 1)) / L.rows);
  Object.assign(grid.style, {
    gridTemplateColumns: `repeat(${L.cols}, ${cw}px)`, gridAutoRows: `${rh}px`, gap: GAP + "px",
    left: EDGE + "px", top: EDGE + "px"});

  const keep = new Map([...grid.querySelectorAll(".tile[data-k]")].map(el => [el.dataset.k, el]));
  const order = [];
  for (const t of tiles){
    const k = t.key || t.sessionId;
    let el = keep.get(k);
    keep.delete(k);
    if (!el){
      el = document.createElement("div");
      el.className = "tile";
      el.dataset.k = k;
      el.dataset.sid = t.sessionId || k;
      el.title = "double-click to show this session's conversation in the main window";
      el.innerHTML = `<div class="th"></div><div class="why" hidden></div><div class="tb"></div>`;
    }
    const [dot, label] = stateOf(t);
    el.classList.toggle("attn", dot === "d-attn");
    el.classList.toggle("fail", dot === "d-fail");
    el.classList.toggle("comp", dot === "d-comp");
    el.classList.toggle("busy", dot === "d-busy");
    el.classList.toggle("tasks", dot === "d-idle");
    const head = tileHead(t);
    if (el.dataset.head !== head){ el.querySelector(".th").innerHTML = head; el.dataset.head = head; }
    const why = el.querySelector(".why");
    why.hidden = !t.attention;
    why.textContent = t.attention ? label : "";
    const body = tileBody(t), tb = el.querySelector(".tb");
    if (el.dataset.body !== body){ tb.innerHTML = body; el.dataset.body = body; }
    // At its end (as it starts), a tile follows new replies; scrolled back
    // with the wheel, it stays where it was put.
    if (!tb.dataset.away) tb.scrollTop = tb.scrollHeight;
    order.push(el);
  }
  keep.forEach(el => el.remove());

  // The empty cells at the end become one status tile; none when the grid is
  // full, unless it is always shown, when it has its own cell as well. With
  // no sessions at all, the status tile is the whole matrix.
  const span = !tiles.length ? 1 : L.spare + (always ? 1 : 0);
  let st = grid.querySelector(".tile.stat");
  if (span){
    if (!st){ st = document.createElement("div"); st.className = "tile stat"; }
    st.style.gridColumn = `span ${span}`;
    const html = statusTile(mxData.spend);
    if (st.dataset.sig !== html){ st.innerHTML = html; st.dataset.sig = html; }
    order.push(st);
  } else if (st) st.remove();
  order.forEach((el, i) => { if (grid.children[i] !== el) grid.insertBefore(el, grid.children[i] || null); });
  // Laid out now: a tile that follows goes to its (new) end.
  grid.querySelectorAll(".tb:not([data-away])").forEach(tb => tb.scrollTop = tb.scrollHeight);
}

// Pure: whether a scroller is at its end (within a few pixels).
function atEnd(top, height, view){ return height - top - view < 6; }

// The wheel scrolls a tile; one scrolled back from its end is marked, so a
// redraw leaves it there, and is followed again once scrolled to the end.
$("#grid").addEventListener("scroll", e => {
  const tb = e.target;
  if (!tb.classList || !tb.classList.contains("tb")) return;
  if (atEnd(tb.scrollTop, tb.scrollHeight, tb.clientHeight)) delete tb.dataset.away;
  else tb.dataset.away = "1";
}, true);

// How the matrix learns what is new. The native dispatcher pushes the whole
// matrix down /api/stream?matrix=1 whenever it changes (an `event: matrix`);
// until one arrives, and whenever the stream is down, the page asks every
// 1.5 s. Nothing runs while the matrix is not showing (matrixShow) or the
// page is hidden; showing it again catches up at once.
let mxOn = false, mxPushed = false, mxPolling = false, mxPollTimer = 0, mxES = null, mxNoPush = false;
async function pollMatrix(){
  if (mxPolling) return;
  mxPolling = true;
  clearTimeout(mxPollTimer);
  if (mxOn && !mxPushed && !document.hidden) {
    try {
      mxData = await get("/api/matrix");
      $("#gone").hidden = true;
      drawMatrix();
    } catch (e) { $("#gone").hidden = false; }
  }
  mxPolling = false;
  if (mxOn && !mxPushed && !document.hidden) mxPollTimer = setTimeout(pollMatrix, 1500);
}
function openMatrixStream(){
  if (!mxOn || !("EventSource" in window) || mxES || mxNoPush) return;
  const mine = mxES = new EventSource("/api/stream?matrix=1");
  // The first push comes at once; a dispatcher with none has no use for it.
  setTimeout(() => { if (!mxPushed && mxES === mine) { mine.close(); mxES = null; mxNoPush = true; } }, 8000);
  mine.addEventListener("matrix", e => {
    let d;
    try { d = JSON.parse(e.data); } catch (x) { return; }
    if (mxES !== mine) return;
    mxPushed = true;
    clearTimeout(mxPollTimer);
    mxData = d;
    $("#gone").hidden = true;
    drawMatrix();
  });
  mine.onopen = () => matrixHost.reopened();
  mine.onerror = () => { if (mxPushed && mxES === mine) { mxPushed = false; pollMatrix(); } };
}
function closeMatrixStream(){
  if (mxES) { mxES.close(); mxES = null; }
  mxPushed = false;
  clearTimeout(mxPollTimer);
}
// The matrix shown (kept up to date) or not.
function matrixShow(on){
  mxOn = !!on;
  if (!mxOn) return closeMatrixStream();
  drawMatrix();
  openMatrixStream();
  pollMatrix();
}
document.addEventListener("visibilitychange", () => {
  if (document.hidden) closeMatrixStream();
  else if (mxOn) { openMatrixStream(); pollMatrix(); }
});

$("#grid").addEventListener("dblclick", e => {
  const el = e.target.closest(".tile[data-k]");
  if (!el) return;
  getSelection().removeAllRanges();
  matrixHost.open(el.dataset.sid);
});

// The grid follows the box it fills: the window's size, and in the main
// window the sidebar's width too.
if ("ResizeObserver" in window) new ResizeObserver(() => { if (mxOn) drawMatrix(); }).observe($("#mx"));
else addEventListener("resize", () => { if (mxOn) drawMatrix(); });
