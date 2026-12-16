// -- task map ---------------------------------------------------------------
// The Task Map (2026-12-11, user request; the mockup is linked from
// ROADMAP.md): how the sessions, Helpers, Relays and shared evaluators on
// each task are arranged. The Map Button beside the Matrix Button shows it
// where the chat goes (views.js), and Pop out moves it to a window of its
// own (/map, mappage.js); this file draws it in either. Since 2026-12-13
// (user design) it is laid out by depth: a row per session you started,
// oldest active first, what it started to its right a column per level (a
// shared Helper in its starter's row, its forks folded under it), Helpers
// with no starter on the map in a row of their own at the top; lines leave
// the initiator on the right and enter the responder on the left, routed on
// tracks through the gaps, bridging where they cross: solid is "started",
// dash-dot "started by a command", dashed a request (blue while it is
// open). Hosts reached are pills at the end of each row. A card that changes the same files as
// another card's worktree says so. Under it all, a timeline of each card's
// states. /api/map (server/taskmap.rs) gives the nodes, the request links and
// the states; this file lays them out. The Network area (2026-12-12, user
// request; network.rs) is a column of the hosts the cards reach, each card
// linked to the ones its tool calls named or its processes connected to.

// -- map: pure ----------------------------------------------------------------
const MAP_CW = 240, MAP_GAP = 72, MAP_ROW = 14, MAP_PAD = 16, MAP_HEAD = 34, MAP_BANDGAP = 18, MAP_LINE = 16;
// More children than this fold into one "+N more" card until it is opened.
const MAP_MAX_KIDS = 5;
const MAP_WORDS = {
  working: ["d-busy", "working"], needs_you: ["d-attn", "needs you"], background: ["d-idle", "waiting on background work"],
  finished: ["d-done", "finished"], idle: ["d-ready", "idle"], complete: ["d-comp", "complete"], failed: ["d-fail", "failed"],
  stopped: ["d-done", "stopped"], unresolved: ["d-fail", "unresolved"], review: ["d-busy d-review", "reviewing"],
  check: ["d-busy d-check", "running its check"],
};
const MAP_PHASE = {implement: "implementing", fix: "fixing what the review found", plan: "planning", review: "reviewing", check: "running its check"};
const MAP_FINAL = new Set(["complete", "failed", "stopped", "unresolved", "finished"]);
// The Network area: its cards' size, and each kind of resource's group.
const MAP_NETW = 210, MAP_NETH = 54;
const MAP_NETGROUP = {ssh: "SSH hosts", git: "Git remotes", mcp: "MCP servers", web: "Web", pkg: "Package registries",
  net: "Other hosts", search: "Web search", address: "Addresses", claude: "Claude Code"};
// More hosts than this in a row fold into one "+N more" pill until it is
// opened (2026-12-15, user request: a session with hundreds of connections
// made a row thousands of pixels tall). What it set to run later is not
// counted and always shows.
const MAP_MAX_HOSTS = 8;
// The Map Bar's Network (2026-12-15, user request): only the hosts reached in
// the last `map.active_network_seconds` (Settings > Task Map; /api/map gives
// it as network_active_s), every host of the last hour, or none. A click
// moves to the next.
const MAP_NETMODES = ["active", "hour", "off"];
// Pure: a Network setting as one of MAP_NETMODES; on (the old true) or none
// is `dflt`.
function mapNetMode(v, dflt){
  return v === false || v === "off" ? "off" : MAP_NETMODES.includes(v) ? v : dflt;
}
// Pure: the Network button's words and tooltip in each mode.
function mapNetWords(mode, activeS){
  const s = activeS + " s";
  if (mode === "off") return {label: "Network: off", tip: "the hosts are hidden - click: show the ones reached in the last " + s};
  if (mode === "hour") return {label: "Network: last hour", tip: "every host each card reached in the last hour: what its tool calls named and what its processes connected to - click: hide them"};
  return {label: "Network: last " + s, tip: "the hosts open now or reached in the last " + s + " (Settings > Task Map) - click: the last hour"};
}
// The kinds in the order their pills stack at a row's end (network.rs KINDS),
// what each session set to run later after them.
const MAP_NETORDER = ["ssh", "git", "mcp", "web", "pkg", "net", "search", "address", "claude", "sched"];
const MAP_NETKIND = {ssh: "SSH", git: "GIT", mcp: "MCP", web: "WEB", pkg: "PACKAGES", net: "HOST", search: "SEARCH",
  address: "ADDRESS", claude: "CLAUDE CODE"};

// Pure: a node's dot, words and kind of state. `rowState` is stateOf() of
// its session's row in the window, when it has one: a session's state is
// the window's own, and a running Helper that waits on a permission prompt
// needs you as any session does.
function mapState(n, rowState){
  const fromDot = d => d === "d-attn" ? "needs_you" : d === "d-busy" ? "working" : d === "d-idle" ? "background"
    : d === "d-fail" ? "failed" : d === "d-comp" || d === "d-revc" ? "complete" : d === "d-done" ? "finished" : "idle";
  const word = c => ({dot: MAP_WORDS[c][0], text: MAP_WORDS[c][1], cat: c});
  if (n.kind === "session"){
    // A stopped session is finished, whatever its row last said.
    if (n.state === "finished") return word("finished");
    const st = rowState ? {dot: rowState[0], text: rowState[1], cat: fromDot(rowState[0])} : word(MAP_WORDS[n.state] ? n.state : "idle");
    if (st.cat === "needs_you" && n.waiting_minutes) st.text += " · " + n.waiting_minutes + " min";
    return st;
  }
  if (n.kind === "relay"){
    const st = word(MAP_WORDS[n.state] ? n.state : "working");
    if (!MAP_FINAL.has(st.cat)) st.text = (n.round ? "round " + n.round + " of " + n.rounds + " · " : "") + (MAP_PHASE[n.phase] || st.text);
    if (n.state === "complete") st.text = "approved";
    return st;
  }
  const forks = n.forks || [], running = forks.filter(f => f.state === "working").length;
  if (running) return {dot: "d-busy", text: running + " of " + forks.length + " fork" + (forks.length === 1 ? "" : "s") + " working", cat: "working"};
  if (n.state === "working" && rowState) return {dot: rowState[0], text: rowState[1], cat: fromDot(rowState[0])};
  if (n.shared && n.state === "complete") return {dot: "d-ready", text: "ready for requests", cat: "idle"};
  const st = word(MAP_WORDS[n.state] ? n.state : "working");
  if (n.raw_state === "over_budget") st.text = "over its budget";
  return st;
}

// Pure: the map's model (2026-12-13, the layout by depth, user design):
// every card hangs from the node that started it - a shared Helper too -;
// each main session (one the person started) is a row of its own, oldest
// active first; Helpers and Relays whose starter is not on the map go in a
// row of their own at the top. `rows` are the window's sessions as {key,
// sid, state, cwd, name}; `opts` the toggles {finished, focus, all,
// network, claude}; `open` the folds opened ("more:ID", "forks:ID",
// "idle:shared").
function mapModel(data, rows, opts, open){
  open = open || new Set();
  opts = opts || {};
  const nodes = ((data && data.nodes) || []).map(n => Object.assign({}, n, {kids: [], vis: [], up: null}));
  const by = new Map(nodes.map(n => [n.id, n]));
  for (const n of nodes){
    const r = n.kind === "session" ? rows.find(x => x.key === n.id) : n.session ? rows.find(x => x.sid === n.session) : null;
    n.row = r || null;
    n.st = mapState(n, r ? r.state : null);
    if (r && r.cwd && !n.cwd) n.cwd = r.cwd;
    if (r && r.name && n.kind === "session") n.name = r.name;
  }
  for (const n of nodes){
    const p = by.get(n.parent);
    n.up = p && p !== n ? p : null;
  }
  // A loop of parents (it should not happen) is cut where it closes.
  for (const n of nodes){
    const seen = new Set([n.id]);
    for (let a = n.up; a; a = a.up){
      if (seen.has(a.id)){ n.up = null; break; }
      seen.add(a.id);
    }
  }
  const reqs = ((data && data.requests) || []).filter(q => (opts.finished !== false || q.open) && (by.has(q.from) || by.has(q.to)));
  // The Network area's data: the resources reached, and who reached them.
  // Active keeps a link open now or reached within the window; Last hour
  // (also what no say means) all the dispatcher has.
  const netData = (data && data.network) || {};
  const netMode = mapNetMode(opts.network, "hour");
  const activeS = Number(data && data.network_active_s) || 30, nowS = (data && data.now) || 0;
  const recent = l => netMode !== "active" || l.live || nowS - (l.last || 0) <= activeS;
  const resAll = new Map(((netMode !== "off" && netData.resources) || [])
    .filter(r => opts.claude || r.group !== "claude").map(r => [r.id, Object.assign({}, r, {kind: "resource"})]));
  const netLinks = (netData.links || []).filter(l => resAll.has(l.to) && by.has(l.from) && recent(l));
  // What each session set to run later (2026-12-14, user request): a pill
  // at the end of its row, as a host is; the Map Bar's Scheduled shows them.
  // A session with one keeps its row even when nothing else would show it.
  if (opts.scheduled !== false) for (const n of nodes){
    if (n.kind !== "session") continue;
    // A finished session's own jobs ended with it; the machine's did not.
    for (const it of (n.scheduled || []).filter(x => n.state !== "finished" || x.outlives_session)){
      const id = "sched:" + n.id + ":" + it.id;
      resAll.set(id, Object.assign({}, it, {id, item: it.id, kind: "resource", group: "sched", live: false,
        name: it.label || it.prompt || it.source || "a scheduled job", last: it.fires_at}));
      netLinks.push({from: n.id, to: id, sched: true, live: false, last: it.fires_at, via: [it.source || "scheduled"]});
    }
  }
  // A shared Helper shows while it (or a fork) works or needs you, has a
  // request on the map, or reached the network; an idle one folds into the
  // "N idle shared Helpers" button (2026-12-12), and All sessions shows it.
  const sharedAll = nodes.filter(n => n.shared);
  const busy = n => n.st.cat === "working" || n.st.cat === "needs_you" || n.st.cat === "background"
    || reqs.some(q => q.from === n.id || q.to === n.id) || netLinks.some(l => l.from === n.id);
  const idleShared = sharedAll.filter(n => !busy(n));
  const idleOpen = !!opts.all || open.has("idle:shared");
  const hidden = new Set(idleOpen ? [] : idleShared.map(n => n.id));
  for (const n of nodes) if (n.up && !hidden.has(n.id)) n.up.kids.push(n);
  for (const n of nodes) n.kids.sort((a, b) => (a.started_at || 0) - (b.started_at || 0));
  const sub = n => [n].concat(...n.kids.map(sub));
  const touched = new Set(reqs.flatMap(q => [q.from, q.to]).concat(netLinks.map(l => l.from)));
  const isTask = r => r.kids.length > 0 || sub(r).some(n => touched.has(n.id));
  const ended = n => MAP_FINAL.has(n.st.cat) ? 1 : 0;
  const order = (a, b) => ended(a) - ended(b) || (a.started_at || 0) - (b.started_at || 0);
  const roots = nodes.filter(n => !n.up && !hidden.has(n.id));
  const mains = roots.filter(n => n.kind === "session");
  const tasks = mains.filter(r => opts.all || isTask(r)).sort(order);
  const alone = mains.filter(r => !tasks.includes(r));
  const orphans = roots.filter(n => n.kind !== "session" && (n.shared || opts.all || isTask(n))).sort(order);
  // Which children show: all of them, or the first few and a "+N more".
  const fold = n => {
    const active = k => MAP_FINAL.has(k.st.cat) ? 1 : 0;
    if (n.kids.length > MAP_MAX_KIDS && !open.has("more:" + n.id)){
      const ord = n.kids.slice().sort((a, b) => active(a) - active(b) || (a.started_at || 0) - (b.started_at || 0));
      const keep = ord.slice(0, MAP_MAX_KIDS - 1), rest = ord.slice(MAP_MAX_KIDS - 1);
      const more = {kind: "more", id: "more:" + n.id, of: n.id, count: rest.length, kids: [], vis: [], st: {cat: "idle"}};
      for (const k of rest) for (const x of sub(k)) x.shownAs = more.id;
      n.vis = n.kids.filter(k => keep.includes(k)).concat([more]);
    } else n.vis = n.kids.slice();
    for (const k of n.vis) if (k.kind !== "more") fold(k);
  };
  tasks.forEach(fold);
  orphans.forEach(fold);
  const shown = tasks.concat(orphans).flatMap(sub);
  const shared = shown.filter(n => n.shared);
  // Focus: what needs you, what it hangs from, and who it is waiting on.
  const needs = shown.filter(n => n.st.cat === "needs_you");
  const focus = new Set();
  for (const n of needs){
    for (let a = n; a; a = a.up) focus.add(a.id);
    for (const q of reqs) if (q.open && (q.from === n.id || q.to === n.id)){ focus.add(q.from); focus.add(q.to); }
  }
  const dimming = !!(opts.focus && needs.length);
  for (const n of nodes) n.dim = dimming && !focus.has(n.id);
  // The hosts the cards on the map reached, and who reached them.
  const onMap = new Set(shown.map(n => n.id));
  const links = netLinks.filter(l => onMap.has(l.from));
  const resources = [...resAll.values()].filter(r => links.some(l => l.to === r.id));
  for (const r of resources){
    const mine = links.filter(l => l.to === r.id);
    r.count = mine.length;
    r.dim = dimming && mine.every(l => !focus.has(l.from));
  }
  for (const l of links) l.dim = dimming && !focus.has(l.from);
  for (const n of nodes){
    n.hosts = links.filter(l => l.from === n.id && !l.sched).length;
    n.scheduledN = links.filter(l => l.from === n.id && l.sched).length;
  }
  return {tasks, orphans, alone, aloneShown: [], shared, shown, idleShared: idleShared.length, idleOpen, reqs, by, dimming, now: data && data.now,
          net: {resources, links, by: new Map(resources.map(r => [r.id, r])), mode: netMode, activeS},
          counts: {tasks: tasks.length, agents: shown.length, needs: needs.length, alone: alone.length}};
}

// Pure: a card's height - its lines, and a relay's step strip.
function mapCardH(n){
  if (n.kind === "more") return 48;
  return 22 + MAP_LINE * (3 + (n.kind === "relay" ? 1 : 0) + ((n.overlap || []).length ? 1 : 0));
}

// Pure: how long ago `t` was, at `now` (seconds).
function mapAgo(now, t){
  const s = Math.max(0, (now || 0) - (t || 0));
  return s < 60 ? "just now" : s < 3600 ? Math.round(s / 60) + " min ago" : Math.round(s / 3600) + " h ago";
}

// Pure: a host's pill at the end of a row. `r.also` is how many other rows
// reached it too.
function mapNetCardHtml(r, sel, now){
  if (r.group === "sched") return mapSchedCardHtml(r, sel, now);
  if (r.group === "more")
    return `<button class="mcard mnet more${r.far ? " far" : ""}" data-maphosts="${esc(r.row)}" aria-expanded=${!!r.open} style="left:${r.x}px;top:${r.y}px;width:${r.w}px;height:${r.h}px" title="${r.open ? "show only the latest" : "show them all"}">${r.open ? "Show fewer hosts" : "+" + r.count + " more host" + (r.count === 1 ? "" : "s")}</button>`;
  const meta = [r.live ? "open now" : mapAgo(now, r.last), r.also ? "in " + (r.also + 1) + " rows" : ""].filter(Boolean).join(" · ");
  const cls = ["mcard", "mnet", "g-" + r.group, r.live ? "live" : "", r.id === sel ? "on" : "", r.dim ? "dim" : "", r.far ? "far" : ""].filter(Boolean).join(" ");
  const tip = [r.name].concat(r.addrs || []).join("\n");
  return `<button class="${cls}" data-mapnode="${esc(r.id)}" style="left:${r.x}px;top:${r.y}px;width:${r.w}px;height:${r.h}px" title="${esc(tip)}">` +
    `<span class=ml><span class=mk>${esc(MAP_NETKIND[r.group] || "HOST")}</span> <b>${esc(r.name)}</b></span>` +
    `<span class=ml>${r.live ? `<span class="dot d-busy"></span>` : ""}${esc(meta)}</span></button>`;
}

// Pure: how one link was known - what named the host, what connected.
function mapNetVia(l){
  const via = (l.via || []).join(", ");
  return via + (l.confirmed ? "" : " · named only, no connection seen");
}

// Pure: the details of a host picked.
// -- scheduled jobs (2026-12-14) --------------------------------------------
// What a session set to run later (scheduled.rs on the dispatcher): a pill at
// the end of its row, after the hosts, picked as a host is.
const MAP_SCHEDKIND = {CronCreate: "CRON", ScheduleWakeup: "WAKEUP", schtasks: "WINDOWS TASK", "Register-ScheduledTask": "WINDOWS TASK",
  crontab: "CRONTAB", at: "AT", "systemd-run": "TIMER", "systemd timer": "TIMER", launchd: "LAUNCHD"};
// Pure: when a scheduled job runs, from `now`: "in 3 h", "in 12 min", "due".
function mapIn(now, t){
  if (!t) return "";
  const s = t - (now || 0);
  return s <= 0 ? "due" : s < 3600 ? "in " + Math.max(1, Math.round(s / 60)) + " min"
    : s < 2 * 86400 ? "in " + Math.round(s / 3600) + " h" : "in " + Math.round(s / 86400) + " days";
}
// Pure: a scheduled job's pill.
function mapSchedCardHtml(r, sel, now){
  const meta = [mapIn(now, r.fires_at), r.recurring ? "repeats" : "", r.also ? "in " + (r.also + 1) + " rows" : ""].filter(Boolean).join(" · ");
  const cls = ["mcard", "mnet", "g-sched", r.outlives_session ? "os" : "", r.id === sel ? "on" : "", r.dim ? "dim" : "", r.far ? "far" : ""].filter(Boolean).join(" ");
  const tip = [r.prompt || r.name, r.cron ? "cron " + r.cron : "", "click for when, and what set it"].filter(Boolean).join("\n");
  return `<button class="${cls}" data-mapnode="${esc(r.id)}" style="left:${r.x}px;top:${r.y}px;width:${r.w}px;height:${r.h}px" title="${esc(tip)}">` +
    `<span class=ml><span class=mk>${esc(MAP_SCHEDKIND[r.source] || "SCHEDULED")}</span> <b>${esc(r.name)}</b></span>` +
    `<span class=ml>${r.recurring ? "&#8635; " : ""}${esc(meta)}</span></button>`;
}
// Pure: the details of a scheduled job picked.
function mapSchedDetailHtml(r, m, clock){
  const link = ((m.net && m.net.links) || []).find(l => l.to === r.id);
  const n = link && m.by.get(link.from);
  const late = r.late_up_to >= 60 ? "up to " + Math.round(r.late_up_to / 60) + " min late" : "";
  const rows = [["Set by", (r.source || "a scheduled job") + (n ? " in " + n.name : "")],
    ["Next run", r.fires_at ? (clock(r.fires_at) || "") + " (" + mapIn(m.now, r.fires_at) + ")" : "not known"],
    ["Repeats", r.recurring ? "yes" + (r.cron ? ", " + r.cron : "") + (late ? "; " + late : "") : r.cron ? "no (" + r.cron + ")" : ""],
    ["Last run", r.expires_at ? (clock(r.expires_at) || "") + " (a repeating job ends after 30 days)" : ""],
    ["Set", r.created ? (clock(r.created) || "") + " (" + mapAgo(m.now, r.created) + ")" : ""],
    ["Machine", r.outlives_session ? (r.host || "this one") + (r.confirmed ? (r.state ? "; Windows says " + r.state : "") : "; not checked with the machine") : ""]];
  return `<div class=mkind>${esc(MAP_SCHEDKIND[r.source] || "SCHEDULED")}</div><h2 class=mname>${esc(r.name)}</h2>` +
    `<span class=mpill>${esc(mapIn(m.now, r.fires_at) || "scheduled")}</span>` +
    `<dl class=mdl>${rows.filter(x => x[1]).map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join("")}</dl>` +
    `<h3 class=mh3>${r.outlives_session ? "What it runs" : "What it will be asked"}</h3><div class=mq><div class=mmute>${esc(r.prompt || r.name)}</div></div>` +
    `<div class=mmute>${r.outlives_session ? "The machine's scheduler runs it, whether or not the session is there, until it is deleted."
      : "It runs in its session, only while that session is idle, and ends with it."}</div>`;
}

function mapNetDetailHtml(r, m, clock){
  if (r.group === "sched") return mapSchedDetailHtml(r, m, clock);
  const links = ((m.net && m.net.links) || []).filter(l => l.to === r.id).sort((a, b) => (b.live - a.live) || (b.last || 0) - (a.last || 0));
  const rows = [["Kind", MAP_NETGROUP[r.group] || r.group], ["Addresses", (r.addrs || []).join(", ")],
    ["Ports", (r.ports || []).join(", ")], ["Programs", (r.exe || []).join(", ")],
    ["Last", r.live ? "open now" : (clock(r.last) || "") + " (" + mapAgo(m.now, r.last) + ")"]];
  const who = links.map(l => {
    const n = m.by.get(l.from);
    return `<div class=mq><div><b>${esc(n ? (n.kind === "relay" ? n.id : n.name) : l.from)}</b> <span class="mqs${l.live ? " open" : ""}">${esc(l.live ? "open now" : mapAgo(m.now, l.last))}</span></div>` +
      `<div class=mmute>${esc(mapNetVia(l))}</div></div>`;
  }).join("") || `<div class=mmute>None on the map.</div>`;
  const note = r.group === "claude" ? `<div class=mmute>Claude Code's own traffic: the model API, telemetry and sign-in. Every session has it.</div>`
    : r.group === "address" ? `<div class=mmute>An address no tool call named: a script, an MCP server or a tool reached it directly.</div>` : "";
  return `<div class=mkind>${esc(MAP_NETKIND[r.group] || "HOST")}</div><h2 class=mname>${esc(r.name)}</h2>` +
    `<span class="mpill ${r.live ? "c-working" : ""}">${r.live ? `<span class="dot d-busy"></span>` : ""}${esc(r.live ? "open now" : "last " + mapAgo(m.now, r.last))}</span>` +
    `<dl class=mdl>${rows.filter(x => x[1]).map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join("")}</dl>${note}` +
    `<h3 class=mh3>Reached by</h3>${who}`;
}

// The layout's spacing: a track in a gap between columns, a track in a gap
// between rows, the space between host pills.
const MAP_TRACK = 12, MAP_CHTRACK = 10, MAP_PINGAP = 8;

// Pure: where everything goes (2026-12-13, user design). The no-starter row
// first, then a row per main session; in a row, a tree left to right, a
// column per level, a parent level with the middle of its children; the
// hosts the row reached as pills at its end. Connectors are routed as on a
// circuit board: out of the initiator's right side, into the responder's
// left; a card's pins ordered by where each line goes (lines going up from
// higher pins); every line on its own track through a gap; a line that
// goes backwards (or skips a column) loops through a gap between rows,
// whichever gap crosses fewest lines; where a vertical crosses a
// horizontal, the vertical bridges over it.
function mapLayout(m, open){
  open = open || new Set();
  const groups = (m.orphans.length ? [{orphan: true, roots: m.orphans}] : []).concat(m.tasks.map(t => ({orphan: false, roots: [t]})));
  const rows = groups.map((g, ri) => {
    const list = [];
    let maxCol = 0;
    const shift = (n, d) => { n.ry += d; for (const k of n.vis || []) shift(k, d); };
    const place = (n, col, top) => {
      n.col = col; n.ri = ri; n.w = MAP_CW; n.h = mapCardH(n);
      const forks = n.kind !== "more" && n.shared ? (n.forks || []) : [];
      n.forksOpen = forks.length > 0 && open.has("forks:" + n.id);
      n.blockH = n.h + (forks.length ? 36 + (n.forksOpen ? forks.length * 46 : 0) : 0);
      list.push(n);
      maxCol = Math.max(maxCol, col);
      const kids = n.vis || [];
      if (!kids.length){ n.ry = top; return top + n.blockH; }
      let cur = top;
      for (const k of kids) cur = place(k, col + 1, cur) + MAP_ROW;
      let bottom = cur - MAP_ROW;
      const first = kids[0], last = kids[kids.length - 1];
      n.ry = Math.round((first.ry + first.h / 2 + last.ry + last.h / 2) / 2 - n.h / 2);
      if (n.ry < top){ const d = top - n.ry; kids.forEach(k => shift(k, d)); n.ry = top; bottom += d; }
      return Math.max(bottom, n.ry + n.blockH);
    };
    let cur = 0;
    for (const r of g.roots) cur = place(r, g.orphan ? 1 : 0, cur) + MAP_ROW;
    return {orphan: g.orphan, key: g.orphan ? "orphan" : g.roots[0].id, nodes: list, treeH: Math.max(0, cur - MAP_ROW), maxCol};
  });
  const links = (m.net && m.net.links) || [], resBy = (m.net && m.net.by) || new Map();
  for (const r of rows){
    const ids = new Set(r.nodes.map(n => n.id));
    const mine = links.filter(l => ids.has(l.from) || ids.has((m.by.get(l.from) || {}).shownAs));
    // In the server's order (by kind, then name), except that addresses go
    // newest first, by when this row first reached each (2026-12-15, user
    // request: sorted by address they told nothing).
    const since = new Map();
    for (const l of mine) since.set(l.to, Math.min(since.get(l.to) ?? Infinity, l.first || l.last || 0));
    const rank = new Map([...resBy.keys()].map((id, i) => [id, i]));
    r.hosts = [...since.keys()].map(id => resBy.get(id)).filter(Boolean).sort((a, b) =>
      MAP_NETORDER.indexOf(a.group) - MAP_NETORDER.indexOf(b.group)
      || (a.group === "address" && b.group === "address" ? since.get(b.id) - since.get(a.id) : 0)
      || rank.get(a.id) - rank.get(b.id));
    // Past MAP_MAX_HOSTS, the ones open now and then the latest reached
    // stay, in the same order, and a pill says how many more; opened, all
    // show and the pill folds them again.
    const hosts = r.hosts.filter(h => h.group !== "sched");
    if (hosts.length > MAP_MAX_HOSTS){
      const opened = open.has("hosts:" + r.key);
      let keep = hosts;
      if (!opened){
        const lastIn = new Map(), liveIn = new Set();
        for (const l of mine){
          lastIn.set(l.to, Math.max(lastIn.get(l.to) || 0, l.last || 0));
          if (l.live) liveIn.add(l.to);
        }
        const ids = new Set(hosts.slice().sort((a, b) => (liveIn.has(b.id) - liveIn.has(a.id)) || (lastIn.get(b.id) - lastIn.get(a.id)))
          .slice(0, MAP_MAX_HOSTS - 1).map(h => h.id));
        keep = hosts.filter(h => ids.has(h.id));
      }
      r.hosts = keep.concat([{kind: "hostmore", id: "hostmore:" + r.key, group: "more", row: r.key, count: hosts.length - keep.length, open: opened}],
        r.hosts.filter(h => h.group === "sched"));
    }
    r.h = Math.max(r.treeH, r.hosts.length ? r.hosts.length * (MAP_NETH + MAP_PINGAP) - MAP_PINGAP : 0);
  }
  const R = rows.length;
  const maxCol = Math.max(0, ...rows.map(r => r.maxCol));
  const at = new Map();
  for (const r of rows) for (const n of r.nodes) at.set(n.id, n);
  const end = id => { const n = m.by.get(id); return n && (at.get(n.id) || at.get(n.shownAs)); };
  const conns = [];
  for (const r of rows) for (const n of r.nodes) if ((n.vis || []).length) conns.push({type: "bus", id: "bus:" + n.id, a: n, kids: n.vis});
  for (const q of m.reqs){
    const a = end(q.from), b = end(q.to);
    if (!a || !b || a === b) continue;
    conns.push({type: b.col === a.col + 1 ? "gut" : "loop", id: "q:" + q.id, q, a, b});
  }
  const range = (lo, hi) => Array.from({length: hi - lo + 1}, (_, i) => lo + i);
  for (const c of conns) if (c.type === "loop"){
    const ra = c.a.ri, rb = c.b.ri;
    // Any gap from above the higher row to below the lower one; nearest the
    // initiator first (the tie-breaker).
    c.cands = range(Math.min(ra, rb), Math.max(ra, rb) + 1).sort((p, q) => Math.abs(p - ra - 0.5) - Math.abs(q - ra - 0.5) || q - p);
    c.ch = rb < ra ? ra : ra + 1;
  }
  const cy = n => n.y + n.h / 2;
  let G = null;
  const build = () => {
    // Each gap between rows: a track per run, by the column gaps it spans.
    const runs = Array.from({length: R + 1}, () => []);
    for (const c of conns) if (c.type === "loop")
      runs[c.ch].push({c, lo: Math.min(c.a.col, c.b.col - 1), hi: Math.max(c.a.col, c.b.col - 1)});
    const chH = runs.map((list, k) => {
      const ends = [];
      list.sort((x, y) => x.lo - y.lo || y.hi - x.hi);
      for (const r of list){
        let t = ends.findIndex(e => e < r.lo);
        if (t < 0){ t = ends.length; ends.push(0); }
        ends[t] = r.hi; r.c.chTrack = t;
      }
      for (const r of list) r.c.chTracks = ends.length;
      const base = k === 0 || k === R ? 0 : MAP_BANDGAP + 6;
      return Math.max(base, list.length ? 14 + ends.length * MAP_CHTRACK : 0);
    });
    const bands = [], chY = [];
    let y = MAP_PAD + chH[0];
    chY[0] = MAP_PAD + chH[0] / 2;
    rows.forEach((r, ri) => {
      const h = r.h + 2 * MAP_PAD;
      r.top = y;
      bands.push({y, h, orphan: r.orphan});
      for (const n of r.nodes) n.y = y + MAP_PAD + n.ry;
      chY[ri + 1] = y + h + chH[ri + 1] / 2;
      y += h + chH[ri + 1];
    });
    const trackY = c => Math.round(chY[c.ch] + (c.chTrack - (c.chTracks - 1) / 2) * MAP_CHTRACK);
    // Pins: a card's lines out (right side) and in (left side), ordered by
    // where each goes or comes from.
    const outs = new Map(), ins = new Map();
    const add = (map, n, item) => { if (!map.has(n)) map.set(n, []); map.get(n).push(item); };
    for (const c of conns){
      if (c.type === "bus"){
        c.pin = new Map();
        add(outs, c.a, {key: c.kids.reduce((s, k) => s + cy(k), 0) / c.kids.length, set: v => { c.pe = v; }});
        for (const k of c.kids) add(ins, k, {key: cy(c.a), set: v => { c.pin.set(k, v); }});
      } else {
        c.chy = c.type === "loop" ? trackY(c) : null;
        add(outs, c.a, {key: c.chy != null ? c.chy : cy(c.b), set: v => { c.pe = v; }});
        add(ins, c.b, {key: c.chy != null ? c.chy : cy(c.a), set: v => { c.pi = v; }});
      }
    }
    for (const map of [outs, ins]) for (const [n, list] of map){
      list.sort((p, q) => p.key - q.key);
      list.forEach((it, i) => it.set(Math.round(n.y + n.h * (i + 1) / (list.length + 1))));
    }
    // Tracks in each gap between columns (-1: left of column 1): a bus
    // nearest its children, then the other lanes, none sharing a stretch.
    const lanes = new Map();
    const lane = (g, item) => { if (!lanes.has(g)) lanes.set(g, []); lanes.get(g).push(item); };
    for (const c of conns){
      if (c.type === "bus"){
        const ys = [c.pe].concat([...c.pin.values()]);
        lane(c.a.col, {c, part: "v", lo: Math.min(...ys), hi: Math.max(...ys), bus: 1});
      } else if (c.type === "gut") lane(c.a.col, {c, part: "v", lo: Math.min(c.pe, c.pi), hi: Math.max(c.pe, c.pi), bus: 0});
      else {
        lane(c.a.col, {c, part: "out", lo: Math.min(c.pe, c.chy), hi: Math.max(c.pe, c.chy), bus: 0});
        lane(c.b.col - 1, {c, part: "in", lo: Math.min(c.chy, c.pi), hi: Math.max(c.chy, c.pi), bus: 0});
      }
    }
    const tracks = new Map();
    for (const [g, list] of lanes){
      list.sort((p, q) => q.bus - p.bus || p.lo - q.lo);
      const ends = [];
      for (const it of list){
        let t = ends.findIndex(e => e < it.lo - 4);
        if (t < 0){ t = ends.length; ends.push(0); }
        ends[t] = it.hi; it.track = t;
      }
      tracks.set(g, ends.length);
    }
    const gwid = g => {
      const n = tracks.get(g) || 0;
      return g < 0 ? Math.max(MAP_PAD, 16 + n * MAP_TRACK) : g < maxCol ? Math.max(MAP_GAP, 32 + n * MAP_TRACK) : (n ? 24 + n * MAP_TRACK : 0);
    };
    const colX = [MAP_PAD + gwid(-1)];
    for (let c = 1; c <= maxCol; c++) colX[c] = colX[c - 1] + MAP_CW + gwid(c - 1);
    const gRight = g => g < 0 ? colX[0] : g < maxCol ? colX[g + 1] : colX[maxCol] + MAP_CW + gwid(maxCol);
    const tx = (g, part, c) => gRight(g) - 16 - lanes.get(g).find(it => it.c === c && it.part === part).track * MAP_TRACK;
    for (const r of rows) for (const n of r.nodes) n.x = colX[n.col];
    // The lines, segment by segment.
    const segs = [];
    const push = (c, g, pts, st, head) => {
      for (let i = 0; i < pts.length - 1; i++){
        const p = pts[i], q = pts[i + 1];
        if (p[0] === q[0] && p[1] === q[1]) continue;
        segs.push({c, net: c.id, g, a: p, b: q, st, head: head && i === pts.length - 2});
      }
    };
    for (const c of conns){
      if (c.type === "bus"){
        const bx = tx(c.a.col, "v", c), ys = [c.pe].concat([...c.pin.values()]);
        push(c, c.id, [[c.a.x + MAP_CW, c.pe], [bx, c.pe]], "start", false);
        push(c, c.id, [[bx, Math.min(...ys)], [bx, Math.max(...ys)]], "start", false);
        for (const k of c.kids){
          const st = k.parent_via === "command" ? "start cmd" + (k.parent_probable ? " probable" : "") : "start";
          push(c, "e:" + k.id, [[bx, c.pin.get(k)], [k.x, c.pin.get(k)]], st, true);
        }
      } else {
        const st = "req " + (c.q.open ? "open" : "done");
        if (c.type === "gut"){
          const t = tx(c.a.col, "v", c);
          push(c, c.id, [[c.a.x + MAP_CW, c.pe], [t, c.pe], [t, c.pi], [c.b.x, c.pi]], st, true);
        } else {
          const t1 = tx(c.a.col, "out", c), t2 = tx(c.b.col - 1, "in", c);
          push(c, c.id, [[c.a.x + MAP_CW, c.pe], [t1, c.pe], [t1, c.chy], [t2, c.chy], [t2, c.pi], [c.b.x, c.pi]], st, true);
        }
      }
    }
    // Crossings: the vertical bridges over a horizontal of another line.
    let crossings = 0;
    for (const v of segs){
      v.bridges = [];
      if (v.a[0] !== v.b[0]) continue;
      const x = v.a[0], lo = Math.min(v.a[1], v.b[1]), hi = Math.max(v.a[1], v.b[1]);
      for (const h of segs){
        if (h.a[1] !== h.b[1] || h.net === v.net) continue;
        const y = h.a[1];
        if (Math.min(h.a[0], h.b[0]) < x && x < Math.max(h.a[0], h.b[0]) && lo < y && y < hi){ v.bridges.push(y); crossings++; }
      }
    }
    const hostsX = gRight(maxCol) + (rows.some(r => r.hosts.length) ? 24 : 0);
    return {segs, crossings, bands, colX, hostsX, bottom: y};
  };
  G = build();
  // Each looping line takes the gap between rows that crosses fewest lines.
  const loops = conns.filter(c => c.type === "loop" && c.cands.length > 1);
  if (loops.length && loops.length <= 12){
    for (const c of loops){
      let best = c.ch, bestN = G.crossings;
      for (const k of c.cands){
        if (k === best) continue;
        const keep = c.ch;
        c.ch = k;
        const t = build();
        if (t.crossings < bestN){ best = k; bestN = t.crossings; }
        c.ch = keep;
      }
      c.ch = best;
      G = build();
    }
  }
  const cards = rows.flatMap(r => r.nodes);
  const net = [], extras = [], labels = [], ports = [];
  const hostRows = new Map();
  for (const r of rows) for (const h of r.hosts) if (h.group !== "more") hostRows.set(h.id, (hostRows.get(h.id) || 0) + 1);
  rows.forEach(r => r.hosts.forEach((h, j) => net.push(Object.assign({}, h, {
    x: G.hostsX, y: r.top + MAP_PAD + j * (MAP_NETH + MAP_PINGAP), w: MAP_NETW, h: MAP_NETH, also: (hostRows.get(h.id) || 1) - 1}))));
  for (const n of cards){
    const forks = n.kind !== "more" && n.shared ? (n.forks || []) : [];
    if (!forks.length) continue;
    let y = n.y + n.h + 6;
    extras.push({kind: "forks", id: n.id, x: n.x, y, w: MAP_CW, h: 30, on: n.forksOpen, count: forks.length});
    y += 36;
    if (n.forksOpen) for (const f of forks){ extras.push({kind: "fork", f, x: n.x, y, w: MAP_CW, h: 40}); y += 46; }
  }
  const right = net.length ? G.hostsX + MAP_NETW + MAP_PAD : G.colX[maxCol] + MAP_CW + MAP_PAD;
  for (const b of G.bands){ b.x = MAP_PAD / 2; b.w = right - MAP_PAD; }
  const ob = G.bands.find(b => b.orphan);
  if (ob) labels.push({x: G.colX[0], y: ob.y + MAP_PAD, w: MAP_CW, text: "No starter on the map", sub: "its starter has ended or was never seen"});
  for (const c of conns) ports.push({x: c.a.x + MAP_CW, y: c.pe, g: c.id});
  return {w: right, h: G.bottom + MAP_PAD, cards, bands: G.bands, segs: G.segs, crossings: G.crossings, ports, net, extras, labels, conns};
}

// Pure: what changes the same files as what. `projects` are
// /api/project_changes answers; a card sits on the line of work whose
// folder is its worktree (or its folder). Two cards on one line share it,
// which is not an overlap.
function mapOverlaps(nodes, projects){
  const on = new Map();
  (projects || []).forEach((d, p) => ((d && d.lines) || []).forEach((l, i) => on.set(normDir(l.path), p + ":" + i)));
  const lineOf = new Map(), atLine = new Map();
  for (const n of nodes){
    const f = n.worktree || n.cwd;
    const at = f && on.get(normDir(f));
    if (!at) continue;
    lineOf.set(n.id, at);
    if (!atLine.has(at)) atLine.set(at, []);
    atLine.get(at).push(n);
  }
  const found = new Map();
  (projects || []).forEach((d, p) => {
    for (const o of (d && d.overlaps) || []){
      const lines = (o.in || []).map(x => p + ":" + x.line);
      for (const la of lines) for (const lb of lines){
        if (la === lb) continue;
        for (const a of atLine.get(la) || []) for (const b of atLine.get(lb) || []){
          const k = a.id + "\n" + b.id;
          if (!found.has(k)) found.set(k, {a, b, files: []});
          if (!found.get(k).files.includes(o.path)) found.get(k).files.push(o.path);
        }
      }
    }
  });
  for (const n of nodes) n.overlap = [];
  for (const {a, b, files} of found.values()) a.overlap.push({id: b.id, with: b.name, files});
  for (const n of nodes) n.overlap.sort((x, y) => y.files.length - x.files.length);
  return found.size;
}

const mapKindWord = n => n.kind === "session" ? "SESSION" : n.kind === "relay" ? "RELAY" : n.shared ? "SHARED" : n.forked ? "FORK HELPER" : "HELPER";

// Pure: the step strip of a Relay's card.
function mapStrip(n){
  const steps = ["implement"].concat(n.check ? ["check"] : [], ["review"], ["fix"]);
  const now = n.phase === "plan" ? "implement" : n.phase;
  return steps.map(s => `<span class="${s === now ? "cur" : ""}">${s === "review" && (n.reviewers || []).length > 1 ? "review ×" + n.reviewers.length : s}</span>`).join(" › ");
}

// Pure: one card. `far`: something else is picked and this card is not
// joined to it.
function mapCardHtml(n, sel, far){
  if (n.kind === "more")
    return `<button class="mcard more${far ? " far" : ""}" data-mapmore="${esc(n.of)}" style="left:${n.x}px;top:${n.y}px;width:${n.w}px;height:${n.h}px" title="show them all">+${n.count} more</button>`;
  const meta = n.kind === "relay"
    ? [n.model ? n.model + " builds" : "", (n.reviewers || []).join(" + ") + ((n.reviewers || []).length ? " review" : ""), fmtMoney(n.cost)]
    : [n.model, n.kind === "helper" ? n.access : "", n.worktree ? "worktree" : "", n.host ? "on " + n.host : "", fmtMoney(n.cost)];
  if (n.hosts) meta.push(n.hosts + " host" + (n.hosts === 1 ? "" : "s"));
  if (n.scheduledN) meta.push(n.scheduledN + " scheduled");
  const name = n.kind === "relay" ? n.id + (n.task ? " · " + n.task : "") : n.name;
  const lines = [`<span class=ml><span class="mk k-${n.kind === "session" ? "session" : n.kind === "relay" ? "relay" : "helper"}">${mapKindWord(n)}</span> <b>${esc(name)}</b></span>`,
    `<span class=ml>${esc(meta.filter(Boolean).join(" · "))}</span>`];
  if (n.kind === "relay") lines.push(`<span class="ml strip">${mapStrip(n)}</span>`);
  lines.push(`<span class=ml><span class="dot ${n.st.dot}"></span>${esc(n.st.text)}</span>`);
  const ov = n.overlap || [];
  if (ov.length) lines.push(`<span class="ml mov">${ov[0].files.length} file${ov[0].files.length === 1 ? "" : "s"} overlap ${esc(ov[0].with)}${ov.length > 1 ? " +" + (ov.length - 1) : ""}</span>`);
  const cls = ["mcard", "c-" + n.st.cat, n.id === sel ? "on" : "", n.dim ? "dim" : "", far ? "far" : ""].filter(Boolean).join(" ");
  const tip = [name, n.title, n.task, n.doing].filter(Boolean).filter((v, i, a) => a.indexOf(v) === i).join("\n");
  return `<button class="${cls}" data-mapnode="${esc(n.id)}" style="left:${n.x}px;top:${n.y}px;width:${n.w}px;height:${n.h}px" title="${esc(tip)}">${lines.join("")}</button>`;
}

// Pure: one straight piece of a line as SVG path data, bridging (a half
// circle to the right) at each crossing a vertical piece carries; a piece
// with the arrowhead stops 2px short of the card.
function mapSegPath(s){
  const [x1, y1] = s.a, [x2, y2] = s.b;
  if (y1 === y2) return `M ${x1} ${y1} H ${s.head ? x2 - 2 : x2}`;
  const down = y2 > y1, cuts = (s.bridges || []).slice().sort((p, q) => down ? p - q : q - p);
  let d = `M ${x1} ${y1}`;
  for (const c of cuts) d += down ? ` V ${c - 6} A 6 6 0 0 1 ${x1} ${c + 6}` : ` V ${c + 6} A 6 6 0 0 0 ${x1} ${c - 6}`;
  return d + ` V ${y2}`;
}

// Pure: what the picked card or host is joined to: {cards, lines}. A card:
// what it started, what started it, what it asked or was asked by, and the
// hosts it reached. A host: every card that reached it.
function mapJoined(m, lay, sel){
  const cards = new Set(), lines = new Set();
  if (!sel) return {cards, lines};
  cards.add(sel);
  const res = m.net && m.net.by && m.net.by.get(sel);
  if (res){
    for (const l of m.net.links) if (l.to === sel){
      cards.add(l.from);
      const n = m.by.get(l.from);
      if (n && n.shownAs) cards.add(n.shownAs);
    }
    return {cards, lines};
  }
  for (const c of lay.conns){
    if (c.type === "bus"){
      if (c.a.id === sel){ cards.add(c.a.id); lines.add(c.id); for (const k of c.kids){ cards.add(k.id); lines.add("e:" + k.id); } }
      else { const k = c.kids.find(x => x.id === sel); if (k){ cards.add(c.a.id); lines.add(c.id); lines.add("e:" + k.id); } }
    } else if (c.a.id === sel || c.b.id === sel){ cards.add(c.a.id); cards.add(c.b.id); lines.add(c.id); }
  }
  for (const l of (m.net && m.net.links) || []) if (l.from === sel) cards.add(l.to);
  return {cards, lines};
}

// Pure: the whole map. `clock(t)` says a time (seconds) the window's way.
function mapHtml(m, lay, sel, clock){
  if (!lay.cards.length)
    return `<div class=mempty>No task has more than one agent on it yet, and no session has reached the network. When a session starts a Helper or a Relay, forks, sends another session a request or reaches a host, it shows here.${
      m.net && m.net.mode === "active" ? ` Network shows the hosts reached in the last ${esc(m.net.activeS)} s: click it for the last hour.` : ""}${
      m.counts.alone ? `<br>${m.counts.alone} session${m.counts.alone === 1 ? " is" : "s are"} working on ${m.counts.alone === 1 ? "its" : "their"} own: <b>All sessions</b> shows them.` : ""}</div>`;
  const joined = mapJoined(m, lay, sel);
  const farCard = id => !!sel && !joined.cards.has(id);
  const farLine = g => !!sel && !joined.lines.has(g);
  const out = [`<div class=mhost style="width:${lay.w}px;height:${lay.h}px">`];
  for (const b of lay.bands)
    out.push(`<div class="mband${b.orphan ? " orphan" : ""}" style="left:${b.x}px;top:${b.y}px;width:${b.w}px;height:${b.h}px"></div>`);
  out.push(`<svg class=medges width="${lay.w}" height="${lay.h}" aria-hidden=true><defs>` +
    [["mk-start", "start"], ["mk-req", "req"], ["mk-done", "done"]].map(([id, c]) =>
      `<marker id="${id}" class="mk ${c}" orient=auto markerWidth=6 markerHeight=6 refX=3 refY=3><path d="M0 0 L6 3 L0 6 Z"></path></marker>`).join("") + `</defs>`);
  const paths = new Map();
  for (const s of lay.segs){
    if (!paths.has(s.g)) paths.set(s.g, {st: s.st, d: [], head: false, c: s.c});
    const p = paths.get(s.g);
    p.d.push(mapSegPath(s));
    if (s.head) p.head = true;
  }
  for (const [g, p] of paths){
    const c = p.c, dim = c.type === "bus" ? !!c.a.dim : !!(c.a.dim && c.b.dim);
    const mk = p.st.startsWith("req") ? (p.st.endsWith("open") ? "mk-req" : "mk-done") : "mk-start";
    const tip = c.q ? `<title>${esc((c.q.from_name || "the person") + " asked " + (c.q.to_name || "") + " (" + c.q.id + ", " + String(c.q.state || "").replace(/_/g, " ") + "): " + (c.q.text || ""))}</title>` : "";
    out.push(`<path class="${p.st}${dim ? " dim" : ""}${farLine(g) ? " far" : ""}" d="${p.d.join(" ")}"${p.head ? ` marker-end="url(#${mk})"` : ""}>${tip}</path>`);
  }
  out.push(`</svg>`);
  for (const n of lay.cards) out.push(mapCardHtml(n, sel, farCard(n.id)));
  for (const r of lay.net || []) out.push(mapNetCardHtml(Object.assign({}, r, {far: farCard(r.id)}), sel, m.now));
  for (const x of lay.ports) out.push(`<i class="mnetport${farLine(x.g) ? " far" : ""}" style="left:${x.x - 4}px;top:${x.y - 4}px"></i>`);
  for (const l of lay.labels)
    out.push(`<div class="mbandlab orphan" style="left:${l.x}px;top:${l.y}px;max-width:${l.w}px"><b>${esc(l.text)}</b><br><span>${esc(l.sub)}</span></div>`);
  for (const x of lay.extras){
    const pos = `left:${x.x}px;top:${x.y}px;width:${x.w}px;height:${x.h}px`;
    if (x.kind === "forks") out.push(`<button class=mforks data-mapforks="${esc(x.id)}" aria-expanded=${x.on} style="${pos}">${x.on ? "Hide forks" : "Show " + x.count + " fork" + (x.count === 1 ? "" : "s")}</button>`);
    else {
      const st = mapState({kind: "helper", state: x.f.state}, null);
      out.push(`<div class="mfork c-${st.cat}" style="${pos}" title="each request to a fresh evaluator runs in its own fork of the primed brief"><b>${esc(x.f.request || x.f.id)}</b> from ${esc(x.f.from || "?")}<br><span class="dot ${st.dot}"></span>${esc(st.text)}${x.f.cost != null ? " · " + esc(fmtMoney(x.f.cost)) : ""}</div>`);
    }
  }
  out.push(`</div>`);
  return out.join("");
}

// Pure: the details of the card picked.
function mapDetailHtml(n, m, clock){
  if (!n) return `<div class=mhint>Click a card for its details. Double-click one to open its conversation.</div>`;
  if (n.kind === "resource") return mapNetDetailHtml(n, m, clock);
  const parent = n.up || m.by.get(n.parent);
  const when = n.started_at ? clock(n.started_at) : "";
  const by = n.kind === "session" && !n.parent ? "you" + (when ? ", " + when : "")
    : (parent ? parent.name : n.parent ? String(n.parent).slice(0, 8) : "?") + (when ? ", " + when : "") + (n.keep ? " (outlives it)" : "");
  const where = n.kind === "relay" || n.worktree ? ["worktree " + String(n.worktree || "").split(/[\\/]/).filter(Boolean).pop(), n.branch ? "branch " + n.branch : ""]
    : [n.cwd || "", n.access === "none" ? "no checkout: its brief and attachments only" : ""];
  if (n.host) where.unshift("on " + n.host);
  const doing = n.kind === "relay" ? n.task : n.doing || n.title || "";
  const rows = [["Model", n.kind === "relay" ? [n.model && n.model + " builds", (n.reviewers || []).join(" and ") + " review"].filter(Boolean).join("; ") : [n.model, n.access ? "access " + n.access : "", n.fresh ? "fresh" : "", n.keep ? "kept" : ""].filter(Boolean).join(" · ")],
    ["Where", where.filter(Boolean).join(" · ")],
    [n.kind === "session" && n.parent && n.parent_via !== "command" ? "Forked from" : "Started by",
     by + (n.parent_via === "command" ? (n.parent_probable ? " (probably, by a command: same name, same time)" : " (by a command)") : "")],
    ["Cost", fmtMoney(n.cost)], [n.kind === "relay" ? "Task" : "Doing", doing]];
  if (n.kind === "relay"){
    const st = (n.steps || []).map(s => s.kind + (s.round ? " " + s.round : "") + (s.kind === "check" ? (s.ok ? " passed" : " failed") : s.kind === "review" ? ((s.reviewer ? " (" + s.reviewer + ")" : "") + (s.approved ? " approved" : " asked for changes")) : "")).join(" › ");
    rows.push(["Steps", st || "starting"]);
    if (n.error) rows.push(["Ended", n.error]);
  }
  const ov = (n.overlap || []).map(o => `<div class=mwarn>Changes the same file${o.files.length === 1 ? "" : "s"} as <b>${esc(o.with)}</b>: ${esc(o.files.slice(0, 6).join(", "))}${o.files.length > 6 ? " and " + (o.files.length - 6) + " more" : ""}. A merge will conflict.</div>`).join("");
  const qs = m.reqs.filter(q => q.from === n.id || q.to === n.id).sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
  const qh = qs.map(q => {
    const out = q.from === n.id;
    return `<div class=mq><div><b>${esc(q.id)}</b> <span class=mmute>${out ? "sent to " + esc(q.to_name || q.to) : "from " + esc(q.from_name || "the person")}${q.created_at ? " · " + esc(clock(q.created_at) || "") : ""}</span></div>` +
      `<div class=mqt>${esc(q.text || "")}</div><div class="mqs${q.open ? " open" : ""}">${esc(String(q.state || "").replace(/_/g, " "))}</div></div>`;
  }).join("") || `<div class=mmute>None in the last hour.</div>`;
  const forks = (n.forks || []).map(f => `<div class=mq><b>${esc(f.request || f.id)}</b> <span class=mmute>from ${esc(f.from || "?")}</span> · ${esc(mapState({kind: "helper", state: f.state}, null).text)}${f.cost != null ? " · " + esc(fmtMoney(f.cost)) : ""}</div>`).join("");
  const live = !MAP_FINAL.has(n.st.cat) && !(n.shared && n.st.cat === "idle");
  const btns = [];
  if (n.row) btns.push(["open", "Open conversation", ""]);
  if (n.kind === "relay"){ if (live) btns.push(["relay_stop", "Stop Relay", "ghost danger"]); }
  else {
    if (live && n.st.cat !== "idle") btns.push(["stop_turn", "Stop turn", "ghost"]);
    if (n.row) btns.push(["compact", "Compact", "ghost"]);
    if (n.kind === "session" ? !!n.row : n.state === "working" || n.shared) btns.push(["end", "End", "ghost danger"]);
  }
  return `<div class=mkind>${esc(mapKindWord(n))}</div><h2 class=mname>${esc(n.kind === "relay" ? n.id : n.name)}</h2>` +
    `<span class="mpill c-${n.st.cat}"><span class="dot ${n.st.dot}"></span>${esc(n.st.text)}</span>` +
    `<dl class=mdl>${rows.filter(r => r[1]).map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join("")}</dl>${ov}` +
    (forks ? `<h3 class=mh3>Forks</h3>${forks}` : "") +
    `<h3 class=mh3>Requests</h3>${qh}` + mapNetOfHtml(n, m) +
    `<div class=mbtns>${btns.map(([a, l, c]) => `<button class="sm ${c}" data-mapact="${a}">${esc(l)}</button>`).join("")}</div><div id=mapnote class=mmute></div>`;
}

// Pure: the hosts a card reaches, then what it set to run later, for its
// details ("" when neither).
function mapNetOfHtml(n, m){
  const net = m.net || {};
  const mine = (net.links || []).filter(l => l.from === n.id);
  const links = mine.filter(l => !l.sched).sort((a, b) => (b.live - a.live) || (b.last || 0) - (a.last || 0));
  const sched = mine.filter(l => l.sched).map(l => net.by && net.by.get(l.to)).filter(Boolean);
  const later = !sched.length ? "" : `<h3 class=mh3>Scheduled</h3>` + sched.map(r =>
    `<div class=mq><div><b>${esc(r.name)}</b> <span class=mqs>${esc(mapIn(m.now, r.fires_at))}${r.recurring ? " · repeats" : ""}</span></div>` +
    `<div class=mmute>${esc(r.source || "scheduled")}</div></div>`).join("");
  if (!links.length) return later;
  return later + `<h3 class=mh3>Network</h3>` + links.map(l => {
    const r = net.by && net.by.get(l.to);
    return `<div class=mq><div><b>${esc(r ? r.name : l.to)}</b> <span class="mqs${l.live ? " open" : ""}">${esc(l.live ? "open now" : mapAgo(m.now, l.last))}</span></div>` +
      `<div class=mmute>${esc(mapNetVia(l))}</div></div>`;
  }).join("");
}

// Pure: the Map Bar's foot - the sessions on their own, and the button
// that shows or hides the idle shared Helpers.
function mapFootHtml(m, all){
  const out = [];
  const alone = (m.counts.alone || 0) - ((m.aloneShown || []).length);
  if (alone > 0 && !all) out.push(esc(alone + " other session" + (alone === 1 ? " works" : "s work") + " on its own"));
  if (m.idleShared && !all)
    out.push(`<button class=tiny data-mapidle aria-pressed=${m.idleOpen}>${m.idleOpen ? "Hide idle shared Helpers"
      : esc(m.idleShared + " idle shared Helper" + (m.idleShared === 1 ? "" : "s"))}</button>`);
  return out.join(" ");
}

// Pure: the timeline - one row per card in the map's order, each run of a
// state a bar, from the first state seen (at most two hours back) to now.
function mapTimeHtml(lay, data, now, clock){
  const hist = (data && data.history) || {};
  const rows = lay.cards.filter(n => n.kind !== "more" && hist[n.id]);
  if (!rows.length) return "";
  const firsts = rows.map(n => hist[n.id].runs[0][0]);
  let start = Math.max(now - ((data && data.history_s) || 7200), Math.min(...firsts));
  start = Math.min(start, now - 600);
  const span = now - start, pct = t => Math.max(0, Math.min(100, (t - start) / span * 100));
  const depth = n => { let d = 0; for (let a = n.up; a; a = a.up) d++; return d; };
  const body = rows.map(n => {
    const h = hist[n.id], runs = h.runs;
    const bars = runs.map(([t, st], i) => {
      if (st === "idle") return "";
      const t1 = i + 1 < runs.length ? runs[i + 1][0] : Math.min(now, MAP_FINAL.has(st) ? h.seen : now);
      const l = pct(t), w = pct(t1) - l;
      if (w <= 0 && !MAP_FINAL.has(st)) return "";
      return `<i class="tl-${esc(st)}" style="left:${l.toFixed(2)}%;width:${Math.max(w, 0.4).toFixed(2)}%"></i>`;
    }).join("");
    return `<div class=tlname style="padding-left:${depth(n) * 12}px" title="${esc(n.name)}">${esc(n.kind === "relay" ? n.id : n.name)}</div><div class=tltrack>${bars}</div>`;
  }).join("");
  const step = [1, 2, 5, 10, 15, 30, 60, 120].find(s => span / 60 / s <= 6) || 120;
  const ticks = [];
  for (let t = Math.ceil(start / (step * 60)) * step * 60; t <= now; t += step * 60) ticks.push(t);
  const axis = ticks.map(t => `<span style="left:${pct(t).toFixed(2)}%">${esc(clock(t) || "")}</span>`).join("");
  return `<div class=tlhead><b>Timeline</b></div><div class=tlgrid>${body}<div></div><div class=tlaxis>${axis}</div></div>`;
}

// -- map: wherever it shows -----------------------------------------------------
// The page that shows it says whether it is showing (mapHost.shown), opens a
// card's conversation (mapHost.openSession, with the session's key) and
// shows the counts on its button or title (mapHost.counted, with the model).
const mapHost = {shown: () => false, openSession: k => {}, counted: m => {}};
let mapData = null, mapSel = null, mapTicks = 0, mapLoading = false;
const mapOpen = new Set(), mapProjects = new Map();
const mapOpts = {finished: true, focus: false, all: false, network: "active", claude: false, scheduled: true};
try { Object.assign(mapOpts, JSON.parse(localStorage.getItem("imperatorium.map") || "{}")); } catch (e) {}
// Before 2026-12-15 Network was on or off; on now starts at Active.
mapOpts.network = mapNetMode(mapOpts.network, "active");
const MAP_SUB = "how the sessions, Helpers and Relays on each task work together - click a card for its details, double-click to open its conversation";

// The view's frame, the same in both pages: the foot and the toggles, the
// map with the card picked beside it, the timeline under them. No legend of
// the lines and states, and no Back to main window in the popped-out one
// (2026-12-15, user feedback: not needed).
function mapFrameHtml(){
  return `<div id=mapbar><span id=mapfoot></span><span class=mtools>` +
    `<button class=tiny data-mapopt=finished aria-pressed=true title="also show the requests of the last hour that have ended, faded">Finished requests</button>` +
    `<button class=tiny data-mapopt=focus aria-pressed=false title="fade everything but what needs you, what it hangs from, and who it is waiting on">Focus: needs you</button>` +
    `<button class=tiny data-mapopt=all aria-pressed=false title="also show the sessions working on their own">All sessions</button>` +
    `<button class=tiny data-mapopt=network aria-pressed=true>Network</button>` +
    `<button class=tiny data-mapopt=claude aria-pressed=false title="also show Claude Code's own traffic (the model API, telemetry, sign-in), which every session has">Claude Code traffic</button>` +
    `<button class=tiny data-mapopt=scheduled aria-pressed=true title="show what each session set to run later by itself: wakeups and cron jobs">Scheduled</button>` +
    `</span></div>` +
    `<div id=mapbody><div id=mapscroll><div id=mapcanvas></div></div><aside id=mapside aria-label="the card picked"></aside></div><div id=maptime></div>`;
}

const mapClock = t => { const b = blockTime(new Date(t * 1000).toISOString(), Date.now(), timeZone); return b ? b.text : ""; };
function mapRows(){
  return sessions.map(s => ({key: pkey(s), sid: s.sessionId || key(s), state: stateOf(s), cwd: s.cwd, name: nameOf(s)}));
}
function mapBuild(){
  const m = mapModel(mapData, mapRows(), mapOpts, mapOpen);
  mapOverlaps(m.shown.filter(n => n.kind !== "more"), [...mapProjects.values()].map(p => p.d));
  return m;
}
function drawMap(){
  if (!mapHost.shown()) return;
  if (!mapData){ setHtml("#mapcanvas", `<div class=mempty>reading the sessions…</div>`); return; }
  const m = mapBuild(), lay = mapLayout(m, mapOpen);
  setHtml("#mapcanvas", mapHtml(m, lay, mapSel, mapClock));
  const n = mapSel && (lay.cards.find(c => c.id === mapSel) || (lay.net || []).find(r => r.id === mapSel));
  const note = $("#mapnote") ? $("#mapnote").textContent : "";
  setHtml("#mapside", mapDetailHtml(n || null, m, mapClock));
  if (note && $("#mapnote")) $("#mapnote").textContent = note;
  setHtml("#maptime", mapTimeHtml(lay, mapData, mapData.now || Date.now() / 1000, mapClock));
  for (const b of document.querySelectorAll("[data-mapopt=network]")){
    const w = mapNetWords(mapOpts.network, m.net.activeS);
    setText(b, w.label);
    b.title = w.tip;
  }
  for (const b of document.querySelectorAll("[data-mapopt]")){
    const opt = b.dataset.mapopt, on = opt === "network" ? mapOpts.network !== "off" : !!mapOpts[opt];
    b.classList.toggle("on", on);
    b.setAttribute("aria-pressed", on ? "true" : "false");
  }
  setHtml("#mapfoot", mapFootHtml(m, !!mapOpts.all));
  mapHost.counted(m);
}
// The projects whose lines of work the cards sit on, read again a minute
// after the last read: a task's first session's folder names its project.
async function mapLoadProjects(m){
  const now = Date.now();
  let read = false;
  for (const t of m.tasks){
    const r = t.row, cwd = r && r.cwd;
    const any = (function sub(n){ return !!n.worktree || n.kids.some(sub); })(t);
    if (!cwd || !any || (t.host)) continue;
    const had = mapProjects.get(normDir(cwd));
    if (had && now - had.at < 60000) continue;
    mapProjects.set(normDir(cwd), {at: now, d: had ? had.d : null});
    try {
      const d = await get("/api/project_changes?project=" + encodeURIComponent(cwd));
      if (d && d.ok){ mapProjects.set(normDir(cwd), {at: now, d}); read = true; }
    } catch (e) {}
  }
  return read;
}
async function loadMap(){
  if (mapLoading) return;
  mapLoading = true;
  try {
    const d = await get("/api/map");
    if (d && d.ok) mapData = d;
  } catch (e) {}
  mapLoading = false;
  if (!mapData) return;
  if (mapHost.shown()){
    drawMap();
    if (await mapLoadProjects(mapBuild())) drawMap();
  } else mapHost.counted(mapBuild());
}
// Only while the page is shown: hidden, nothing reads the map (2026-12-12).
// Not showing, it is read every 15 s for the counts on its button.
whileVisible(3000, () => { mapTicks++; if (mapHost.shown() || mapTicks % 5 === 0) loadMap(); });
setTimeout(loadMap, 1500);

// Open a card's conversation: its session's, in the main window.
function mapOpenNode(id){
  const m = mapBuild(), n = m.by.get(id);
  if (n && n.row){
    const s = sessions.find(x => pkey(x) === n.row.key);
    if (s) mapHost.openSession(key(s));
  }
}
async function mapAct(act){
  const m = mapBuild(), n = m.by.get(mapSel);
  if (!n) return;
  if (act === "open") return mapOpenNode(n.id);
  const note = t => { const el = $("#mapnote"); if (el) el.textContent = t; };
  if (act === "end"){
    const pick = await spawnDialog("End", {body: `<p>End <b>${esc(n.name)}</b>? ${n.kind === "session"
      ? "Its process ends; resume it from History." : "The Helper stops; it answers no more requests."}</p>`,
      buttons: [["go", "End", ""], ["cancel", "Cancel", "ghost"]], foot: ""});
    if (pick !== "go") return;
  }
  note("…");
  let r;
  try {
    r = act === "relay_stop" ? await post("/api/relay/stop", {id: n.id})
      : await post("/api/x/control", {target: n.id, action: act});
  } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  note(r && r.ok ? (act === "relay_stop" ? "stopping the Relay" : act.replace("_", " ") + ": done") : (r && r.error) || "refused");
  loadMap();
}
$("#mapview").addEventListener("click", e => {
  const t = e.target;
  const card = t.closest("[data-mapnode]");
  if (card){ mapSel = card.dataset.mapnode; drawMap(); return; }
  const more = t.closest("[data-mapmore]");
  if (more){ mapOpen.add("more:" + more.dataset.mapmore); drawMap(); return; }
  const idle = t.closest("[data-mapidle]");
  if (idle){ if (mapOpen.has("idle:shared")) mapOpen.delete("idle:shared"); else mapOpen.add("idle:shared"); drawMap(); return; }
  const hosts = t.closest("[data-maphosts]");
  if (hosts){ const k = "hosts:" + hosts.dataset.maphosts; if (mapOpen.has(k)) mapOpen.delete(k); else mapOpen.add(k); drawMap(); return; }
  const forks = t.closest("[data-mapforks]");
  if (forks){ const k = "forks:" + forks.dataset.mapforks; if (mapOpen.has(k)) mapOpen.delete(k); else mapOpen.add(k); drawMap(); return; }
  const opt = t.closest("[data-mapopt]");
  if (opt){
    const o = opt.dataset.mapopt;
    mapOpts[o] = o === "network" ? MAP_NETMODES[(MAP_NETMODES.indexOf(mapOpts.network) + 1) % MAP_NETMODES.length] : !mapOpts[o];
    try { localStorage.setItem("imperatorium.map", JSON.stringify(mapOpts)); } catch (e) {}
    drawMap();
    return;
  }
  const act = t.closest("[data-mapact]");
  if (act){ mapAct(act.dataset.mapact); return; }
  if (t.closest("#mapcanvas") && !t.closest("button")){ mapSel = null; drawMap(); }
});
$("#mapview").addEventListener("dblclick", e => {
  const card = e.target.closest("[data-mapnode]");
  if (card) mapOpenNode(card.dataset.mapnode);
});
