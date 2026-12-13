// -- a new session list, pushed or polled -------------------------------------
const rowSig = s => [s.status, s.status_changed_at, s.last_event_at, s.doing, s.attention,
                     s.attention_kind, s.waiting_tasks, s.reviewed].join("|");
let keysBefore = null, pidsBefore = null;
function gotSessions(list){
  const was = current(), wasSig = was ? rowSig(was) : "", wasSel = selected;
  // Tiles just closed stay off; sessions still starting stay on.
  const now0 = Date.now();
  for (const [k, at] of closedAt) if (now0 - at > CLOSED_HOLD) closedAt.delete(k);
  list = withoutClosed(list, closedAt, now0, CLOSED_HOLD);
  sessions = list.concat(provSweep(list));
  if (selected !== wasSel && selected && sessions.some(x => key(x) === selected)) select(selected);
  catchFollowed();
  const cleared = clearedInto(pidsBefore, list, selected);
  if (cleared) catchCleared(cleared);
  else catchStarted(newlyStarted(keysBefore, list, Date.now() / 1000));
  keysBefore = new Set(list.map(key));
  pidsBefore = new Map(list.filter(s => !s.remote && s.pid).map(s => [key(s), s.pid]));
  const looking = view === "session" && document.visibilityState === "visible" ? selected : null;
  seenAt = updateSeen(seenAt, list, looking, Date.now() / 1000);
  try { localStorage.setItem("imperatorium.seen", JSON.stringify(seenAt)); } catch (e) {}
  notifyWaiting(list);
  document.title = titleFor(list.filter(s => s.attention).length);
  drawFavicon(list);
  drawSessions();
  // News about the open session: read its conversation now, not next tick.
  const now = current();
  if (now && was && key(now) === key(was) && rowSig(now) !== wasSig) refreshTab(false);
}

// Server-sent events: the dispatcher pushes the list when it changes, and at
// once when a hook reports. Polling takes over while the stream is down;
// EventSource reconnects by itself.
// The dispatcher sends `ping` every 15 s of quiet (2026-11-21); a stream
// not heard from for STREAM_QUIET is taken for dead even if the browser
// thinks it open: polling takes over and the stream is opened again.
let streamUp = false, streamAt = 0, streamES = null;
const STREAM_QUIET = 45000;
function openStream(){
  if (!("EventSource" in window)) return;
  const es = streamES = new EventSource("/api/stream");
  const heard = () => { if (es === streamES) streamAt = Date.now(); };
  es.addEventListener("sessions", e => {
    let d;
    try { d = JSON.parse(e.data); } catch (x) { return; }
    if (es !== streamES) return;
    heard();
    streamUp = true;
    gotSessions(d.sessions || []);
  });
  es.addEventListener("ping", heard);
  // A permission request or question came or went: show it now, not on the
  // next poll (that was 2.4-3.8 s; persona runs, 2026-11-24).
  es.addEventListener("pending", () => { if (es !== streamES) return; heard(); pendingSig = ""; drawPending(); });
  es.onopen = () => { heard(); checkBoot(reloadForNewDispatcher); };
  es.onerror = () => { if (es === streamES) streamUp = false; };
}
// Pure: whether a stream last heard from at `at` is to be given up on.
function streamStale(up, at, now){ return up && now - at > STREAM_QUIET; }
function watchStream(){
  if (!streamStale(streamUp, streamAt, Date.now())) return;
  streamUp = false;
  if (streamES) streamES.close();
  openStream();
}
// Said once when the dispatcher stops answering, and taken back when it does.
const DOWN_SAID = "the dispatcher is not answering - retrying";
let downSaid = false;
function noteDown(down){
  if (down === downSaid) return;
  downSaid = down;
  if (down) $("#say").textContent = DOWN_SAID;
  else if ($("#say").textContent === DOWN_SAID) $("#say").textContent = "";
}

