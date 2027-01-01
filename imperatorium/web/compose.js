// -- notes in the chat --------------------------------------------------------
// What the window is doing about a session, shown at the end of its chat
// until it is done: closing it, or (for a session still starting) loading.
const chatNotes = {};   // session key -> [{id, text, state}]
let noteSeq = 0;
function addNote(k, text, state){
  const n = {id: ++noteSeq, k, text, state: state || "working"};
  (chatNotes[k] || (chatNotes[k] = [])).push(n);
  if (k === selected){ logFollow = true; drawLog(); }
  return n;
}
function setNote(n, text, state){
  n.text = text; if (state) n.state = state;
  if (n.k === selected) drawLog();
}
function dropNote(n){
  if (chatNotes[n.k]) chatNotes[n.k] = chatNotes[n.k].filter(x => x.id !== n.id);
  if (n.k === selected) drawLog();
}
function noteHtml(n){
  return `<div class="turn sys wnote ${esc(n.state)}" data-note="${n.id}"><div class="who">Imperatorium${
    n.state === "working" ? `<span class="pnote">working…</span>` : ""}</div>${renderText(n.text)}</div>`;
}

// -- export as Markdown ------------------------------------------------------
// Pure: a conversation's items as Markdown - each prompt and reply under a
// heading, tool calls as a list under the reply that made them (a failed
// one with its error's first line), thinking and successful results left
// out; Claude Code's own notes in italics. `meta` heads the file.
function convMarkdown(items, meta){
  const out = [`# ${meta.name || "Conversation"}`, ""];
  if (meta.cwd || meta.id) out.push([meta.cwd && "`" + meta.cwd + "`", meta.id && "session `" + meta.id + "`"]
    .filter(Boolean).join(" · "), "");
  const failed = new Map();
  for (const it of items) for (const b of it.blocks || [])
    if (b.kind === "result" && b.is_error && b.id) failed.set(b.id, String(b.text || "").split("\n")[0].slice(0, 200));
  // A slash command as Claude Code records it (<command-name>/clear</...>
  // <command-args>x</...>) reads as `/clear x`; its other tags go.
  const plain = t => {
    const name = /<command-name>([\s\S]*?)<\/command-name>/.exec(t);
    if (name){
      const args = (/<command-args>([\s\S]*?)<\/command-args>/.exec(t) || [])[1] || "";
      return "`" + (name[1].trim() + " " + args.trim()).trim() + "`";
    }
    return t.replace(/<\/?(command-[a-z]+|local-command-[a-z]+)>/g, "").trim();
  };
  let last = "";
  for (const it of items){
    const who = it.note ? "note" : it.speaker === "you" ? "You" : it.speaker === "peer" ? (it.from || SPEAKER.peer)
      : SPEAKER[it.speaker] || it.speaker || it.role || "";
    // In the order they came: a reply's text and its tool calls interleave.
    const parts = [];
    for (const b of it.blocks || []){
      if (b.kind === "text" && plain(String(b.text || ""))) parts.push({text: plain(String(b.text))});
      else if (b.kind === "tool"){
        const err = b.id && failed.get(b.id);
        parts.push({tool: "- `" + (b.name || "tool") + "`" + (b.summary ? " " + String(b.summary).replace(/\s+/g, " ").slice(0, 200) : "") +
          (err ? " - **failed:** " + err : "")});
      }
    }
    if (!parts.length) continue;
    if (who === "note"){ out.push("_" + parts.map(p => p.text || "").join(" ").replace(/\s+/g, " ").trim() + "_", ""); continue; }
    // A heading when the speaker changes: a reply's steps stay under one.
    if (who !== last){ out.push(`## ${who}`, ""); last = who; }
    // A run of tool calls is one list; text is its own paragraph.
    parts.forEach((p, i) => {
      if (p.text) out.push(p.text, "");
      else { out.push(p.tool); if (!parts[i + 1] || !parts[i + 1].tool) out.push(""); }
    });
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}
// The file's name: the session's name, made safe for any file system.
const mdName = s => (nameOf(s).replace(/[^\w.-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 80) || "conversation") + ".md";
async function exportMarkdown(s){
  let data;
  try { data = await get("/api/conversation?session=" + encodeURIComponent(key(s))); }
  catch (e) { say("could not read the conversation", key(s)); return; }
  if (!data.items || !data.items.length){ say(data.error || "nothing to export", key(s)); return; }
  const md = convMarkdown(data.items, {name: nameOf(s), cwd: s.cwd, id: key(s)});
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([md], {type: "text/markdown;charset=utf-8"}));
  a.download = mdName(s);
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  say("saved " + a.download + " (" + data.items.length + " turns)", key(s));
}

// -- resume, fork --------------------------------------------------------
async function act(what){
  const s = current();
  if (!s) return;
  if (what === "copy"){
    try { await navigator.clipboard.writeText(s.resume_command + (s.cwd ? "" : "")); $("#say").textContent = "copied: " + s.resume_command; }
    catch (e) { $("#say").textContent = s.resume_command; }
    return;
  }
  if (what === "markdown"){ exportMarkdown(s); return; }
  if (what === "editor"){
    const r = await post("/api/open_path", {path: s.cwd, session_id: key(s), editor: true});
    say(r.ok ? (r.how === "edit" ? "opened in the editor: " : "opened: ") + (r.path || s.cwd) : (r.error || "could not open it"), key(s));
    return;
  }
  if (what === "mergeback") return finishWorktree(s, "merge", s.cwd);
  if (what === "show"){
    const r = await post("/api/focus", {session_id: key(s)});
    say(r.ok ? (r.note || "raised its window") : (r.error || "refused"), key(s));
    return;
  }
  if (what === "new") return spawnFrom("new", "window", {prompt: ""});
  const [kind, where] = what.split("-");
  if (kind === "resume" || kind === "fork") return spawnFrom(kind, where);
}

// -- new sessions -------------------------------------------------------------
// Every way the window starts another session (2026-11-22): the Send menu's
// four options, the New session dialog, Resume and Fork. The dispatcher
// decides where it runs (POST /api/spawn with plan: the main folder, or a
// worktree when another session is already working there - crate::spawn),
// this asks first when a worktree is to be made (unless Settings >
// Worktrees says not to) or when there is something to warn about, then
// starts it.

const SPAWN_TITLE = {
  "new window": "New session", "fork window": "New session with context",
  "new background": "New background session", "fork background": "New background session with context",
  "resume window": "Resume", "resume background": "Resume in the background",
};

// Pure: what the dialog says and offers for plan `p` (from /api/spawn with
// plan), or null when there is nothing to ask. `confirm` is the
// worktrees.confirm setting.
function spawnAsk(p, confirm){
  const tree = p.placement === "worktree", warn = p.warning || "", expect = p.expect || [];
  if (!(tree && confirm) && !warn && !expect.length) return null;
  const n = p.dirty_count || 0, files = (p.dirty || []).map(f => `<code>${esc(f)}</code>`).join(", ") +
    (n > (p.dirty || []).length ? ` and ${n - p.dirty.length} more` : "");
  const lines = [], buttons = [];
  const where = `<code>${esc(p.folder)}</code>`;
  if (tree){
    lines.push(`<p>${p.kind === "new" ? "Another session is running in" : p.parent_live && !p.occupied
      ? "The session it comes from is still running in" : "Another session is running in"} ${where}, so this one gets a ` +
      `<b>git worktree</b> of its own: a new folder under <code>.claude/worktrees</code> on a new branch, made from what ` +
      `that folder has checked out. Its edits stay apart from the other session's until you merge the branch back ` +
      `(the Worktrees tab).</p>`);
    if (p.kind === "new" && n) lines.push(`<p class="sbmute">${n} uncommitted file(s) in that folder will not be in the ` +
      `worktree - it starts from the last commit.</p>`);
  }
  if (p.mid_turn) lines.push(`<p>It is mid-turn, so the new session starts from the end of its <b>last finished turn</b>` +
    (p.where === "window" ? " - its first message runs here first, and the tab opens when that turn ends." : ".") + `</p>`);
  if (warn === "dirty"){
    lines.push(`<p class="sbwarn"><b>${n} uncommitted file(s)</b> in ${where}: ${files}.</p>` +
      `<p>A worktree starts from the last commit, so the new session would remember changes its folder does not have. ` +
      `<b>Copy and continue</b> puts them in the worktree too: the changes then exist in both places, and merging the ` +
      `branch back later may conflict - you resolve that yourself.</p>`);
    buttons.push(["copy", "Copy changes and continue", ""], ["nocontext", "Start without context", "ghost"]);
  } else if (warn === "behind"){
    lines.push(`<p class="sbwarn"><b>${n} uncommitted file(s)</b> it left in ${where} stay there: ${files}. ` +
      `Its worktree starts from the last commit.</p>`);
    buttons.push(["tree", "Resume in a worktree", ""]);
  } else if (warn === "shared"){
    lines.push(`<p class="sbwarn">${where} is not a git repository, so it cannot have a worktree: both sessions will ` +
      `work in the same folder and may change the same files.</p>`);
    buttons.push(["here", "Start anyway", ""]);
  } else if (warn === "refused"){
    // A repository git will not work in (another account's, 2026-12-03):
    // git's own reason, not "not a git repository".
    lines.push(`<p class="sbwarn">${where} is a git repository, but git would not work in it, so it cannot have a ` +
      `worktree: both sessions will work in the same folder and may change the same files.</p>` +
      `<p class="sbmute">${esc(p.reason || "")}</p>`);
    buttons.push(["here", "Start anyway", ""]);
  } else if (tree){
    buttons.push(["tree", "Create worktree", ""]);
  }
  // What its terminal will ask before it runs (2026-12-08): said here, since
  // the window cannot show it and the session would only seem stuck.
  if (expect.length){
    lines.push(expectHtml(expect, p.where));
    if (!buttons.length) buttons.push(["start", "Start it", ""]);
  }
  if (tree) buttons.push(["here", "Use the same folder", "ghost"]);
  buttons.push(["cancel", "Cancel", "ghost"]);
  return {body: lines.join(""), buttons, foot: tree && confirm
    ? "Turn this question off in Settings > Worktrees. Warnings about uncommitted files still show." : ""};
}

// Pure: the dialogs Claude Code will show in a session's terminal before it
// runs (preflight hints, `where` the session's), as the start dialog says
// them.
function expectHtml(expect, where){
  return `<p class="sbwarn"><b>Claude Code will ask in its terminal first.</b> The window cannot show it: switch to the ` +
    `session's terminal tab to answer, or it waits there.</p><ul class="expect">` +
    expect.map(h => `<li>${esc(h.text)}</li>`).join("") + `</ul>` +
    (where === "background" ? `<p class="sbmute">A background session has no terminal to answer in, so it may not ` +
      `start: start it in a tab instead.</p>` : "");
}

async function worktreeConfirm(){
  try {
    const s = await get("/api/settings");
    const f = (s.fields || []).find(x => x.key === "worktrees.confirm");
    return !f || f.value !== false;
  } catch (e) { return true; }
}

// Pure: the status line once it started.
function spawnOutcome(r){
  const at = r.placement === "worktree" ? " in a new worktree (" + (r.branch || "") + ")" : "";
  if (r.first_turn === "headless") return (r.where === "window"
    ? "its first message is running" + at + "; the tab opens when that turn ends"
    : "started in the background" + at + " from the end of the last finished turn");
  if (r.where === "background") return "started in the background" + at + (r.bg_id ? " · " + r.bg_id : "");
  return (r.kind === "resume" ? "resumed" : "opened a new session") + at +
    (r.terminal === "console" ? " in a console window (no Windows Terminal found)" : "") + " - selecting it once it starts";
}

// -- a session on its way (2026-11-23) ----------------------------------------
// Starting one takes seconds - a tab to open, `claude --bg` to return, the
// process to report in - and nothing showed meanwhile. Now a provisional
// tile stands in for it at once, its chat saying it is loading. It gives way
// to the real session when that shows up on the board; if the start is
// refused, or nothing shows up in time, it goes and a dialog says why.
let provisional = [], provSeq = 0;
const PROV_MS = 90000, PROV_HEADLESS_MS = 15 * 60000;
// `o`: name, cwd, where, from (the session to go back to), text.
function provAdd(o, show){
  const p = {sessionId: "starting-" + (++provSeq), provisional: true, name: o.name, cwd: o.cwd || "",
    kind: o.where === "background" ? "background" : "interactive", status: "", from: o.from || null,
    until: 0, match: null};
  provisional.push(p);
  p.note = addNote(p.sessionId, o.text);
  sessions = sessions.concat([p]);
  if (show) select(p.sessionId); else drawSessions();
  return p;
}
// Pure: whether row `s` is the session provisional `p` became - by the id
// the dispatcher gave, or a background one by the short id `claude --bg`
// printed.
function provMatches(p, s){
  const m = p.match;
  if (!m || s.provisional) return false;
  if (m.id && key(s) === m.id) return true;
  return !!m.bg && (s.id === m.bg || String(s.sessionId || "").startsWith(m.bg));
}
// Pure: what becomes of each provisional given the board's `list` at `now`:
// {keep, found: [[p, row]], late: [p]}.
function provSort(provs, list, now){
  const keep = [], found = [], late = [];
  for (const p of provs){
    const real = p.match && list.find(s => provMatches(p, s));
    if (real) found.push([p, real]);
    else if (p.until && now > p.until) late.push(p);
    else keep.push(p);
  }
  return {keep, found, late};
}
function provGone(p){
  provisional = provisional.filter(x => x !== p);
  sessions = sessions.filter(x => x !== p);
  delete chatNotes[p.sessionId];
  if (selected === p.sessionId){
    const back = p.from && sessions.find(x => key(x) === p.from);
    if (back) select(key(back)); else { selected = null; drawSessions(); }
  } else drawSessions();
}
const PROV_WAIT_MS = 15000;
// Pure: mark provisional `p` as waiting at its terminal once it has had
// PROV_WAIT_MS to show up (window sessions only: a background one has no
// terminal to wait at).
function provWaiting(p, now){
  if (!p.terminal_wait && p.started && p.kind !== "background" && now - p.started > PROV_WAIT_MS)
    p.terminal_wait = {since: p.started / 1000, hints: p.expect || []};
  return p;
}
function provFailed(p, why){
  provGone(p);
  notice("Could not start " + p.name, why);
}
// The board's new list, with the provisionals still waiting after it.
function provSweep(list){
  const {keep, found, late} = provSort(provisional, list, Date.now());
  provisional = keep;
  // Not listed after a while: Claude Code writes nothing before a startup
  // question (folder trust...) is answered (seen live 2026-12-08), so the
  // tile says where it waits instead of "starting…".
  for (const p of keep) provWaiting(p, Date.now());
  // The one the person started is shown - a background one too, once it
  // is listed - unless they picked another session meanwhile.
  for (const [p, real] of found){
    delete chatNotes[p.sessionId];
    if (selected === p.sessionId || ("stay" in p && stayed(p.stay))) selected = key(real);
  }
  for (const p of late){
    delete chatNotes[p.sessionId];
    if (selected === p.sessionId) selected = p.from;
    notice("Could not start " + p.name, "It did not show up within " + Math.round((p.until - p.started) / 1000) +
      " seconds. If its terminal is waiting for you (a trust question, a sign-in), it appears once that is answered.");
  }
  return keep;
}
// A yes-or-no question in the window's own dialog, centred (2026-11-29): the
// browser's confirm() was drawn at the top of the window, out of the way.
// Resolves true only for the yes button; Esc, a click outside or Cancel is no.
async function askYes(title, text, yes, cls){
  return await spawnDialog(title, {body: `<p>${esc(text)}</p>`,
    buttons: [["yes", yes || "OK", cls || ""], ["cancel", "Cancel", "ghost"]], foot: ""}) === "yes";
}
// A popup with one button: something went wrong that should not go unseen.
function notice(title, text){
  return spawnDialog(title, {body: `<p>${esc(text)}</p>`, buttons: [["ok", "OK", ""]], foot: ""});
}

// kind: new | fork | resume; where: window | background. `o`: session_id
// (default: the selected session), cwd, prompt (default: the prompt box),
// and the New session dialog's permission_mode, model, effort.
async function spawnFrom(kind, where, o = {}){
  const s = current();
  const sid = o.session_id !== undefined ? o.session_id : (s ? key(s) : null);
  const k = s ? key(s) : undefined;
  const fromBox = o.prompt === undefined;
  const text = fromBox ? $("#prompt").value.trim() : o.prompt;
  // A background session with nothing to do starts idle and waits for its
  // first message (2026-11-23: `claude --bg` needs no prompt).
  // A new session the Send menu starts takes the mode New session last
  // started one in, as the dialog would (2026-12-03): not Claude Code's
  // default here and the dialog's there. A resume or fork names none: it
  // carries on in its parent's (crate::spawn::start_mode).
  const mode = o.permission_mode !== undefined ? o.permission_mode : kind === "new" ? rememberedMode() : undefined;
  const body = {kind, where, session_id: sid, cwd: o.cwd || null, prompt: text,
    permission_mode: mode, model: o.model, effort: o.effort, provider: o.provider};
  const title = SPAWN_TITLE[kind + " " + where] || "New session";
  say("checking where it would run…", k);
  const plan = await post("/api/spawn", {...body, plan: true});
  if (!plan.ok){ say(plan.error || "refused", k); return plan; }
  const ask = spawnAsk(plan, plan.placement === "worktree" ? await worktreeConfirm() : false);
  let choice = "tree";
  if (ask){
    choice = await spawnDialog(title, ask);
    if (choice === "cancel"){ say("not started", k); return {ok: false}; }
    if (choice === "nocontext") return spawnFrom("new", where, o);
  }
  say("starting…", k);
  // A tile for it at once - unless it is a resume of one already listed,
  // whose own chat says so. A window session is shown as it loads; a
  // background one is only listed, as it will be once it starts.
  const listed = kind === "resume" && sessions.find(x => !x.provisional && key(x) === sid);
  const there = placeName(plan.folder || o.cwd || (s && s.cwd) || "");
  const loading = (kind === "resume" ? "Resuming this session" : kind === "fork" ? "Starting a new session with this one's context"
    : "Starting a new session") + (where === "background" ? " in the background" : "") + " in " + there + "… it is loading.";
  const note = listed ? addNote(sid, loading) : null;
  const p = listed ? null : provAdd({name: (kind === "resume" ? "resuming " : "new session · ") + there,
    cwd: plan.folder || o.cwd, where, from: k, text: loading}, where === "window" || kind === "resume");
  // What is on screen now: if the person picks another session before this
  // one shows up, it is not switched to (2027-01-01).
  const stay = selected;
  if (p) p.stay = stay;
  let r;
  try { r = await post("/api/spawn", {...body, worktree: choice !== "here", copy: choice === "copy"}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (note) dropNote(note);
  if (!r.ok){
    if (p) provFailed(p, r.error || "refused"); else notice("Could not start it", r.error || "refused");
    say(r.error || "refused", k);
    return r;
  }
  if (fromBox && text) clearPrompt(k, text);
  if (r.session_id && (r.where === "window" || kind === "resume")) follow(r.session_id, stay);
  if (p){
    p.match = {id: r.session_id || null, bg: r.bg_id || null};
    p.started = Date.now();
    p.until = p.started + (r.first_turn === "headless" ? PROV_HEADLESS_MS : PROV_MS);
    p.expect = r.expect || [];
    if (!p.match.id && !p.match.bg) provGone(p);   // nothing to know it by: the board will list it
    else setNote(p.note, loading.replace(/… it is loading\.$/, "") + ": " + spawnOutcome(r) + "." + expectWords(r.expect));
  }
  // A resume or fork in another mode than its parent ran in says so.
  const was = kind !== "new" ? modeOf(sessions.find(x => key(x) === sid), null) : "";
  const changed = modeNote(was, r.permission_mode);
  say(spawnOutcome(r) + (changed ? " - " + changed : ""), k);
  reloadLog();
  return r;
}

// The mode New session last started a session in, on the person's own
// login; undefined when it has started none.
function rememberedMode(){
  try { return localStorage.getItem(MODE_KEY) || undefined; } catch (e) { return undefined; }
}

// A session launched from here is selected once it shows up on the board -
// it takes a few seconds to start. Given up after a minute, so a launch that
// never came up does not yank the view away later, and given up as soon as
// the person picks another session: the one shown is the last one they
// chose (2027-01-01). `stay` is what was on screen when it was launched.
let following = null;
function follow(id, stay = selected){ following = id ? {id, stay, until: Date.now() + 60000} : null; }
// Whether the person is still on `stay` - or on nothing they chose: a
// session the list fell back to when theirs went is not a choice.
function stayed(stay){ return selected === stay || (selected != null && selected === autoPicked); }
function catchFollowed(){
  if (!following) return;
  if (Date.now() > following.until){ following = null; return; }
  if (selected !== following.id && !stayed(following.stay)){ following = null; return; }
  const s = sessions.find(x => key(x) === following.id);
  if (!s) return;
  following = null;
  select(key(s));
}

// Any other new session - a Helper, an agent another session started, a
// constellation's member, one started from a terminal or by a tool - is only
// announced, never switched to (2027-01-01): the one shown stays the last
// one the person chose, or the one they started from here (follow above).
function catchStarted(k){
  if (!k || k === selected) return;
  const s = sessions.find(x => key(x) === k);
  $("#say").textContent = "new session " + (s ? nameOf(s) : k) + " started";
}

// A session cleared with /clear goes on under a new id. The one you are
// looking at follows into it: its new conversation is opened and the prompt
// box takes the keys, ready for the first prompt. Another session's clear
// (one a Helper or a tool cleared, or one in another terminal) is only
// announced (2027-01-01).
function catchCleared({from, to}){
  if (to === selected) return;
  const box = $("#prompt");
  if (from !== selected){
    const s = sessions.find(x => key(x) === to);
    $("#say").textContent = (s ? nameOf(s) : to) + " was cleared";
    return;
  }
  pick(to);
  if (view === "session" && !box.disabled) box.focus();
}

function select(id){
  // A file read in the chat's place gives it back to another session.
  if (id !== selected && typeof dockYield === "function") dockYield();
  selected = id;
  autoPicked = null;
  // Most recent first: where the list goes back to when this one ends.
  recentSel = [id].concat(recentSel.filter(k => k !== id)).slice(0, 30);
  if (view !== "session") setView("session");
  showCached(); drawSessions(); refreshTab(true); loadStatus(true); loadProcs();
}

// -- queue -----------------------------------------------------------------
async function queue(){
  if (view === "fleet" || view === "constellation") return;
  const s = current();
  const text = $("#prompt").value.trim();
  if (!s || !text) return;
  const r = await post("/api/queue", {session_id: key(s), prompt: text});
  if (r.ok){ clearPrompt(key(s), text); say(r.waiting ?
      "queued - delivered when its current turn ends (" + r.waiting + " waiting)" : "delivered now - it was idle", key(s)); }
  else say(r.error || "refused", key(s));
  queuedSig = "";
}

let queuedSig = "";
// What the queue view last asked for, and when: drawSessions runs on every
// push and tick, and the queue changes only with the row's `queued` count.
let queuedAsked = {k: "", at: 0};
async function drawQueued(s){
  if (!s || !s.queued){ $("#queued").innerHTML = ""; queuedSig = ""; queuedAsked = {k: "", at: 0}; return; }
  const k = pkey(s) + ":" + s.queued + ":" + queuedSig.length;
  if (queuedSig && k === queuedAsked.k && Date.now() - queuedAsked.at < 5000) return;
  queuedAsked = {k, at: Date.now()};
  let d;
  try { d = await get("/api/queue"); } catch (e) { return; }
  const items = (d.queue || {})[pkey(s)] || [];
  const sig = JSON.stringify(items);
  if (sig === queuedSig) return;
  queuedSig = sig;
  $("#queued").innerHTML = queuedHtml(items);
  // Each change redraws at once: a second click must not land on a row
  // the first one already removed (it was refused, unseen, 2026-11-24).
  const act = async (path, body) => {
    $("#queued").querySelectorAll("button").forEach(b => b.disabled = true);
    const r = await post(path, Object.assign({session: pkey(s)}, body)).catch(() => ({ok: false, error: "the dispatcher did not answer"}));
    if (!r.ok) say(r.error || "that prompt is no longer queued - it was sent or cancelled", key(s));
    queuedSig = "";
    await drawQueued(current());
  };
  document.querySelectorAll("[data-uq]").forEach(b => b.onclick = () => act("/api/unqueue", {id: b.dataset.uq}));
  document.querySelectorAll("[data-qmv]").forEach(b => b.onclick = () => act("/api/queue/move", {id: b.dataset.qmv, by: +b.dataset.by}));
}
// Pure: the Queue List, in the order the prompts will be sent; each can
// move earlier or later, or be cancelled.
function queuedHtml(items){
  return items.map((i, n) => `<div class="qi${i.error ? " err" : ""}"><span title="${esc(i.prompt)}">${n + 1}. ${
    esc(i.prompt)}${i.error ? " - last try: " + esc(i.error) : ""}</span>${items.length > 1 ?
    `<button class="tiny ghost" data-qmv="${esc(i.id)}" data-by="-1" title="send it earlier"${n ? "" : " disabled"}>&#9650;</button>` +
    `<button class="tiny ghost" data-qmv="${esc(i.id)}" data-by="1" title="send it later"${n < items.length - 1 ? "" : " disabled"}>&#9660;</button>` : ""
    }<button class="tiny" data-uq="${esc(i.id)}">cancel</button></div>`).join("");
}

