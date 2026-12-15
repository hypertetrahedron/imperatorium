
let sessions = [], selected = null, lastSig = "", busy = false;
// Sessions whose ✕ was clicked and the dispatcher has not answered yet, and
// ones just closed: {key: when}, kept off the list for a moment so a list
// fetched before the close cannot put the tile back (2026-11-23).
const closing = new Set(), closedAt = new Map();
// Why the ✕ could not close a session (2026-12-08): said on its tile, with
// Remove anyway, until it closes or goes.
const closeFailed = new Map();

// Pure: HTML with what each age span says taken out, for comparing.
const sansAges = html => html.replace(/(<span class="age" data-since="[^"]*">)[^<]*/g, "$1");
// Each age span in `root` says its age now.
function tickAges(root){
  for (const el of root.querySelectorAll(".age[data-since]")) setText(el, age(+el.dataset.since));
}

// How long ago `t` (epoch seconds) was: the Duration formatter's tile form.
function age(t){
  return t ? fmtDuration(Date.now() / 1000 - t, {style: "age"}) : "";
}

// -- sidebar preferences -------------------------------------------------
// Kept by the dispatcher, not the browser, so a tablet sees the same pins.
let prefs = {pinned: [], archived: [], group: "state"};
let showArchived = false;

async function savePrefs(change){
  Object.assign(prefs, change);
  try { const r = await post("/api/prefs", change); if (r.prefs) Object.assign(prefs, r.prefs); }
  catch (e) {}
  drawSessions();
}
function toggleIn(list, k){
  const l = (prefs[list] || []).slice();
  const i = l.indexOf(k);
  if (i >= 0) l.splice(i, 1); else l.push(k);
  return l;
}

// Pure: a worktree under a checkout's .claude/worktrees (where new sessions
// and Claude Code put theirs): {main, name}, else null.
const managedWorktree = cwd => {
  const m = String(cwd || "").replace(/\\/g, "/").replace(/\/+$/, "").match(/^(.+)\/\.claude\/worktrees\/([^/]+)$/);
  return m ? {main: m[1], name: m[2]} : null;
};
// Pure: a folder as History shows it - a worktree under its project's name.
const placeName = cwd => { const w = managedWorktree(cwd); return w ? folder(w.main) + " · worktree " + w.name : folder(cwd); };
// Pure: the same folder, whatever the slashes and case (normDir, in
// shared.js).
const sameDir = (a, b) => !!a && !!b && normDir(a) === normDir(b);

// The project a session belongs to - for a worktree, the repository it was
// made from, not the worktree's folder.
const projectOf = s => (s.project || folder(s.cwd)) + (s.host ? " @ " + s.host : "");

const HERE_GROUP = "this machine";
function groupOf(s){
  if (prefs.group === "folder") return projectOf(s);
  if (prefs.group === "host") return s.host || HERE_GROUP;
  // The group is stateOf's answer, not a second reading of the row: a host
  // that stopped answering is quiet here as it is on its tile.
  if (prefs.group === "state") return STATE_GROUP[stateOf(s)[0]] || "quiet";
  return "";
}
const STATE_ORDER = ["needs you", "complete", "working", "waiting on tasks", "quiet"];
const STATE_GROUP = {"d-attn": "needs you", "d-fail": "needs you", "d-comp": "complete",
                     "d-busy": "working", "d-idle": "waiting on tasks"};

// A merged or closed PR is history (`ended`, dimmed): gh still answers with
// it for the branch, but whatever was committed there after it is in no PR
// (2026-12-07), so its tip says so rather than giving its checks.
function prBadge(pr){
  if (!pr) return "";
  const ended = pr.state === "merged" || pr.state === "closed";
  const cls = pr.state === "merged" ? "merged ended" : pr.state === "closed" ? "ended" : pr.checks;
  const mark = ended ? "" : {passing:"✓", failing:"✗", pending:"…"}[pr.checks] || "";
  const what = pr.state === "open" ? (pr.draft ? "draft" : "") : pr.state;
  const tip = ended ? " · " + esc(pr.state) + " - anything committed to this branch since is in no PR"
    : (pr.review ? " · review: " + esc(pr.review) : "") + " · checks: " + esc(pr.checks);
  return `<span class="badge pr ${esc(cls)}" data-url="${esc(pr.url)}"
    title="${esc(pr.title)}${tip}">#${esc(pr.number)}${mark ? " " + mark : ""}${
    what ? " " + esc(what) : ""}</span>`;
}

// Marks a session hosted by the Claude desktop app: it lives in that app's
// window, so someone scanning terminals for it would never find it.
const IDE_ICON = `<svg class="app" viewBox="0 0 13 11" aria-label="VS Code"><title>in VS Code</title><path d="M4 2.5 1 5.5l3 3M9 2.5l3 3-3 3M7.5 1.5l-2 8" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
const APP_ICON = `<svg class="app" viewBox="0 0 13 11" aria-label="Claude desktop app"><title>in the Claude desktop app</title><rect x=".5" y=".5" width="12" height="10" rx="1.5" fill="none" stroke="currentColor"/><path d="M.5 3.5h12" stroke="currentColor"/></svg>`;
// Marks a session working in a worktree rather than the main checkout.
const WT_ICON = `<svg class="app" viewBox="0 0 11 13" aria-label="worktree"><title>in a worktree</title><circle cx="3" cy="2.5" r="1.6" fill="none" stroke="currentColor"/><circle cx="3" cy="10.5" r="1.6" fill="none" stroke="currentColor"/><circle cx="8.5" cy="4.5" r="1.6" fill="none" stroke="currentColor"/><path d="M3 4.1v4.8M8.5 6.1c0 2.2-5.5 1.4-5.5 2.8" fill="none" stroke="currentColor"/></svg>`;

// Pure: the prompt cache's countdown for a tile, "cache 4m" until it
// expires. A closed tile shows it only in the last CACHE_SOON seconds, when
// it is worth acting on; `all` (the open tile) shows it whenever it is warm.
// Nothing once it has expired: the chat's cold-cache button says that.
// A session that scheduled its own next turn (ScheduleWakeup, CronCreate)
// says when, on every tile: it is idle but not waiting for you.
const CACHE_SOON = 600;
function workParts(w, now, all){
  if (!w) return [];
  const out = [];
  const wake = w.alive && w.wakes_at ? w.wakes_at - now : 0;
  if (wake > 0) out.push({text: "wakes " + fmtDuration(wake), cls: "wake",
    title: `it scheduled its own next turn, in ${fmtDuration(wake)} (${w.wakeups || 1} pending)`});
  const left = w.cache_expires_at ? w.cache_expires_at - now : 0;
  // `fill`: what is left of the cache's lifetime (work.cache_ttl), drawn as
  // a bar draining under the minutes (2026-11-21, from the survey).
  const fill = w.cache_ttl > 0 ? Math.max(0, Math.min(1, left / w.cache_ttl)) : null;
  // "cache 4m", not a bare "-4" no one could read (persona runs, 2026-11-24).
  if (left > 0 && (all || left <= CACHE_SOON)) out.push({text: "cache " + Math.ceil(left / 60) + "m", cls: "cache", fill,
    title: `prompt cache expires in ${Math.ceil(left / 60)} min; a prompt after that re-sends the whole context`});
  return out;
}
// `skip`: a part's cls left out ("cache" on the open tile, whose countdown is
// the status bar's).
const workHtml = (w, now, cls, all, skip) => workParts(w, now, all).filter(p => p.cls !== skip).map(p =>
  `<span class="${cls} ${p.cls}${p.fill != null ? " drain" : ""}"${
    p.fill != null ? ` style="--fill:${Math.round(p.fill * 100)}%"` : ""} title="${esc(p.title)}">${esc(p.text)}</span>`).join("");

// How long a session has been idle: whole minutes and up ("<1m", "4m",
// "2h 5m"); seconds are more resolution than a wait needs.
const idleSpan = sec => sec < 60 ? "<1m" : fmtDuration(Math.floor(sec / 60) * 60);

// Pure: how long session `s` has been in its state, as the status bar says
// it: "idle 12m" since its last turn ended, else "working 3m" or "active
// 3m"; null when nothing says.
function idleTime(s, now){
  const idle = s.status === "idle" && s.status_changed_at;
  if (idle) return {text: "idle " + idleSpan(now - idle), title: "idle since its last turn ended"};
  const at = s.status_changed_at || s.last_event_at;
  return at ? {text: (stateOf(s)[0] === "d-busy" ? "working " : "active ") + fmtDuration(now - at),
    title: "in this state since"} : null;
}

// Pure: what the open tile adds under its first two lines: what it still
// has running while its process lives. Its idle time, context and cost
// moved to the status bar by the prompt box (2026-12-07, user request).
function tileDetails(s, now){
  const out = [], w = s.work || {};
  if (w.alive){
    const n = (w.agents || 0) + (w.processes || 0);
    if (n) out.push({text: n + " running", cls: "busy",
      title: `${w.agents || 0} subagents, ${w.processes || 0} shell processes ` +
        `(${w.shells || 0} background shells and ${w.monitors || 0} monitors among them)`});
  }
  return out;
}

// Pure: the closed tile's right-hand signals, each only while it is out of
// the ordinary and always in this order, so the eye learns where to look.
// How long it has waited is the open tile's "idle" figure, not said here.
const CTX_HI = 80;
function tileSignals(s, now, open){
  const u = s.usage || {}, out = [];
  if (isUnread(s)) out.push(`<span class="badge new" title="finished a turn since you last looked at it">new</span>`);
  // The open tile's cache countdown moved to the status bar (2026-12-07,
  // user request); a closed tile still warns in its last CACHE_SOON seconds,
  // since the status bar speaks only for the selected session.
  out.push(workHtml(s.work, now, "badge work", false, open ? "cache" : null));
  // No cold-cache badge: the chat says that, with the way out (2026-11-14).
  if (!open && u.context_pct >= CTX_HI)
    out.push(`<span class="badge ctx-hi" title="context used">ctx ${Math.round(u.context_pct)}%</span>`);
  // Queued here, and handed to the session's mod but not yet started.
  const waiting = (s.queued || 0) + (s.mod_pending || 0);
  if (waiting) out.push(`<span class="badge q" title="prompts queued">${waiting} queued</span>`);
  if (!open && s.pr && s.pr.checks === "failing" && s.pr.state === "open") out.push(prBadge(s.pr));
  return out.join("");
}

// A closed tile is two lines however little it knows: its dot, name and why
// it is in its state (only when the dot does not already say it), its
// signals on the right; then its window title, or what it is doing, or its
// folder. Open - the selected tile, and whichever one the pointer is over
// (CSS) - the reason moves to a line of its own, the window title and what
// it is doing get a line each, and tileDetails with its pin and close
// follows. Every line is drawn; CSS shows the open ones. The signals are
// the open tile's for the selected one only.
// `short` is for a tile under its project's node, where the project's name
// would only be said twice; the chat header still carries the full name.
// `depth` nests a fork under the session it was forked from (forkOrder).
function tile(s, short, depth){
  // A session still starting (provisional) or being closed says so.
  const [dot, label] = s.provisional ? (s.terminal_wait ? ["d-attn", "waiting at its terminal?"] : ["d-busy", "starting…"])
    : closing.has(key(s)) ? ["d-busy", "closing…"] : stateOf(s);
  const fd = Math.min(depth || 0, 4);
  const now = Date.now() / 1000, open = key(s) === selected && view === "session";
  const mark = s.attention ? (s.attention_kind === "failure" ? " fail"
    : s.attention_kind === "complete" ? " comp" : " attn") : "";
  const pinned = (prefs.pinned || []).includes(pkey(s));
  const archived = (prefs.archived || []).includes(pkey(s));
  const plain = dot === "d-ready" || label === "working";
  // The doing line is extra ("x", open only) when a window title is there
  // to be the closed tile's second line.
  const title = s.window_title ? `<div class="w" title="window title">${esc(s.window_title)}</div>` : "";
  // The age is its own span, counted on by a timer: the list is not rebuilt
  // each tick just because seconds passed (2026-12-12 review, P7).
  const doing = s.doing ? `<div class="d${title ? " x" : ""}" title="${esc(s.doing)}">${esc(s.doing)}${
      s.doing_since ? ` · <span class="age" data-since="${+s.doing_since || 0}">${age(s.doing_since)}</span>` : ""}</div>` : "";
  const lines = closeFailedHtml(s, closeFailed.get(key(s))) + termWaitHtml(s) + (s.unreachable ? unreachableHtml(s, now)
    : title + doing || `<div class="w" title="${esc(s.cwd || "")}">${esc(s.cwd || "")}</div>`);
  // ✕ closes a session with a process; with none (a finished background job,
  // a crashed session's leftover file) it takes the tile off the list. Any
  // tile, not only archived ones: a finished job that is not archived used to
  // have no way off the list at all.
  // A job still working but not yet matched to its process gets neither.
  // Since 2026-11-23 either way the tile goes; History still resumes it.
  // A host's session gets only the dismiss, once nothing of it runs there
  // (stopped, done or failed, no process): closing one is not supported.
  const remoteOff = s.remote && !s.pid && ["stopped", "done", "failed"].includes(s.state);
  // A host that stopped answering cannot be asked to stop its session, and
  // its tile would stay for good: ✕ removes it anyway (2026-12-08).
  const x = s.remote && s.unreachable && !s.provisional && !closing.has(key(s))
      ? `<span data-force="${esc(key(s))}" title="remove its tile: ${esc(s.host || "its host")} is not answering, so whatever runs there is left alone">✕</span>`
    : (s.remote && !remoteOff) || s.provisional || closing.has(key(s)) ? ""
    : s.pid ? `<span data-close="${esc(key(s))}" title="end this session and remove its tile (it can be resumed from History)">✕</span>`
    : s.state === "working" || RUNNING[s.status] ? ""
    : `<span data-dismiss="${esc(key(s))}" title="remove its tile (it can be resumed from History)">✕</span>`;
  // ↺ on a reviewed session puts it back to waiting for you (2026-11-30):
  // looked at, but there is no time for it now.
  const unrev = s.reviewed ? `<span data-unreview="${esc(key(s))}" title="mark not reviewed: back to ${
      s.attention_kind === "complete" ? "complete" : "waiting for you"}, so it reminds you to come back to it">↺</span>` : "";
  const acts = `${unrev}<span data-pin="${esc(pkey(s))}" title="${pinned?"unpin":"pin to top"}">${
      pinned ? "★" : "☆"}</span>${archived ? `<span data-arch="${esc(pkey(s))}" title="unarchive">↩</span>` : ""}${x}`;
  const details = `<div class="m"><span class="det">${tileDetails(s, now).map(p =>
    `<span class="${p.cls || ""}" title="${esc(p.title)}">${esc(p.text)}</span>`).join(" · ")}</span></div>`;
  // The badges sit beside the name, not inside its ellipsis: there a badge
  // that did not fit was hidden whole and left its width blank (2026-12-13,
  // user report: "imp-net-probe2…", a gap, then "f…"). A short badge stays
  // whole; a long one ("cut") may shorten to a few letters and "…".
  const hb = (cls, tip, text) => `<span class="hb${cls}${text.length > 5 ? " cut" : ""}" title="${esc(tip)}">${esc(text)}</span>`;
  const badges =
      // Every remote tile names its machine: the same checkout on five
      // hosts made five tiles alike (persona runs, 2026-11-24).
      (s.host && prefs.group !== "host" ? hb("", "on " + s.host, s.host) : "") +
      (s.elevated ? `<span class="hb adm" title="${esc(ADMIN_TIP)}">admin</span>` : "") +
      (s.provider ? hb(" prov", providerTip(s), s.provider_label || s.provider) : "") +
      (pinned ? `<span class="pin">★</span>` : "");
  return `<div class="s${open ? " on" : ""}${mark}${isUnread(s) ? " unread" : ""}${fd ? " fk" : ""}${
      asking(s) ? " asking" : ""}"${
      fd ? ` style="--fd:${fd}"` : ""} data-k="${esc(key(s))}">
    <div class="t1"><span class="dot ${dot}" title="${esc(label)}"></span><span class="n" title="${esc(nameOf(s))}">${
      forkMark(s, sessions)}${s.desktop_app ? APP_ICON : s.ide === "vscode" ? IDE_ICON : ""}${s.worktree ? WT_ICON : ""}${esc(short && s.short_name || nameOf(s))}</span>${
      badges}${
      // The reason whole, in the room left over, or not at all (CSS).
      plain ? "" : `<span class="why" title="${esc(label)}"><span>${esc(label)}</span></span>`}<span class="sig">${
      tileSignals(s, now, open)}</span>${
      // Pin and close sit in the open tile's top right corner (2026-11-16);
      // a closed tile has none.
      open && !s.provisional ? `<span class="acts">${acts}</span>` : ""}</div><div class="stl st-${dot}" title="${esc(label)}">${
      esc(label)}</div>${lines}${details}${open && !s.provisional ? `<div class="tk"></div><div class="wt"></div><div class="sc"></div>` : ""}
  </div>`;
}

// Pure: the tile's line after a ✕ that could not close it: why, and Remove
// anyway (2026-12-08, user report: a tile that would not close had no way
// off the list, and the reason showed only under the prompt box).
function closeFailedHtml(s, why){
  if (!why || !(s.pid || s.remote)) return "";
  return `<div class="w unr cf" title="${esc(why)}">Could not close: ${esc(why)}<button class="tiny" data-force="${
    esc(key(s))}" title="take the tile off the list; nothing is ended">Remove anyway</button></div>`;
}

// Pure: the tile's line for a session that started but has not reported in
// (terminal_wait, 2026-12-08): Claude Code is most likely asking something
// in its terminal (trust, MCP servers, the resume choice...), which the
// window cannot see. Show terminal raises it.
function termWaitHtml(s){
  const w = s.terminal_wait;
  if (!w) return "";
  const hints = (w.hints || []).map(h => h.text);
  const tip = (hints.length ? hints.join("\n") : "It started but has not reported in: Claude Code is probably asking " +
    "something in its terminal (a trust question, MCP servers, how to resume).") + "\nAnswer it there; the window cannot.";
  const what = hints.length && TERM_WHAT[w.hints[0].kind];
  // One still starting is not listed yet, so there is no process to raise:
  // its tab is the newest in Windows Terminal.
  return `<div class="w unr tw" title="${esc(tip)}">${what ? "Probably " + esc(what) : "No word from it since it started"}` +
    (s.provisional ? " - answer it in its new terminal tab"
      : `<button class="tiny" data-termfocus="${esc(key(s))}" title="bring its terminal to the front to answer">Show terminal</button>`) + `</div>`;
}
// What the first hint is about, said short on the tile.
const TERM_WHAT = {trust: "asking whether to trust this folder", mcp: "asking about new MCP servers",
  imports: "asking about CLAUDE.md imports", bypass: "showing the bypass permissions warning", auto: "asking to confirm auto mode"};

// Whether the Decision Bar is showing a question or permission request from
// `s` (2026-11-30, user request): the bar sits under whichever chat is open,
// so the tile that asked is marked, or a request from another session reads
// as this one's.
function asking(s){
  return pendingNow.some(p => p.session_id && (p.session_id === key(s) || p.session_id === s.sessionId));
}

// Pure: a session whose host stopped answering: why, when it is tried
// again, and Retry now (which polls every host at once).
function unreachableHtml(s, now){
  const next = s.next_try ? Math.max(0, Math.round(s.next_try - now)) : 0;
  const why = (s.unreachable_error || "").trim();
  return `<div class="w unr" title="${esc(why)}">${esc(s.host || "its host")} is not answering${
    next ? " · next try in " + fmtDuration(next) : " · trying now"}<button class="tiny" data-retry title="poll every remote machine now">Retry now</button></div>`;
}

// Tiles for one group, with a project's sessions gathered under a node named
// for the project whenever it has more than one. The node carries one dot per
// session, so how many there are and what each is doing still shows when it
// is folded. A click on the node hides or shows all of it; a double click
// hides or shows only the sessions waiting for you, leaving the rest.
// archive does. Grouped by folder, the whole list is that tree: every
// project gets a node, one session or several, in place of a group header.
// Pure: `list` with each fork moved to just under the session it was forked
// from (work.forked_from, read off the transcript), as [session, depth].
// Sessions whose parent is not in `list` keep their place at depth 0; a
// parent's forks keep the order they had. A loop cannot nest anything.
function forkOrder(list){
  const here = new Set(list.map(key)), kids = new Map();
  const parentOf = s => { const p = parentKey(s); return p && p !== key(s) && here.has(p) ? p : null; };
  for (const s of list){
    const p = parentOf(s);
    if (p){ if (!kids.has(p)) kids.set(p, []); kids.get(p).push(s); }
  }
  const out = [], put = new Set();
  const walk = (s, d) => {
    if (put.has(s)) return;
    put.add(s); out.push([s, d]);
    for (const k of kids.get(key(s)) || []) walk(k, d + 1);
  };
  for (const s of list) if (!parentOf(s)) walk(s, 0);
  for (const s of list) walk(s, 0);  // only a loop is left
  return out;
}
// -- a Helper's answer in the chat -------------------------------------------
// A Helper's answer is delivered into the session that asked as a prompt
// whose first line is "[Imperatorium Helper ID · MODEL · STATE · $COST ·
// TITLE]" (helpers.rs answer_note). It is drawn as a Helper Block: that line
// as its header, the answer folded beneath it (2026-12-04).
// Pure: the header's parts, or null for any other turn.
function helperHead(it){
  if (!it || (it.speaker !== "you" && it.speaker !== "peer")) return null;
  const b = (it.blocks || []).find(x => x.kind === "text");
  // A prompt the mod delivered may still lead with the dispatcher's
  // "[Delivered by Imperatorium ...]" note (conversation.rs ORIGIN_NOTE).
  const m = b && /^\s*(?:\[Delivered by Imperatorium[^\]]*\]\s*)?\[Imperatorium (Helper|Relay) ([hr]-[0-9a-f]{6}) \u00b7 ([^\]\n]*)\]/.exec(b.text || "");
  if (!m) return null;
  const parts = m[3].split(" \u00b7 ");
  // A Relay's outcome (relay.rs outcome_note): "STATE · N rounds · $COST".
  if (m[1] === "Relay"){
    const head = {kind: "Relay", id: m[2], label: "", state: parts[0] || "", title: parts[1] || ""};
    if (parts[2] && /^\$[\d.]+$/.test(parts[2])) head.cost = parts[2];
    return head;
  }
  const head = {id: m[2], label: parts[0] || "", state: parts[1] || ""};
  const rest = parts.slice(2);
  if (rest.length && /^\$[\d.]+$/.test(rest[0])) head.cost = rest.shift();
  head.title = rest.join(" \u00b7 ");
  return head;
}
// Pure: the Helper Block for turn `it` with header `h` and its drawn `body`.
function helperTurnHtml(it, h, body, i, found){
  const bad = h.state && !["done", "approved"].includes(h.state);
  return `<div class="turn helper-turn${found ? " found" : ""}" data-i="${i}"><details class=hlp><summary><span class="who helper">${esc(h.kind || "Helper")}</span> ` +
    `<b>${esc(h.label)}</b>${h.title ? ` <span class=ht>${esc(h.title)}</span>` : ""}` +
    `<span class="hs${bad ? " bad" : ""}">${esc(h.state)}</span>${h.cost ? `<span class=hc>${esc(h.cost)}</span>` : ""}` +
    `<span class=hid>${esc(h.id)}</span></summary>${body}</details></div>`;
}

// Pure: the "forked from" marker for a tile - the parent's name when it is
// on the list, else its id's head.
function forkMark(s, all){
  const p = parentKey(s);
  if (!p) return "";
  const parent = (all || []).find(x => key(x) === p);
  const name = parent ? nameOf(parent) : p.slice(0, 8);
  if (s.helper)
    return `<span class="fork helper" title="${esc("a Helper " + name + " started: " + (s.helper.label || "another model") +
      (s.helper.title ? " - " + s.helper.title : ""))}">&#8627; helper</span>`;
  return `<span class="fork" title="forked from ${esc(name)}">&#8627;</span>`;
}

// A Helper's own session (2026-12-04) sits under the session that started
// it, as a fork does under the one it came from.
const parentKey = s => (s.helper && s.helper.parent) || (s.work || {}).forked_from;
function tree(list){
  const fams = new Map();
  for (const s of list){
    const f = projectOf(s);
    if (!fams.has(f)) fams.set(f, []);
    fams.get(f).push(s);
  }
  const tiles = (kids, short) => forkOrder(kids).map(([s, d]) => tile(s, short, d)).join("");
  return [...fams].map(([f, kids]) => {
    // A project with one session needs no header, in any grouping.
    if (kids.length < 2) return tiles(kids);
    const shut = folded.has(f), noWait = waitHidden.has(f);
    const dots = kids.map(s => `<span class="dot ${stateOf(s)[0]}" title="${
      esc(nameOf(s) + ": " + stateOf(s)[1])}"></span>`).join("");
    const shown = shut ? [] : kids.filter(s => !(noWait && s.attention));
    const nNew = kids.filter(isUnread).length;
    // A folded node (or one hiding its waiting sessions) stands in for the
    // tile that is asking.
    const hid = kids.some(s => asking(s) && !shown.includes(s));
    return `<div class="fam${shut ? " shut" : ""}${hid ? " asking" : ""}" data-fam="${esc(f)}" title="${
      kids.length} sessions - click to ${shut ? "show" : "hide"} them all, double-click to ${
      noWait ? "show" : "hide"} the ones waiting for you"><span class="car">${
      shut ? "▸" : "▾"}</span><span>${esc(f)}</span>${noWait && !shut ? `<span class="nowait">waiting hidden</span>` : ""
      }${nNew ? `<span class="newn" title="sessions that finished a turn since you last looked">${nNew} new</span>` : ""
      }<span class="dots">${dots}</span></div>` +
      (shown.length ? `<div class="kids">${tiles(shown, true)}</div>` : "");
  }).join("");
}

// Folded project nodes, and nodes hiding their waiting sessions, per
// browser: a viewing convenience, not shared state.
const savedSet = name => new Set((() => {
  try { return JSON.parse(localStorage.getItem(name) || "[]"); }
  catch (e) { return []; }
})());
const folded = savedSet("imperatorium.folded"), waitHidden = savedSet("imperatorium.waithidden");
function flip(set, name, f){
  if (set.has(f)) set.delete(f); else set.add(f);
  try { localStorage.setItem(name, JSON.stringify([...set])); } catch (e) {}
  drawSessions();
}
// Unfolding always shows every session, the waiting ones included - the
// opposite of folding, which hides them all.
function toggleFold(f){
  if (folded.has(f) && waitHidden.has(f)){
    waitHidden.delete(f);
    try { localStorage.setItem("imperatorium.waithidden", JSON.stringify([...waitHidden])); } catch (e) {}
  }
  flip(folded, "imperatorium.folded", f);
}
const toggleWaiting = f => flip(waitHidden, "imperatorium.waithidden", f);

// A double click starts with a click, so a click waits briefly to see whether
// a second follows. Kept by node name, not element: the list is redrawn
// every 1.5 s and may replace the node between the two clicks.
const DOUBLE_MS = 300;
let famClick = null;
function famClicked(f){
  const prev = famClick;
  famClick = null;
  if (prev){
    clearTimeout(prev.t);
    if (prev.f === f) return toggleWaiting(f);
    toggleFold(prev.f);
  }
  famClick = {f, t: setTimeout(() => { famClick = null; toggleFold(f); }, DOUBLE_MS)};
}

// A click is a press and a release on the same element. The session list,
// the status panel, the waiting-on tabs and a busy session's log are redrawn
// on a timer or on every pushed change, and a redraw between press and
// release replaces the element under the pointer: the click then lands on
// its container and does nothing - a tile that would not select while
// sessions were busy. So a panel's redraw waits while a press inside it is
// down, and runs once it is released (after the click, which comes in the
// same task as the release).
const pressedIn = new Set(), heldDraws = new Map();
function holdPresses(sel){
  $(sel).addEventListener("pointerdown", e => { if (e.button === 0) pressedIn.add(sel); });
}
// True while `sel` is pressed; `draw` then runs on the release instead.
function held(sel, draw){
  if (!pressedIn.has(sel)) return false;
  heldDraws.set(sel, draw);
  return true;
}
function releasePresses(){
  pressedIn.clear();
  const draws = [...heldDraws.values()];
  heldDraws.clear();
  if (draws.length) setTimeout(() => draws.forEach(f => f()), 0);
}

// The line under the prompt box is about one session. Switching away hides
// it and switching back shows it again; a reply that lands after a switch is
// kept for the session it is about, not shown on another's.
const said = {};
let saidFor;
function say(text, k){
  if (k === undefined) k = selected;
  said[k] = text;
  if (k === selected){ $("#say").textContent = text; saidFor = k; }
}
function showSaid(){
  if (saidFor === selected) return;
  saidFor = selected;
  $("#say").textContent = said[selected] || "";
}

function drawSessions(){
  if (held("#sessions", drawSessions)) return;
  // Whatever wants a human first, then this machine, then idle.
  const want = wantRank;
  const quiet = s => ["d-idle", "d-ready", "d-rev", "d-revc"].includes(stateOf(s)[0]) ? 1 : 0;
  sessions.sort((a,b) =>
    want(a) - want(b) ||
    (a.remote?1:0) - (b.remote?1:0) ||
    quiet(a) - quiet(b) ||
    nameOf(a).localeCompare(nameOf(b)));
  if (selected && !sessions.some(s => key(s) === selected)) selected = null;
  if (!selected && sessions.length) selected = key(sessions[0]);
  showSaid();

  const q = ($("#filter").value || "").trim().toLowerCase();
  const hit = s => !q || [nameOf(s), s.name, s.project, s.cwd, s.window_title, s.doing, s.host]
    .some(v => String(v || "").toLowerCase().includes(q));
  const pinned = new Set(prefs.pinned || []), archived = new Set(prefs.archived || []);
  // Archive hides a session until it wants you; a blocked session always shows.
  const shown = sessions.filter(s => hit(s) && (!archived.has(pkey(s)) || s.attention));
  const hidden = sessions.filter(s => hit(s) && archived.has(pkey(s)) && !s.attention);

  const groups = new Map();
  const top = shown.filter(s => pinned.has(pkey(s)));
  if (top.length) groups.set("pinned", top);
  // A project's sessions stay together, in the group of its most urgent one
  // (the list is already sorted that way); each tile keeps its own dot.
  const famGroup = new Map();
  for (const s of shown){
    if (pinned.has(pkey(s))) continue;
    const f = projectOf(s);
    if (!famGroup.has(f)) famGroup.set(f, groupOf(s));
    const g = famGroup.get(f);
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g).push(s);
  }
  let names = [...groups.keys()];
  if (prefs.group === "state")
    names.sort((a,b) => (a==="pinned"?-1:STATE_ORDER.indexOf(a)) - (b==="pinned"?-1:STATE_ORDER.indexOf(b)));
  else if (prefs.group === "folder")
    names.sort((a,b) => a==="pinned" ? -1 : b==="pinned" ? 1 : a.localeCompare(b));
  else if (prefs.group === "host")
    names.sort((a,b) => a==="pinned" ? -1 : b==="pinned" ? 1 : a===HERE_GROUP ? -1 : b===HERE_GROUP ? 1 : a.localeCompare(b));

  const byFolder = g => prefs.group === "folder" && g !== "pinned";
  let html = names.map(g => (!byFolder(g) && (g || names.length > 1) ?
      `<div class="g"><span>${esc(g || "sessions")}</span><span>${groups.get(g).length}</span></div>` : "") +
    tree(groups.get(g))).join("");
  if (hidden.length){
    html += `<div class="g fold" id="archfold"><span>${showArchived ? "▾" : "▸"} archived</span><span>${hidden.length}</span></div>`;
    if (showArchived) html += hidden.map(s => tile(s)).join("");
  }
  html = html || `<div class="note">${q ? "no match" : "no sessions"}</div>`;
  // Unchanged, the tiles stay: a node that is not replaced keeps its hover,
  // its focus and can take a click. Ages are left out of the comparison and
  // set in place, so a working session's ticking clock does not rebuild it.
  const sig = sansAges(html);
  if ($("#sessions").dataset.sig !== sig){ $("#sessions").innerHTML = html; $("#sessions").dataset.sig = sig; }
  else tickAges($("#sessions"));

  syncDraft();
  drawHead();
  drawTileTasks();
}

// Pure: the Session Subtitle - the branch the session is on and, in a
// worktree, which one, ahead of its folder, so where its work goes is in
// view (2026-11-16). The branch is the transcript's (gitBranch, via the
// status panel's data), so it is there for remote ones. Not the window
// title (2026-11-17): that is the prompt's gist, already on the tile and a
// click away in Show Current Prompt. The branch's PR Badge follows the
// branch (2026-12-07; it was on the open tile's Meta Line).
function headSub(s, branch){
  const parts = [];
  if (s.elevated) parts.push(`<span class="hadm" title="${esc(ADMIN_TIP)}">admin</span>`);
  if (s.provider) parts.push(`<span class="hprov" title="${esc(providerTip(s))}">${esc(s.provider_label || s.provider)}</span>`);
  if (branch) parts.push(`<span class="hbr" title="git branch">&#9095; ${esc(branch)}</span>`);
  if (s.pr) parts.push(prBadge(s.pr));
  if (s.worktree) parts.push(`<span class="hwt" title="a worktree, not the main checkout">${WT_ICON} worktree ${esc(s.worktree)}</span>`);
  else if (branch) parts.push(`<span class="hwt main" title="the project's main checkout">main checkout</span>`);
  const rest = s.cwd ? esc(s.cwd) : "";
  return parts.join(" ") + (parts.length && rest ? " <span class=hsep>·</span> " : "") + rest;
}
// A session whose model calls go to a provider profile (OpenRouter,
// 2026-12-02) rather than the Claude login.
function providerTip(s){
  return "its model calls go to " + (s.provider_label || s.provider) +
    ", billed to that key, not your Claude plan - change the model with /model";
}
// A session started from an administrator terminal (2026-11-24,
// imperatorium-c9): Windows keeps the window from typing into it.
const ADMIN_TIP = "runs as administrator: Imperatorium cannot type into its terminal, " +
  "so Stop and Close may not reach it - use its own window";
// Stop All (2026-12-05, docs/research-stop-all.md): the turn, the session's
// Helpers and Relays, and every background task, each with Claude Code's own
// TaskStop through the session's mod. Asked once.
// Pure: what the result says, in a line.
function stopAllSaid(r){
  if (!r || !r.ok) return (r && r.error) || "Stop All did not run";
  const tasks = r.tasks || [], ok = tasks.filter(t => t.ok).length, bad = tasks.filter(t => !t.ok);
  const parts = [r.turn === "stopped" ? "stopped the turn" : "no turn running"];
  if ((r.helpers || []).length) parts.push(r.helpers.length + " Helper" + (r.helpers.length === 1 ? "" : "s"));
  if ((r.relays || []).length) parts.push(r.relays.length + " Relay" + (r.relays.length === 1 ? "" : "s"));
  parts.push(tasks.length ? ok + " of " + tasks.length + " background task" + (tasks.length === 1 ? "" : "s") : "no background tasks");
  return parts.join(", ") + (bad.length ? " - not stopped: " + bad.map(t => (t.label || t.id) + " (" + t.error + ")").join("; ") : "");
}
async function stopAll(){
  const s = current();
  if (!s || s.remote) return;
  const pick = await spawnDialog("Stop All", {body: `<p>Stop everything <b>${esc(nameOf(s))}</b> has going: its turn, the ` +
    `Helpers and Relays it started, and every background shell, subagent, monitor and teammate.</p>` +
    `<p class=sbmute>The session itself stays open. Background tasks are stopped with Claude Code's own TaskStop, through the session's mod.</p>`,
    buttons: [["go", "Stop All", ""], ["cancel", "Cancel", "ghost"]], foot: ""});
  if (pick !== "go") return;
  const k = key(s);
  say("stopping everything…", k);
  let r;
  try { r = await post("/api/stop_all", {session_id: k}); } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  say(stopAllSaid(r), k);
  loadProcs();
}
// Pure: whether the window's Stop applies to row `s`: a session on this
// machine in the middle of a turn.
const canStop = s => !!s && !s.remote && (!!RUNNING[s.status] || s.state === "working");
// Stop (2026-11-16): the turn ends as with Esc at the terminal - through the
// session's mod when it can (then what came of it is asked for), else Esc
// pressed in its console. Never twice within a few seconds from here: Esc
// Esc in the terminal is its rewind, and the dispatcher refuses it too.
let stopAt = 0;
async function stopTurn(){
  const s = current();
  if (!canStop(s)) return false;
  if (Date.now() - stopAt < 3000) return true;
  stopAt = Date.now();
  const k = key(s);
  say("stopping…", k);
  let r;
  try { r = await post("/api/stop", {session_id: k}); } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (!r.ok){
    say(r.error || "could not stop it", k);
    // Only a background shell is left: its task view is where it ends.
    if (r.background && r.task && selected === k) openTask(r.task);
    return true;
  }
  if (r.via !== "mod"){ say("pressed Esc in its terminal", k); return true; }
  say("asked its mod to stop the turn…", k);
  for (let i = 0; i < 12; i++){
    await new Promise(res => setTimeout(res, 500));
    let got;
    try { got = await get("/api/stop?session=" + encodeURIComponent(k)); } catch (e) { continue; }
    const res = got && got.result;
    if (!res || res.id !== r.stop_id) continue;
    say(res.outcome === "aborted" ? "stopped" : res.outcome === "idle" ? "it had already finished"
      : "could not stop it: " + (res.reason || res.outcome), k);
    return true;
  }
  say("asked it to stop - no answer from its mod yet", k);
  return true;
}

// Pure: whether Send can send to this session, and why not. A host's
// session takes prompts like any other once it can be reached (Enter
// always sent them; the button was greyed for every remote row until
// 2026-11-24, with no reason given).
function sendState(s){
  if (!s) return {off: true, why: "select a session"};
  if (s.provisional) return {off: true, why: "it is still starting"};
  if (s.unreachable) return {off: true, why: (s.host || "its host") + " is not answering - Retry now on its tile"};
  if (s.remote && !s.dispatchable)
    return {off: true, why: "not reachable yet on " + (s.host || "its host") + " - it registers on its next hook event"};
  return {off: false, why: ""};
}

function drawHead(){
  const s = current();
  if (view !== "session") return;
  setText($("#title"), s ? nameOf(s) : "no session selected");
  const sub = s ? headSub(s, statusFor === key(s) && statusData && statusData.stat ? statusData.stat.branch : "") : "";
  if ($("#sub").dataset.sig !== sub){ $("#sub").innerHTML = sub; $("#sub").dataset.sig = sub; }
  $("#sub").title = $("#sub").textContent;
  const st = sendState(s);
  $("#send").disabled = st.off;
  $("#send").title = st.why || "Enter";
  // New sessions start on this machine: the Send menu stays off for a host's.
  $("#sendmore").classList.toggle("off", st.off || !!(s && s.remote));
  $("#queue").disabled = !s || !!s.provisional;
  $("#stop").hidden = !canStop(s);
  const acts = [];
  if (s && !s.remote){
    if (s.resumable){
      acts.push(`<button class="sm" data-act="resume-window" title="claude --resume in a new tab">Resume</button>`);
      acts.push(`<button class="sm ghost" data-act="resume-background" title="continue it in the background; the prompt box is its next message">Resume in bg</button>`);
    }
  }
  const html = acts.join("");
  if ($("#acts").dataset.sig !== html){ $("#acts").innerHTML = html; $("#acts").dataset.sig = html; }
  // New sessions start from the Send button's menu (2026-11-22, in place
  // of the New / Fork menu); Show Window and Copy resume cmd live in the
  // View menu. None applies to a remote session, and Show Window needs a
  // running one.
  const local = !!(s && !s.remote && !s.provisional);
  $("#showbtn").hidden = !(local && s.pid);
  document.querySelectorAll("#sendmore [data-spawn]").forEach(b => b.hidden = !local);
  $("#editbtn").hidden = !(local && s.cwd);
  $("#mergebtn").hidden = !(local && managedWorktree(s.cwd));
  $("#copybtn").hidden = !local;
  // Accepts requests (2026-12-08): other sessions' requests reach this one
  // directly, whatever Settings > Helpers says for messages.
  const serving = !!s && (prefs.serving || []).includes(key(s));
  $("#servebtn").hidden = !local;
  $("#servebtn").textContent = (serving ? "✓ " : "") + "Accepts Requests";
  $("#servebtn").setAttribute("aria-pressed", serving ? "true" : "false");
  $("#copybtn").title = local ? s.resume_command || "" : "";
  document.querySelectorAll("[data-act]").forEach(b => b.onclick = () => { closeMenus(); act(b.dataset.act); });
  drawQueued(s);
  drawHeavy(s);
}

function current(){ return sessions.find(x => key(x) === selected); }

function renderBlocks(blocks){
  return blocks.map(renderBlock).join("");
}

// A turn of yours that only carries teammates' messages: theirs, not yours.
function mateTurn(it){
  return it.speaker === "you" && (it.blocks || []).length > 0 &&
    it.blocks.every(b => b.kind === "text" && teammateParts(b.text));
}

function renderBlock(b){
  if (b.kind === "text"){
    const mates = teammateParts(b.text);
    return mates ? teammateHtml(mates) : renderText(b.text);
  }
  if (b.kind === "thinking") return `<div class="think">${esc(b.text)}</div>`;
  if (b.kind === "tool")     return toolHtml(b);
  if (b.kind === "result")   return resultHtml(b);
  return "";
}

