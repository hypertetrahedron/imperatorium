// -- jump between your prompts ---------------------------------------------
function jump(dir){
  const log = $("#log");
  const top = log.scrollTop, turns = [...log.querySelectorAll(".turn.you-turn")];
  // Compare where each prompt would be scrolled to, not where it sits, or the
  // prompt just jumped to counts as the next one down.
  const at = x => logY(x) - 8;
  const t = dir < 0 ? turns.filter(x => at(x) < top - 2).pop()
                    : turns.find(x => at(x) > top + 2);
  // Above the first drawn prompt: draw the earlier turns and go on from there.
  if (!t && dir < 0 && logStart(logItems.length, logShown) > 0){ showEarlier(); return jump(dir); }
  if (!t) return;
  log.scrollTop = at(t);
  t.classList.add("flash");
  setTimeout(() => t.classList.remove("flash"), 900);
}

// -- one unsent draft per session ------------------------------------------
// The box belongs to whichever session it was typed for; switching sessions
// parks it and brings back that session's own. Kept in this browser only.
let drafts = {}, draftFor = null;
try { drafts = JSON.parse(localStorage.getItem("imperatorium.drafts") || "{}") || {}; } catch (e) { drafts = {}; }
function saveDrafts(){
  try { localStorage.setItem("imperatorium.drafts", JSON.stringify(drafts)); } catch (e) {}
}
function noteDraft(){
  if (draftFor === null) return;
  const v = $("#prompt").value;
  if (v) drafts[draftFor] = v; else delete drafts[draftFor];
  saveDrafts();
}
function syncDraft(){
  const k = view === "fleet" ? "fleet" : view === "constellation" ? (conReading ? null : "con:" + conPick) : selected;
  if (draftFor === k) return;
  noteDraft();
  draftFor = k;
  $("#prompt").value = (k && drafts[k]) || "";
}
// After a send: clear the draft it came from, and the box only if it still
// shows that session - the person may have moved on while it was in flight.
// `sent`: the text that was sent. Cleared only while the box still holds
// it: the answer can come after the person has typed or pasted the next one
// (a persona run lost a queued prompt that way, 2026-11-24).
function clearPrompt(k, sent){
  k = k === undefined ? draftFor : k;
  if (sent !== undefined && promptStill(draftFor === k ? $("#prompt").value : drafts[k], sent) === false) return;
  delete drafts[k]; saveDrafts();
  if (draftFor === k) $("#prompt").value = "";
}
// Pure: whether a prompt box still holds what was sent from it (false when
// something else has been typed since; null when there is nothing in it).
function promptStill(now, sent){
  const t = String(now || "").trim();
  if (!t) return null;
  return t === String(sent || "").trim();
}

// -- what changed since you last looked --------------------------------------
// A session that finished a turn while you were looking elsewhere is marked
// "new" until you select it. When it finished is its last Stop; without one
// (no hooks heard), its status change time. Not the status change when there
// is a Stop: Claude Code's idle compaction goes busy and back with no turn,
// and that marked a session you had read "new" (2026-11-23).
let seenAt = {};
try { seenAt = JSON.parse(localStorage.getItem("imperatorium.seen") || "{}") || {}; } catch (e) { seenAt = {}; }
const doneAt = s => s.status !== "idle" ? 0 : s.last_stop_at || s.status_changed_at || 0;
function isUnread(s){ return key(s) !== selected && doneAt(s) > (seenAt[key(s)] || 0) + 1; }

// Pure: the seen map after a new session list. The session being looked at
// is seen now; one met for the first time counts as seen as it stands, so
// opening the window does not mark everything new; gone ones drop out.
function updateSeen(seen, list, looking, now){
  if (!list.length) return seen;
  const out = {};
  for (const s of list){
    const k = key(s);
    out[k] = k === looking ? Math.max(now, doneAt(s)) : (k in seen ? seen[k] : doneAt(s));
  }
  return out;
}

// -- attention: title, favicon, desktop notifications -------------------------
let attnBefore = null, deskNotify = false;
try { deskNotify = localStorage.getItem("imperatorium.desknotify") === "1"; } catch (e) {}
// The switch lives in the Settings window, another page on this origin.
try { addEventListener("storage", e => { if (e.key === "imperatorium.desknotify") deskNotify = e.newValue === "1"; }); } catch (e) {}
// Settings > Chat > Times shown in, changed in the Settings window.
try { addEventListener("storage", e => {
  if (e.key !== "imperatorium.timezone") return;
  timeZone = zoneOf(e.newValue);
  if (showTimes) drawLog();
  drawTimeline();
}); } catch (e) {}

// Pure: sessions that started waiting for you since the last list (none on
// the first, so opening the window does not announce what already waits).
function newlyWaiting(before, list){
  if (!before) return [];
  return list.filter(s => s.attention && !before.has(key(s)));
}

// Pure: the session to switch to because it just started - one that was not
// on the last list and started within two minutes, the newest if several.
// None on the first list, and none without a start time, so a remote host
// reconnecting or the dispatcher restarting does not yank the view.
function newlyStarted(before, list, now){
  if (!before) return null;
  const at = s => { const t = Number(s.startedAt) || 0; return t > 1e12 ? t / 1000 : t; };
  const fresh = list.filter(s => !before.has(key(s)) && at(s) && now - at(s) < 120)
                    .sort((a, b) => at(b) - at(a));
  return fresh.length ? key(fresh[0]) : null;
}

// Pure: a /clear followed through (2026-11-17). A cleared session goes on in
// the same claude process under a new session id - and with the process's
// old start time, so newlyStarted misses it. `before` maps each key on the
// last list to its pid; the answer is {from, to} for a new local row whose
// pid an old row had and no longer has (gone, or left resumable), the
// selected one first; null when none, and on the first list.
function clearedInto(before, list, selected){
  if (!before) return null;
  const now = new Map(list.map(s => [key(s), s]));
  const found = [];
  for (const s of list){
    if (s.remote || !s.pid || before.has(key(s))) continue;
    for (const [k, pid] of before){
      const after = now.get(k);
      if (k !== key(s) && pid === s.pid && (!after || after.pid !== pid)) found.push({from: k, to: key(s)});
    }
  }
  return found.find(f => f.from === selected) || found[0] || null;
}

// Pure: the title counts the sessions waiting for you. hotkey.py accepts the
// "(N) " prefix when it looks for this window by title.
const titleFor = n => (n ? `(${n}) ` : "") + "Imperatorium";

function notifyWaiting(list){
  const fresh = newlyWaiting(attnBefore, list);
  attnBefore = new Set(list.filter(s => s.attention).map(key));
  if (!fresh.length || !deskNotify || !("Notification" in window) || Notification.permission !== "granted") return;
  if (document.visibilityState === "visible" && document.hasFocus()) return;
  for (const s of fresh.slice(0, 3)){
    const n = new Notification(nameOf(s) + " needs you", {body: stateOf(s)[1], tag: "imperatorium-" + key(s)});
    n.onclick = () => { window.focus(); select(key(s)); n.close(); };
  }
}

// The tab's icon is the most urgent state's dot, in its colour and shape.
let favSig = "";
function drawFavicon(list){
  const has = f => list.some(f);
  const state = has(s => s.attention && !["failure", "complete"].includes(s.attention_kind)) ? "attn"
    : has(s => s.attention && s.attention_kind === "failure") ? "fail"
    : has(s => s.attention) ? "comp" : has(s => stateOf(s)[0] === "d-busy") ? "busy"
    : list.length ? "idle" : "none";
  const sig = state + matchMedia("(prefers-color-scheme: dark)").matches;
  if (sig === favSig) return;
  favSig = sig;
  const c = getComputedStyle(document.documentElement).getPropertyValue(
    {attn: "--warn", fail: "--fail", comp: "--comp", busy: "--busy", idle: "--ok", none: "--done"}[state]).trim() || "#888";
  const shape = state === "attn" ? `<rect x="7" y="7" width="18" height="18" rx="3" transform="rotate(45 16 16)" fill="${c}"/>`
    : state === "fail" ? `<path d="M8 8L24 24M24 8L8 24" stroke="${c}" stroke-width="6" stroke-linecap="round"/>`
    : state === "comp" ? `<path d="M6 17L13 24L26 9" fill="none" stroke="${c}" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/>`
    : state === "idle" ? `<circle cx="16" cy="16" r="10" fill="none" stroke="${c}" stroke-width="5"/>`
    : `<circle cx="16" cy="16" r="12" fill="${c}"/>`;
  $("#fav").href = "data:image/svg+xml," + encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">${shape}</svg>`);
}

