// -- slash commands the window does itself (2026-11-22) ---------------------
// Claude Code draws some commands as pickers or panels in its terminal,
// which the window cannot drive (docs/slash-commands-terminal-gaps.md). The
// dispatcher says what each one is (slash::classify): a picker, a view or a
// window feature is done here instead; one only the terminal can do comes
// back refused with Show Window. The lists come from Claude Code itself -
// its models, effort levels and output styles (/api/claude/catalog) and the
// session's own commands, through its mod (/api/slash/commands).
let claudeCatalog = null, catalogAt = 0;
const slashLists = {};   // session key -> {at, commands}
// Settings > Providers (another page on this origin) says when a profile's
// models change: the next picker asks again instead of showing the list
// kept for 10 minutes (a model added there was missing, 2026-12-06).
try { addEventListener("storage", e => { if (e.key === "imperatorium.providers") catalogAt = 0; }); } catch (e) {}

async function loadCatalog(force){
  if (!force && claudeCatalog && Date.now() - catalogAt < 600000) return claudeCatalog;
  try {
    const r = await get("/api/claude/catalog");
    // The providers' models stand on their own: they are offered while
    // Claude Code's own list is still being asked (or could not be).
    if (r.catalog || (r.providers || []).length){
      claudeCatalog = {...(r.catalog || {models: []}), providers: r.providers || []};
      if (r.catalog) catalogAt = Date.now();
    }
  } catch (e) {}
  return claudeCatalog;
}

async function loadSlashList(k){
  const got = slashLists[k];
  if (got && Date.now() - got.at < 60000) return got.commands;
  try {
    const r = await get("/api/slash/commands?session=" + encodeURIComponent(k));
    if (r.ok){ slashLists[k] = {at: Date.now(), commands: r.commands || []}; return r.commands || []; }
  } catch (e) {}
  return got ? got.commands : [];
}

// Pure: the commands whose name or alias starts with what is typed after
// the slash, the exact one first, then by name; at most `max`.
function slashMatches(list, typed, max){
  const q = String(typed || "").toLowerCase();
  const hit = (list || []).filter(c => c.name.startsWith(q) || (c.aliases || []).some(a => a.startsWith(q)));
  hit.sort((a, b) => (b.name === q) - (a.name === q) || a.name.localeCompare(b.name));
  return hit.slice(0, max || 12);
}

// Pure: what a command will do from here, as its list entry says.
const HOW_TAG = {run: "runs here", picker: "picker here", view: "shown here", window: "window feature",
                 terminal: "terminal only", close: "use Close"};
function howTag(c){ return c.turn ? "starts a turn" : HOW_TAG[c.how] || c.how || ""; }

// Pure: the catalog's model for `current` (an id, an alias or a display
// name), else null.
function catalogModel(cat, current){
  const m = String(current || "").toLowerCase();
  if (!cat || !m) return null;
  return (cat.models || []).find(x => x.value !== "default" && [x.value, x.resolvedModel, x.displayName]
    .some(v => v && String(v).toLowerCase() === m)) ||
    (cat.models || []).find(x => x.value !== "default" && x.displayName && m.includes(String(x.displayName).toLowerCase())) || null;
}

// Pure: every model the pickers offer, grouped: Claude Code's own (the
// login) first, then each provider profile's (OpenRouter, 2026-12-02).
// Each {value, label, desc, provider, efforts}; provider "" is the login.
function modelGroups(cat){
  const groups = [{name: "", label: "Claude", models: ((cat && cat.models) || []).filter(m => m.value !== "default")
    .map(m => ({value: m.value, label: m.displayName || m.value, desc: m.description || "", provider: "",
                efforts: m.supportedEffortLevels || null}))}];
  for (const p of (cat && cat.providers) || [])
    groups.push({name: p.name, label: p.label || p.name, models: (p.models || []).map(m => ({value: m.value,
      label: m.displayName || m.value, desc: m.description || "", provider: p.name, efforts: null}))});
  return groups.filter(g => g.models.length);
}
// Pure: what picking a model on `pickProvider` does to a session on
// `sessionProvider`: "model" (/model, the same provider) or "switch" (it
// is resumed on the other provider).
function pickAction(sessionProvider, pickProvider){
  return (sessionProvider || "") === (pickProvider || "") ? "model" : "switch";
}
// Pure: whether `m` is the model a session on `provider` runs now (`cur`,
// as its usage names it).
function isCurrentModel(cat, m, cur, provider){
  if (!cur || (m.provider || "") !== (provider || "")) return false;
  if (m.value === cur) return true;
  const now = m.provider ? null : catalogModel(cat, cur);
  return !!(now && now.value === m.value);
}

// Pure: the effort levels to offer: the current model's, else every one any
// model takes, in Claude Code's order.
function effortLevels(cat, current){
  const m = catalogModel(cat, current);
  if (m && m.supportedEffortLevels) return m.supportedEffortLevels;
  const all = [];
  for (const x of (cat && cat.models) || []) for (const l of x.supportedEffortLevels || []) if (!all.includes(l)) all.push(l);
  return all.length ? all : ["low", "medium", "high", "xhigh", "max"];
}

// The pop-up the pickers and views draw in.
function openSheet(title, sub, html){
  $("#sltitle").textContent = title;
  $("#slsub").textContent = sub || "";
  $("#slashpane").innerHTML = html;
  openPopup("slash", true);
  const first = $("#slashpane").querySelector("button, select, input");
  (first || $("#slashbox [data-popclose]")).focus();
}

// Send `/name value` for the selected session, as the chat's Send would.
async function sendSlash(s, text){
  openPopup("slash", false);
  const p = addPending(key(s), text);
  let r;
  try { r = await post("/api/dispatch", {session_id: key(s), project: s.cwd, prompt: text, confirm: true, mode: "auto"}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  slashSettled(s, p, r);
}

// The answer to a slash command sent: its output, or what the window does
// in its place. True when that was not a send at all (the note goes).
function slashSettled(s, p, r){
  if (r.ok){
    p.state = "sent";
    p.note = r.via === "mod" ? (r.turn ? "started a turn in the session" : "ran in the session" + (r.pending ? " - its output follows" : "")) : "typed at its prompt";
    if (r.output) p.note += " - " + firstLine(r.output);
    if (key(s) === selected) drawLog();
    say(r.output ? firstLine(r.output) : outcome(r), key(s));
    if (r.pending && r.op) followOp(s, p, r.op);
    reloadLog();
    return false;
  }
  if (r.how && r.how !== "terminal"){
    dropPending(p.id);
    // "sending…" is over; and the caller clears the prompt box when this
    // returns, so the window feature (which may fill it in) runs after.
    say("", key(s));
    queueMicrotask(() => slashHere(s, r.how, r.what, r.name));
    return true;
  }
  p.show = !!r.show_window;
  settleSend(key(s), p, r, "sent");
  say(r.error || "refused", key(s));
  return false;
}

const firstLine = t => String(t || "").split("\n").find(l => l.trim()) || "";

// A command run through the mod whose output came after the send's wait.
async function followOp(s, p, op){
  for (let i = 0; i < 15; i++){
    await new Promise(res => setTimeout(res, 2000));
    let r;
    try { r = await get("/api/session/op?id=" + encodeURIComponent(op)); } catch (e) { continue; }
    if (!r.done) continue;
    const res = r.result || {};
    if (res.ok === false){ p.state = "failed"; p.note = res.error || "it failed"; }
    else {
      const out = res.data && res.data.text;
      p.note = "ran in the session" + (out ? " - " + firstLine(out) : "");
      if (out) say(firstLine(out), key(s));
    }
    if (key(s) === selected) drawLog();
    return;
  }
}

// What the window does for a command the dispatcher says is its own.
async function slashHere(s, how, what, name){
  if (how === "picker") return openPicker(s, what);
  if (how === "view") return openSlashView(s, what, name);
  if (how === "close") return say("to end the session use Close (its menu in the list) - it closes the terminal tab too", key(s));
  if (how === "window"){
    if (what === "history") return historyFor(s);
    if (what === "export") return exportMarkdown(s);
    if (what === "fork") return spawnFrom("fork", "window", {prompt: ""});
    if (what === "copy") return copyLastReply(s);
    if (what === "add-dir"){
      $("#prompt").value = "/add-dir "; $("#prompt").focus();
      return say("type the folder after /add-dir, then Send", key(s));
    }
  }
  say("/" + name + " is not something the window can do", key(s));
}

async function copyLastReply(s){
  const it = [...logItems].reverse().find(x => x.speaker === "claude" && !x.note &&
    (x.blocks || []).some(b => b.kind === "text"));
  const text = it ? it.blocks.filter(b => b.kind === "text").map(b => b.text).join("\n\n") : "";
  if (!text) return say("no reply to copy yet", key(s));
  say(await copyText(text) ? "copied the last reply" : "the browser would not copy it", key(s));
}

// /copy runs after the dispatcher answers, past the keypress, and Chrome can
// then hold navigator.clipboard.writeText unsettled: give it two seconds,
// then copy the old way, from a selected text box.
async function copyText(text){
  const late = new Promise((_, no) => setTimeout(() => no(new Error("late")), 2000));
  try { await Promise.race([navigator.clipboard.writeText(text), late]); return true; }
  catch (e) {
    const t = document.createElement("textarea");
    t.value = text; t.style.position = "fixed"; t.style.opacity = "0";
    document.body.appendChild(t); t.select();
    let ok = false;
    try { ok = document.execCommand("copy"); } catch (x) { ok = false; }
    t.remove(); $("#prompt").focus();
    return ok;
  }
}

// -- pickers ----
async function openPicker(s, what){
  openSheet("/" + what, "loading Claude Code's list…", "");
  const cat = await loadCatalog();
  const cur = (s.usage && s.usage.model) || "";
  const row = (value, label, desc, on, prov) => `<button class="slpick${on ? " on" : ""}" data-slval="${esc(value)}"${
    prov !== undefined ? ` data-slprov="${esc(prov)}"` : ""}>` +
    `<b>${esc(label)}</b>${on ? ' <span class="badge">now</span>' : ""}${desc ? `<small>${esc(desc)}</small>` : ""}</button>`;
  let rows = "", sub = "";
  const groups = what === "model" ? modelGroups(cat) : [];
  if (what === "model"){
    const mine = s.provider || "";
    rows = groups.map(g => (groups.length > 1 ? `<div class="slgrp">${esc(g.label)}${g.name === mine ? " \u00b7 this session" :
        " \u00b7 switches provider"}</div>` : "") +
      g.models.map(m => row(m.value, m.label, m.desc, isCurrentModel(cat, m, cur, mine), m.provider)).join("")).join("");
    sub = cur ? "now: " + cur + (s.provider ? " on " + (s.provider_label || s.provider) : "") : "";
  } else if (what === "effort"){
    rows = effortLevels(cat, cur).map(l => row(l, l, "")).join("");
    const m = catalogModel(cat, cur);
    sub = m ? (rows ? "the levels " + (m.displayName || m.value) + " takes"
                    : (m.displayName || m.value) + " takes no effort level") : "";
  } else if (what === "fast"){
    const m = catalogModel(cat, cur);
    rows = row("on", "on", "faster output on this model") + row("off", "off", "");
    sub = m && m.supportsFastMode === false ? (m.displayName || m.value) + " has no fast mode" :
      cat && cat.fast_mode ? "Claude Code started with it " + cat.fast_mode : "";
  } else if (what === "output-style"){
    rows = ((cat && cat.output_styles) || []).map(o => row(o, o, "", cat.output_style === o)).join("");
  } else if (what === "mode"){
    // The permission mode (2026-12-03): no command changes it in a running
    // session, so a pick restarts it in that mode, as a switch does.
    const now = modeOf(s, statusFor === key(s) && statusData ? statusData.stat : null);
    rows = MODE_LIST.map(([v, desc]) => row(v, modeWord(v), desc, v === now)).join("");
    sub = now ? "now: " + modeWord(now) : "its mode is not known yet";
  }
  const typed = what === "mode" ? "" : `<div class="slrow"><input id=slother placeholder="or type it: /${esc(what)} …" autocomplete=off>` +
    `<button class=sm id=slgo>Set</button></div>`;
  openSheet(what === "mode" ? "permission mode" : "/" + what, sub || (cat ? "" : "Claude Code's list is not loaded yet - type the value"),
    `<div class="slpicks">${rows || '<div class="note">nothing listed</div>'}</div>${typed}`);
  const pick = v => { if (v) sendSlash(s, "/" + what + " " + v); };
  $("#slashpane").querySelectorAll("[data-slval]").forEach(b => b.onclick = () => {
    if (what === "mode") return confirmMode(s, b.dataset.slval);
    const prov = b.dataset.slprov;
    if (what !== "model" || prov === undefined || pickAction(s.provider, prov) === "model") return pick(b.dataset.slval);
    const m = groups.flatMap(g => g.models).find(x => x.value === b.dataset.slval && x.provider === prov);
    if (m) confirmSwitch(s, m, groups, cat);
  });
  if (what === "mode") return;
  $("#slgo").onclick = () => pick($("#slother").value.trim());
  $("#slother").addEventListener("keydown", e => { if (e.key === "Enter"){ e.preventDefault(); pick($("#slother").value.trim()); } });
}

// Pure: the mode list for a switch, `now` (the session's mode) selected;
// with `now` not known, a first choice that leaves it to Claude Code.
function modeOptions(now){
  return (now ? "" : `<option value="" selected>as it resumes (its mode is not known here)</option>`) +
    MODE_LIST.map(([v, desc]) => `<option value="${esc(v)}"${v === now ? " selected" : ""}>${esc(modeWord(v))} - ${esc(desc)}</option>`).join("");
}

// Pure: what the switch sheet says of the mode: the session keeps its own
// even where the provider's sessions start in another (Settings > Providers
// > Starts in), and its effort; fast mode does not carry over.
function switchModeNote(now, providerStart, providerLabel, effort){
  const keep = now && providerStart && providerStart !== now
    ? `This session runs in ${modeWord(now)}; new ${providerLabel} sessions start in ${modeWord(providerStart)}. ` +
      `It keeps ${modeWord(now)} unless you pick another. ` : "";
  return keep + (effort ? `Its effort (${effort}) carries over` : "Its effort carries over") +
    "; fast mode does not - /fast turns it back on.";
}

// A model another provider serves (OpenRouter <-> the Claude login): the
// session is ended and resumed by id on that provider, where it ran (a tab
// or the background). The conversation carries over
// (docs/openrouter-spike.md); asked first, in the sheet, with the mode it
// resumes in - its own unless changed here (2026-12-03: a bypass session
// could come back asking, and sit unattended).
function confirmSwitch(s, m, groups, cat){
  const g = groups.find(x => x.name === m.provider);
  const to = m.provider ? (g ? g.label : m.provider) : "your Claude login";
  const bg = s.kind === "background";
  const now = modeOf(s, statusFor === key(s) && statusData ? statusData.stat : null);
  openSheet("/model", "switch provider",
    `<div class="note">${esc(m.label)} runs on ${esc(to)}. Switching ends this session's process and resumes the same ` +
    `conversation there ${bg ? "in the background" : "in a new tab"}; it remembers everything so far.` +
    (m.provider ? ` Its model calls are billed to the ${esc(to)} key, not your Claude plan.` : "") + `</div>` +
    `<div class="slrow"><label>Permission mode <select id=slmode>${modeOptions(now)}</select></label></div>` +
    `<div class="note">${esc(switchModeNote(now, providerMode(cat, m.provider), m.provider ? to : "Claude", s.effort))}</div>` +
    `<div class="note">${esc(RESTART_ASKS)}</div>` +
    `<div class="slrow"><button class=sm id=slyes>Switch to ${esc(m.label)}</button><button class=sm id=slno>Cancel</button></div>`);
  $("#slyes").onclick = () => switchSession(s, m, $("#slmode").value);
  $("#slno").onclick = () => openPopup("slash", false);
  $("#slyes").focus();
}
async function switchSession(s, m, mode){
  openPopup("slash", false);
  say("switching to " + m.label + "…", key(s));
  let r;
  try { r = await post("/api/session/switch", {session_id: key(s), model: m.value, provider: m.provider || "",
                                               permission_mode: mode || ""}, undefined, 30000); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (!r.ok && r.same_provider) return sendSlash(s, "/model " + m.value);
  say(r.ok ? "resumed on " + (r.provider_label || "Claude") + " with " + m.label + restartWords(r)
    : (r.error || "refused"), key(s));
  if (r.ok) expectNotice(s, r.expect);
}

// Pure: what a restart's reply adds to "resumed …": the mode, and a note
// when it is not the one the session ran in; a background copy's id.
function restartWords(r){
  const note = modeNote(r.was_mode, r.permission_mode);
  return (note ? ", " + note : r.permission_mode ? " in " + modeWord(r.permission_mode) : "") +
    (r.copy ? " - as a copy, " + r.copy + ": a background session keeps the options it started with" : "");
}

// A restart is a resume, and Claude Code can ask in the terminal before it
// carries on (2026-12-08): whether to resume a long, cold conversation in
// full or from a summary, a new mode's one-time warning.
const RESTART_ASKS = "Claude Code may ask something in its terminal before it carries on (resume in full or from a " +
  "summary, a new mode's warning). If its tile then says \"Waiting at its terminal?\", answer it there.";

// The mode picker's choice: the session is ended and resumed by id in that
// mode, on the same provider and model - no command changes a running
// session's mode. Asked first, in the sheet.
function confirmMode(s, mode){
  const now = modeOf(s, statusFor === key(s) && statusData ? statusData.stat : null);
  if (mode === now){ openPopup("slash", false); return say("it already runs in " + modeWord(mode), key(s)); }
  const bg = s.kind === "background";
  const asks = !!(now && UNATTENDED[now] && !UNATTENDED[mode]);
  openSheet("permission mode", "restart in " + modeWord(mode),
    `<div class="note">Changing the mode ends this session's process and resumes the same conversation ` +
    `${bg ? "in the background" : "in a new tab"}, in ${esc(modeWord(mode))}, on the same model; it remembers everything so far.` +
    (asks ? " From then on it stops and waits for you when it needs a permission, where it now goes on without asking." : "") +
    `</div><div class="note">${esc(RESTART_ASKS)}</div><div class="slrow"><button class=sm id=slyes>Restart in ${esc(modeWord(mode))}</button><button class=sm id=slno>Cancel</button></div>`);
  $("#slyes").onclick = () => changeMode(s, mode);
  $("#slno").onclick = () => openPopup("slash", false);
  $("#slyes").focus();
}
async function changeMode(s, mode){
  openPopup("slash", false);
  say("restarting in " + modeWord(mode) + "…", key(s));
  let r;
  try { r = await post("/api/session/switch", {session_id: key(s), permission_mode: mode}, undefined, 30000); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  say(r.ok ? "resumed" + restartWords(r) : (r.error || "refused"), key(s));
  if (r.ok) expectNotice(s, r.expect);
}

// Pure: what a start's or restart's terminal will ask first, as words after
// what it did; "" when nothing (2026-12-08).
function expectWords(expect){
  return expect && expect.length ? " Its terminal asks first - answer it there: " + expect.map(h => h.text).join(" ") : "";
}
// After a restart (mode or provider switch) whose terminal will ask
// something first: said in a dialog, since the session would otherwise sit
// there unseen.
function expectNotice(s, expect){
  if (expect && expect.length) notice("Answer it in its terminal", nameOf(s) + " restarted." + expectWords(expect));
}

// -- views ----
// A read through the session's mod (/api/session/op); null after saying why.
async function sessionOp(s, op, args){
  let r;
  try { r = await post("/api/session/op", {session_id: key(s), op, args: args || {}}, undefined, 15000); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (r.ok) return r.data || {};
  $("#slashpane").innerHTML = `<div class="note">${esc(r.error || "it failed")}</div>` +
    (r.no_mod ? `<button class=sm data-slshow>Show Window</button>` : "");
  const b = $("#slashpane").querySelector("[data-slshow]");
  if (b) b.onclick = () => { openPopup("slash", false); act("show"); };
  return null;
}

const pct = n => typeof n === "number" ? (Math.round(n * 10) / 10) + "%" : "-";
const kv = rows => `<table class="t">${rows.filter(r => r[1] != null && r[1] !== "").map(([k, v]) =>
  `<tr><th>${esc(k)}</th><td>${esc(v)}</td></tr>`).join("")}</table>`;

async function openSlashView(s, what, name){
  if (what === "diff"){ setTab("changes"); return say("the Changes tab is this session's diff", key(s)); }
  if (what === "tasks"){ setTab("activity"); return say("the Activity tab is this session's background work", key(s)); }
  if (what === "release-notes"){
    window.open("https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md", "_blank", "noopener");
    return say("opened Claude Code's changelog", key(s));
  }
  if (what === "help" || what === "skills") return openCommandList(s, what);
  openSheet("/" + name, "asking the session…", "");
  if (what === "context") return drawContext(s, await sessionOp(s, "context"));
  if (what === "usage") return drawUsage(s, await sessionOp(s, "usage"));
  if (what === "status") return drawStatusView(s, await sessionOp(s, "status"));
  if (what === "hooks" || what === "permissions") return drawSettingsView(s, what, await sessionOp(s, "settings"));
  if (what === "config") return drawConfig(s, await sessionOp(s, "config"));
}

function drawContext(s, d){
  if (!d) return;
  const c = d.context || {}, b = d.breakdown;
  $("#slsub").textContent = (b && b.model ? b.model + " · " : "") + "estimated, as /context counts it";
  let html = `<div class="slbar"><i style="width:${Math.min(100, c.percent || 0)}%"></i></div>` +
    kv([["used", pct(c.percent)], ["tokens", c.tokens != null ? fmtTokens(c.tokens) + " of " + fmtTokens(c.window) : null]]);
  if (b && b.categories){
    html += `<table class="t"><tr><th>what</th><th>tokens</th><th>share</th></tr>${b.categories.map(x =>
      `<tr><td>${esc(x.name)}${x.isDeferred && !/deferred/i.test(x.name) ? " <small>(deferred)</small>" : ""}</td><td class="n">${fmtTokens(x.tokens)}</td><td class="n">${
        b.maxTokens ? pct(100 * x.tokens / b.maxTokens) : ""}</td></tr>`).join("")}</table>`;
  }
  if (b && (b.memoryFiles || []).length){
    html += `<h4>Memory files</h4><table class="t">${b.memoryFiles.map(f =>
      `<tr><td>${esc(f.path || f.name || "")}</td><td class="n">${fmtTokens(f.tokens || 0)}</td></tr>`).join("")}</table>`;
  }
  if (b && (b.mcpTools || []).length){
    const by = {};
    for (const t of b.mcpTools) { const k = t.serverName || t.server || "mcp"; by[k] = (by[k] || 0) + (t.tokens || 0); }
    html += `<h4>MCP tools</h4><table class="t">${Object.entries(by).map(([k, n]) =>
      `<tr><td>${esc(k)}</td><td class="n">${fmtTokens(n)}</td></tr>`).join("")}</table>`;
  }
  $("#slashpane").innerHTML = html;
}

function drawUsage(s, d){
  if (!d) return;
  const c = d.context || {};
  $("#slsub").textContent = d.model || "";
  const limits = (d.rateLimits || []).map(w => [w.kind.replace(/_/g, " "), pct(w.percentUsed) +
    (w.resetsAt ? " · resets " + new Date(w.resetsAt).toLocaleString() : "")]);
  $("#slashpane").innerHTML = kv([["cost so far", d.cost && typeof d.cost.usd === "number" ? "$" + d.cost.usd.toFixed(2) : null],
    ["context", pct(c.percent)], ...limits]) +
    `<button class=sm data-slins>Insights - cost across sessions</button>`;
  $("#slashpane [data-slins]").onclick = () => openPopup("insights", true);
}

function drawStatusView(s, d){
  if (!d) return;
  const v = d.version || {}, id = d.identity || {}, repo = d.repo || {};
  $("#slsub").textContent = "Claude Code " + (v.version || "");
  $("#slashpane").innerHTML = kv([["version", v.version], ["built", v.builtAt], ["model", d.model],
    ["directory", d.cwd], ["project root", d.root !== d.cwd ? d.root : null],
    ["repository", repo.name || repo.url || repo.root || null], ["signed in", [id.kind, id.email, id.organizationType].filter(Boolean).join(" · ")],
    ["drawn on", (d.surfaces || []).join(", ")], ["MCP servers", (d.mcp_servers || []).join(", ") || "none"],
    ["Imperatorium mod", d.mod_version]]);
}

function drawSettingsView(s, what, d){
  if (!d) return;
  let html = "";
  if (what === "permissions"){
    const p = d.permissions || {};
    $("#slsub").textContent = "merged over every settings file" + (p.defaultMode ? " · default mode " + p.defaultMode : "");
    // The mode it runs in now, and the picker that changes it (2026-12-03).
    const now = modeOf(s, statusFor === key(s) && statusData ? statusData.stat : null);
    html += `<div class="slrow">this session runs in <b>${esc(now ? modeWord(now) : "a mode not known yet")}</b>` +
      `<button class=sm data-slmode>Change mode…</button></div>`;
    for (const k of ["allow", "ask", "deny"]){
      const list = p[k] || [];
      html += `<h4>${k}</h4>` + (list.length ? `<ul class="sllist">${list.map(r => `<li><code>${esc(r)}</code></li>`).join("")}</ul>` : `<div class="note">none</div>`);
    }
    if ((p.additionalDirectories || []).length) html += `<h4>extra folders</h4><ul class="sllist">${p.additionalDirectories.map(r => `<li><code>${esc(r)}</code></li>`).join("")}</ul>`;
  } else {
    const h = d.hooks || {};
    $("#slsub").textContent = "merged over every settings file";
    const evs = Object.keys(h);
    if (!evs.length) html = `<div class="note">no hooks</div>`;
    for (const ev of evs){
      html += `<h4>${esc(ev)}</h4><ul class="sllist">`;
      for (const m of h[ev] || []) for (const x of m.hooks || [])
        html += `<li>${m.matcher ? `<b>${esc(m.matcher)}</b> ` : ""}<code>${esc(x.command || x.url || x.type || "")}</code></li>`;
      html += `</ul>`;
    }
  }
  $("#slashpane").innerHTML = html + `<div class="note">change these in the settings files, or with /${what} in the terminal</div>`;
  const b = $("#slashpane").querySelector("[data-slmode]");
  if (b) b.onclick = () => openPicker(s, "mode");
}

// /config as a form: each row the menu would draw, changed as if there.
function drawConfig(s, d){
  if (!d) return;
  const rows = d.rows || [];
  $("#slsub").textContent = rows.length + " settings, as the /config menu has them";
  const input = (r, i) => {
    const dis = r.isLocked ? " disabled" : "";
    if (r.kind === "boolean") return `<input type=checkbox data-ci="${i}"${r.value ? " checked" : ""}${dis}>`;
    if (r.kind === "choice") return `<select data-ci="${i}"${dis}>${(r.options || []).map(o =>
      `<option${String(o) === String(r.value) ? " selected" : ""}>${esc(o)}</option>`).join("")}</select>`;
    return `<input data-ci="${i}" value="${esc(Array.isArray(r.value) ? r.value.join(", ") : r.value)}"${
      r.kind === "number" ? " inputmode=decimal" : ""}${dis}>`;
  };
  $("#slashpane").innerHTML = `<table class="t slcfg">${rows.map((r, i) =>
    `<tr><th>${esc(r.label || r.key)}${r.description ? `<small>${esc(r.description)}</small>` : ""}</th><td>${input(r, i)}${
      r.isLocked ? ' <small>set by your organization</small>' : ""}<span class="slsaid" data-cs="${i}"></span></td></tr>`).join("")}</table>`;
  $("#slashpane").querySelectorAll("[data-ci]").forEach(el => el.addEventListener("change", async () => {
    const r = rows[+el.dataset.ci];
    let value = r.kind === "boolean" ? el.checked : r.kind === "number" ? Number(el.value) : el.value;
    if (Array.isArray(r.value) && r.kind === "text") value = el.value.split(",").map(x => x.trim()).filter(Boolean);
    const said = $(`#slashpane [data-cs="${el.dataset.ci}"]`);
    said.textContent = " saving…";
    let got;
    try { got = await post("/api/session/op", {session_id: key(s), op: "config_set", args: {key: r.key, value}}, undefined, 15000); }
    catch (e) { got = {ok: false, error: "the dispatcher did not answer"}; }
    said.textContent = got.ok ? " saved" : " " + (got.error || "refused");
    said.classList.toggle("fail", !got.ok);
    if (got.ok) r.value = value;
  }));
}

// /help and /skills: the session's commands and what each does from here.
async function openCommandList(s, what){
  openSheet(what === "skills" ? "Skills" : "Slash commands", "loading…", "");
  let list = await loadSlashList(key(s));
  if (what === "skills") list = list.filter(c => c.source && c.source !== "builtin");
  $("#slsub").textContent = list.length + (what === "skills" ? " from plugins, skills and MCP" : " commands") +
    " - click one, or choose with Up and Down and press Enter, to put it in the prompt box";
  $("#slashpane").innerHTML = `<input id=slfilter placeholder="filter…" autocomplete=off><table class="t slcmds">${list.map(c =>
    `<tr data-slcmd="${esc(c.name)}"><td><code>/${esc(c.name)}</code>${c.argumentHint ? ` <small>${esc(c.argumentHint)}</small>` : ""}</td>` +
    `<td>${esc(c.description || "")}</td><td><span class="sltag ${esc(c.how)}">${esc(howTag(c))}</span></td></tr>`).join("")}</table>`;
  $("#slfilter").addEventListener("input", () => {
    const q = $("#slfilter").value.toLowerCase();
    $("#slashpane").querySelectorAll("[data-slcmd]").forEach(tr => tr.hidden = q && !tr.textContent.toLowerCase().includes(q));
    slcSel = 0; drawSlcSel();
  });
  $("#slashpane").querySelectorAll("[data-slcmd]").forEach(tr => tr.onclick = () => {
    openPopup("slash", false);
    $("#prompt").value = "/" + tr.dataset.slcmd + " "; $("#prompt").focus(); noteDraft();
  });
  slcSel = 0; drawSlcSel();
  $("#slfilter").focus();
}
// The chosen row of /help and /skills: Up and Down in the filter box move
// it, wrapping, and Enter takes it (2026-12-07).
let slcSel = 0;
function drawSlcSel(){
  const rows = arrowItems($("#slashpane"), "tr[data-slcmd]");
  slcSel = rows.length ? Math.min(slcSel, rows.length - 1) : 0;
  rows.forEach((r, i) => r.classList.toggle("on", i === slcSel));
  if (rows[slcSel]) rows[slcSel].scrollIntoView({block: "nearest"});
}
// The sheet the pickers and views draw in, from the keyboard (2026-12-07,
// user request): Up and Down move through its choices, fields and buttons,
// wrapping; Left and Right between buttons; a select keeps its own arrows.
$("#slashbox").addEventListener("keydown", e => {
  if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const t = e.target, pane = $("#slashpane");
  if (!pane.contains(t)) return;
  const v = e.key === "ArrowDown" || e.key === "ArrowUp", h = e.key === "ArrowLeft" || e.key === "ArrowRight";
  if (t.id === "slfilter"){
    if (!v && e.key !== "Enter") return;
    e.preventDefault();
    const rows = arrowItems(pane, "tr[data-slcmd]");
    if (e.key === "Enter"){ if (rows[slcSel]) rows[slcSel].click(); return; }
    slcSel = wrapStep(slcSel, e.key === "ArrowDown" ? 1 : -1, rows.length);
    drawSlcSel();
    return;
  }
  if (!v && !h) return;
  if (t.tagName === "SELECT" || t.tagName === "TEXTAREA" || (h && t.tagName !== "BUTTON")) return;
  const items = arrowItems(pane, "button, input:not([type=hidden]), select");
  if (!items.length) return;
  e.preventDefault();
  items[wrapStep(items.indexOf(t), e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : -1, items.length)].focus();
});

// -- the prompt box's list ----
// Typing a slash at the start of the box lists the session's commands that
// match, each with what it does from here. Tab or a click completes one;
// Enter completes one only while what is typed is not a whole command yet.
let slashSel = 0, slashShown = [];
async function drawSlashList(){
  const box = $("#slashlist"), v = $("#prompt").value, s = current();
  const m = /^\/([a-z0-9_:-]*)$/i.exec(v);
  if (!m || !s || view === "fleet" || view === "constellation"){ box.hidden = true; slashShown = []; return; }
  const list = await loadSlashList(key(s));
  if ($("#prompt").value !== v) return;
  slashShown = slashMatches(list, m[1], 12);
  if (!slashShown.length){ box.hidden = true; return; }
  slashSel = Math.min(slashSel, slashShown.length - 1);
  box.innerHTML = slashShown.map((c, i) => `<div class="slopt${i === slashSel ? " on" : ""}" data-sli="${i}">` +
    `<code>/${esc(c.name)}</code>${c.argumentHint ? ` <small>${esc(c.argumentHint)}</small>` : ""}` +
    `<span class="sldesc">${esc(c.description || "")}</span><span class="sltag ${esc(c.how)}">${esc(howTag(c))}</span></div>`).join("");
  box.hidden = false;
}
function completeSlash(i){
  const c = slashShown[i];
  if (!c) return;
  $("#prompt").value = "/" + c.name + (c.argumentHint || c.how === "run" ? " " : "");
  $("#slashlist").hidden = true; slashShown = [];
  $("#prompt").focus(); noteDraft();
}
// Pure: whether a key in the prompt box belongs to the list: true to
// complete, "move" to move the selection, "close", or false.
function slashKey(open, typed, names, key){
  if (!open) return false;
  if (key === "Escape") return "close";
  if (key === "ArrowDown" || key === "ArrowUp") return "move";
  if (key === "Tab") return true;
  if (key === "Enter") return !names.includes(String(typed).slice(1).toLowerCase());
  return false;
}

