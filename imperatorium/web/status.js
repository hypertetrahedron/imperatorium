// -- the prompt being worked on --------------------------------------------
// The last thing you asked, pinned above the chat on demand, so a long turn
// can be read against what it is meant to be doing.
let currentPrompt = "", showCurrent = false, currentFolded = false;
function drawCurrent(){
  const box = $("#current");
  box.hidden = !showCurrent || tab !== "log" || view !== "session";
  $("#curbtn").textContent = showCurrent ? "Hide Current Prompt" : "Show Current Prompt";
  box.classList.toggle("fold", currentFolded);
  $("#curfold").innerHTML = currentFolded ? "&#9656;" : "&#9662;";
  const html = currentPrompt ? renderText(currentPrompt)
    : `<div class="note" style="padding:6px 0">no prompt yet in this session</div>`;
  if ($("#curbody").dataset.sig !== html){ $("#curbody").innerHTML = html; $("#curbody").dataset.sig = html; }
}

// -- the selected session, in numbers --------------------------------------
// Under the send buttons: what the tile says, plus what only the transcript
// and process tree know - background work, the prompt cache, tokens, cost.
let statusData = null, statusFor = null, statusAt = 0, statusSkew = 0, statusFolded = false;
try { statusFolded = localStorage.getItem("imperatorium.statusFolded") === "1"; } catch (e) {}

const plural = (n, word) => n + " " + word + (n === 1 ? "" : "s");

async function loadStatus(force){
  if (!selected || (current() || {}).provisional){ $("#status").hidden = true; return; }
  if (force || statusFor !== selected || Date.now() - statusAt >= 3000){
    statusAt = Date.now();
    const want = selected;
    try {
      const d = await get("/api/session_status?session=" + encodeURIComponent(want));
      if (want !== selected) return;
      statusData = d; statusFor = want;
      if (d.now) statusSkew = d.now - Date.now()/1000;
    } catch (e) {}
  }
  drawStatus();
  loadTimeline();
}

// The status bar's word for a model or mode the session has not said yet.
const NOT_YET = "not reported yet - it shows once the session reports in (its first reply at the latest)";
// The permission modes as the folded status line names them.
const MODE_WORD = {default: "default mode", acceptEdits: "accept edits", plan: "plan mode", auto: "auto mode",
  dontAsk: "don't ask", bypassPermissions: "bypass permissions"};
// The modes, in New session's order and words (launch::PERMISSION_MODES).
const MODE_LIST = [["default", "ask before edits and commands"], ["acceptEdits", "file edits without asking"],
  ["plan", "read and plan, change nothing"], ["auto", "safe actions run, risky ones are checked first"],
  ["dontAsk", "only what your allow rules permit"], ["bypassPermissions", "never ask"]];
// The modes in which a session goes on without asking anyone
// (launch::UNATTENDED_MODES).
const UNATTENDED = {bypassPermissions: "bypass", dontAsk: "don't ask", auto: "auto"};
const modeWord = m => MODE_WORD[m] || m;
// Pure: the mode session `s` runs in: its row's (its hooks), else the
// status panel's `st` (its transcript); "" not known.
function modeOf(s, st){ return (s && s.permission_mode) || (st && st.permission_mode) || ""; }
// Pure: the status bar's chip for bypass permissions, which it shows in
// place of the mode's words; "" for any other mode (2026-12-03: only in the
// status bar, by the prompt box, where people look - a chip on the tile
// could be squeezed out, and the header's repeated the status bar).
function bypassChip(mode){
  return mode === "bypassPermissions"
    ? `<span class="mchip" title="permission mode: bypass permissions - it never stops to ask you">bypass</span>` : "";
}
// Pure: what the chat says when a restart left the session in another
// mode than it ran in; "" when it is the same or either is not known.
function modeNote(was, now){
  return was && now && was !== now ? `now in ${modeWord(now)} (was ${modeWord(was)})` : "";
}
// Pure: the folded line's context: a bar filling toward the model's window,
// the share beside it, amber from CTX_HI; the tokens alone when the window
// is not known; "" when nothing is.
function ctxBar(s, st){
  const u = s.usage || {}, tokens = st.context_tokens || (s.work || {}).context_tokens, size = u.context_size;
  const pct = u.context_pct != null ? u.context_pct : tokens && size ? tokens / size * 100 : null;
  if (pct == null) return tokens ? `<span class="ctxb" title="context size">ctx ${esc(fmtTokens(tokens))}</span>` : "";
  const p = Math.max(0, Math.min(100, Math.round(pct)));
  return `<span class="ctxb${pct >= CTX_HI ? " hi" : ""}" title="${esc(`context used: ${p}%` +
    (tokens ? ` - ${fmtTokens(tokens)}${size ? " of " + fmtTokens(size) : ""} tokens` : ""))}">ctx <span class="cbar" role=meter ` +
    `aria-label="context used" aria-valuemin=0 aria-valuemax=100 aria-valuenow=${p} style="--fill:${p}%"></span> ${p}%</span>`;
}
// Pure: the MCP servers connected to the session, as a list of names, from
// its MCP task row (taskList's `mcp`).
function mcpNames(t){
  if (!t) return [];
  return (t.servers && t.servers.length ? t.servers : String(t.label || "").split(", ")).filter(Boolean);
}
// Pure: the status bar's MCP Chip, "MCP ×5" (2026-12-07, user request: it
// was the open tile's MCP Line, every name listed); a click opens the list,
// as the line did. "" with none.
function mcpChip(t){
  const names = mcpNames(t);
  if (!names.length) return "";
  return `<span class="mcpchip" data-stact="mcp" data-task="${esc(t.id)}" role=button tabindex=0 title="${
    esc("MCP servers connected to this session: " + names.join(", ") + " - click for the list")}">MCP ×${names.length}</span>`;
}
// Pure: the prompt cache's lifetime as the status panel says it - from the
// transcript for Claude, none for another model on a gateway (2026-12-23).
function cacheLife(s, model, ttl){
  if (s && s.provider && !/claude|anthropic/i.test(model || ""))
    return {word: "", tip: "prompt cache: this provider's host keeps it as long as it does and does not say; " +
      "the countdown assumes 5 minutes"};
  const word = ttl >= 3600 ? "1 h" : "5 min";
  return {word, tip: `prompt cache: ${ttl >= 3600 ? "1 hour" : "5 minute"} lifetime from the last reply ` +
    "(Settings > Providers sets it for sessions started from here)"};
}
// Pure: the panel's HTML for row `s` and its /api/session_status answer `d`;
// `mcp` is its MCP task row (taskList), or null.
function statusHtml(s, d, now, folded, mcp){
  const st = d.stat || {}, u = s.usage || {}, have = !!d.stat;
  const [dot, label] = stateOf(s);
  const cells = [], sum = [`<span class="dot ${dot}"></span>${esc(label)}`];
  // `act`: a cell that does something when clicked (data-stact). `v` is
  // text, or {html} already made safe.
  const cell = (k, v, title, cls, act) => {
    if (v === "" || v == null) return;
    cells.push(`<div class="c${act ? " act" : ""}" title="${esc(title || "")}"${
      act ? ` data-stact="${esc(act)}" role=button tabindex=0` : ""}><b>${esc(k)}</b><span class="${
      cls || ""}">${typeof v === "object" ? v.html : esc(v)}</span></div>`);
  };
  const since = s.attention_since || s.status_changed_at;
  cell("state", label + (since ? " · " + age(since) : ""), s.attention_reason || s.doing || "");
  const ag = st.agents || [], sh = st.shells || [], mo = st.monitors || [], wk = st.wakeups || [];
  if (have){
    cell("subagents", String(ag.length), ag.map(a => a.label).join("\n"), ag.length ? "hot" : "");
    cell("shells", String(sh.length), "commands it put in the background and has not seen finish\n" +
      sh.map(x => x.label).join("\n"), sh.length ? "hot" : "");
    cell("monitors", String(mo.length), mo.map(m => m.label).join("\n"), mo.length ? "hot" : "");
    if (wk.length)
      cell("wakeups", String(wk.length), "turns it scheduled for itself (ScheduleWakeup, CronCreate)\n" +
        wk.map(x => x.label).join("\n"), "hot");
    if (d.shell_processes != null)
      cell("processes", String(d.shell_processes), "shell processes running under its claude " +
        "process - commands and monitors alike, read from the process tree",
        d.shell_processes ? "hot" : "");
  }
  const c = st.cache;
  if (c && c.expires_at){
    const left = c.expires_at - now;
    // Its lifetime first (2026-12-23: Settings > Providers sets it, and this
    // is where a session shows what it got). A gateway's other models do
    // not report one: their hosts keep the cache as long as they do.
    const life = cacheLife(s, u.model || st.model_id || s.start_model || "", c.ttl);
    cell("cache", (life.word ? life.word + " · " : "") +
      (left > 0 ? `warm · ${fmtDuration(left)} left` : `cold · ${fmtDuration(-left)} ago`) +
      (c.hit != null ? ` · ${Math.round(c.hit * 100)}% hit` : ""),
      life.tip + "; a prompt after it expires re-sends the whole context at full price. " +
      "Hit is the share of the last request read from cache.", left > 0 ? "ok" : "warn");
  }
  if (u.context_pct != null || st.context_tokens)
    cell("context", [u.context_pct != null ? Math.round(u.context_pct) + "%" : "",
      st.context_tokens ? fmtTokens(st.context_tokens) + (u.context_size ? " / " + fmtTokens(u.context_size) : "") : ""
    ].filter(Boolean).join(" · "), "", u.context_pct >= 80 ? "warn" : "");
  const sp = d.spend;
  let costSaid = "";
  if (sp && sp.cost_usd != null){
    const why = s.provider
      ? "the whole session, subagents included, at " + (s.provider_label || s.provider) + "'s list prices"
      : "the whole session, subagents included, estimated at API list prices" +
        (u.cost_usd != null ? `; Claude Code reports $${u.cost_usd.toFixed(2)} for its current run` : "");
    cell("cost", "≈$" + sp.cost_usd.toFixed(2), why);
    costSaid = `<span title="${esc(why)}">≈$${sp.cost_usd.toFixed(2)}</span>`;
  } else if (u.cost_usd != null){
    cell("cost", "$" + u.cost_usd.toFixed(2), "as Claude Code reports it to the statusline, for its current run");
    costSaid = `<span title="as Claude Code reports it, for its current run">$${u.cost_usd.toFixed(2)}</span>`;
  }
  const t = (sp && sp.tokens) || st.tokens;
  if (t){
    cell("tokens", `${fmtTokens(t.input + t.cache_read + t.cache_write)} in · ${fmtTokens(t.output)} out`,
      `input ${t.input}\ncache read ${t.cache_read}\ncache write ${t.cache_write}\noutput ${t.output}` +
      (sp && sp.tokens ? "\n(the whole session, subagents included)" : "\n(this session's transcript; subagents keep their own)"));
    cell("cached", `${fmtTokens(t.cache_read)} read · ${fmtTokens(t.cache_write)} written`);
  }
  // The model and the permission mode close the folded line too (2026-11-29).
  // Before a reply or usage report names it, the model it was started on
  // (start_model); with none known yet, a muted placeholder rather than a
  // blank, which read as a broken session (2026-12-08).
  const model = shortModel(u.model || st.model_id || s.start_model || "");
  cell("model", model || "not reported yet", model ? "" : NOT_YET, model ? "" : "unk");
  if (s.provider) cell("provider", s.provider_label || s.provider, providerTip(s));
  // The mode: its hooks' word first (the transcript's lags a change), and
  // a click away from the picker that changes it (2026-12-03).
  // Bypass permissions is the chip, in place of its words.
  const mode = modeOf(s, st), chip = bypassChip(mode);
  cell("mode", chip ? {html: chip} : mode || "not reported yet", "permission mode - click to change it",
    UNATTENDED[mode] ? "warn" : mode ? "" : "unk", "mode");
  // Its MCP servers are the chip on the folded line (a click lists them)
  // and a pill on the Map (2026-12-18), not a cell here as well.
  // The folded line (2026-12-07, user request: the tile's idle time, context,
  // cost and cache countdown moved here, and its MCP servers as a count):
  // state, idle time, cost, model, context as a bar, cache countdown, MCP
  // servers, permission mode - what is looked at most, by the prompt box.
  // The panel under it says each in full.
  const idle = idleTime(s, now);
  // "working 3m", not "working · working 3m".
  if (idle && idle.text.startsWith(label + " ")) sum[0] = `<span class="dot ${dot}"></span><span title="${esc(idle.title)}">${esc(idle.text)}</span>`;
  else if (idle) sum.push(`<span title="${esc(idle.title)}">${esc(idle.text)}</span>`);
  if (costSaid) sum.push(costSaid);
  sum.push(model ? esc(model) : `<span class="unk" title="${esc(NOT_YET)}">model …</span>`);
  const cx = ctxBar(s, st);
  if (cx) sum.push(cx);
  // The cache countdown, after the context (2026-12-07, user request: moved
  // from the open tile): whenever warm, draining as a bar of its lifetime.
  // The row's figure first, else the transcript's.
  const cw = s.work && s.work.cache_expires_at ? s.work
    : c && c.expires_at ? {cache_expires_at: c.expires_at, cache_ttl: c.ttl} : null;
  const cc = workHtml(cw, now, "badge work", true, "wake");
  if (cc) sum.push(cc);
  const mc = mcpChip(mcp);
  if (mc) sum.push(mc);
  sum.push(mode ? chip || esc(modeWord(mode)) : `<span class="unk" title="${esc(NOT_YET)}">mode …</span>`);
  if (st.prompts != null) cell("prompts", st.prompts + (st.turns ? ` · ${st.turns} turns` : ""));
  if (st.last_turn_ms) cell("last turn", fmtDuration(st.last_turn_ms / 1000));
  if (st.started) cell("age", fmtDuration(now - st.started));
  if (u.api_duration_ms)
    cell("API time", fmtDuration(u.api_duration_ms / 1000) + (u.duration_ms ? " of " + fmtDuration(u.duration_ms / 1000) : ""));
  if (u.lines_added != null || u.lines_removed != null)
    cell("lines", `+${u.lines_added || 0} −${u.lines_removed || 0}`);
  if (st.compactions) cell("compactions", String(st.compactions));
  if (s.queued) cell("queued", String(s.queued));
  // How a prompt from here reaches it: the Imperatorium mod (as your own
  // words) or the session's messaging socket (as another session's message).
  if (!s.remote) cell("link", s.mod ? "mod" + (s.mod.mod_version ? " " + s.mod.mod_version : "")
                                  : s.dispatchable ? "socket" : "",
                      s.mod ? "prompts sent from this window arrive as your own words"
                            : "prompts arrive as a message from another session");
  cell("branch", st.branch || "");
  if (st.version) cell("version", st.version, "Claude Code");
  if (d.note) cell("note", d.note);
  if (d.error) cell("error", d.error, "", "warn");
  const run = [...ag.map(x => ["agent", x]), ...sh.map(x => ["shell", x]), ...mo.map(x => ["monitor", x])]
    .map(([k, x]) => `<div class="ri"><span class="k">${k}${x.foreground ? " · now" : ""}</span>${
      esc(x.label || x.id)}${x.started ? " · " + age(x.started) : ""}${
      x.expires ? " · ends in " + fmtDuration(x.expires - now) : ""}</div>`).join("");
  return `<div class="hd"><span class="sum">${sum.map(x => `<span class="si">${x}</span>`).join(" · ")}</span><span>${folded ? "&#9656;" : "&#9662;"}</span></div>` +
    `<div class="bd"><div class="grid">${cells.join("")}</div>${run ? `<div class="run">${run}</div>` : ""}</div>`;
}

function drawStatus(){
  const box = $("#status"), s = current();
  box.hidden = !s;
  if (!s) return;
  if (held("#status", drawStatus)) return;
  const d = statusFor === selected && statusData ? statusData : {};
  box.classList.toggle("fold", statusFolded);
  const mcp = taskList(s, procFor === selected ? procTasks : []).mcp;
  const html = statusHtml(s, d, Date.now() / 1000 + statusSkew, statusFolded, mcp);
  if (box.dataset.sig !== html){
    if (!box.querySelector(":scope > .bd > .bdx")){
      box.innerHTML = '<div class="hd"></div><div class="bd"><div class="bdx"></div></div>';
      box.querySelector(".bd").prepend(tlBox);
    }
    const tmp = document.createElement("div");
    tmp.innerHTML = html;
    box.querySelector(":scope > .hd").innerHTML = tmp.querySelector(".hd").innerHTML;
    box.querySelector(".bdx").innerHTML = tmp.querySelector(".bd").innerHTML;
    box.dataset.sig = html;
  }
  drawTimeline();
}
