// -- settings ----------------------------------------------------------------
// Its own window; a second click brings it forward.
$("#setbtn").onclick = () => openSettingsAt("");
// The Settings window, at a section's anchor when one is named.
function openSettingsAt(section){
  const w = window.open("/settings" + (section ? "#" + section : ""), "imperatorium-settings", "popup,width=1080,height=820");
  if (!w) $("#say").textContent = "the browser blocked the Settings window - allow pop-ups for this page";
  else w.focus();
}

// -- the Stream Deck switch (2026-12-14) ---------------------------------------
// Beside Settings: whether Imperatorium drives the Stream Deck (Settings >
// Stream Deck > Drive the Stream Deck). Off, the surface lets the deck go at
// once and Elgato's own software can have it. Shown while a surface runs, or
// while the switch is off so it can be turned back on.
let deckNow = null;
// Pure: how the button looks for GET /api/streamdeck's answer `d`.
function deckLook(d){
  if (!d || !d.ok || (d.enabled && !d.running)) return {hidden: true};
  const which = d.device ? " (" + d.device + (d.keys ? ", " + d.keys + " keys" : "") + ")" : "";
  const title = !d.enabled ? "Imperatorium is not driving the Stream Deck - Elgato's software can have it. Click to drive it again."
    : !d.connected ? "Imperatorium drives the Stream Deck, but none is connected. Click to stop driving it."
    : "Imperatorium drives the Stream Deck" + which + ". Click to let it go, for Elgato's software.";
  return {hidden: false, on: !!d.enabled, dim: !!d.enabled && !d.connected, title};
}
function drawDeck(d){
  const b = $("#deckbtn"), l = deckLook(d);
  deckNow = d;
  b.hidden = l.hidden;
  if (l.hidden) return;
  b.title = l.title;
  b.setAttribute("aria-pressed", l.on ? "true" : "false");
  b.classList.toggle("on", l.on);
  b.classList.toggle("off", !l.on);
  b.classList.toggle("dim", l.dim);
}
async function showDeck(){
  try { drawDeck(await get("/api/streamdeck")); } catch (e) { /* down or restarting: ask again next time */ }
}
$("#deckbtn").onclick = async () => {
  if (!deckNow) return;
  const on = !deckNow.enabled;
  let r = null;
  try { r = await post("/api/settings", {changes: {"streamdeck.enabled": on}}); } catch (e) {}
  if (!r || !r.ok) { say("the Stream Deck switch was not saved: " + ((r && (r.error || Object.values(r.errors || {}).join(", "))) || "no answer")); return; }
  say(on ? "Imperatorium drives the Stream Deck again" : "Imperatorium let the Stream Deck go - Elgato's software can have it");
  drawDeck(Object.assign({}, deckNow, {enabled: on}));
  showDeck();
};
whileVisible(10000, showDeck, true);

// -- remote machines that stop answering (2026-11-24) -------------------------
// Their sessions stay on the list, marked; the Host Line under the filter
// names each machine that is not answering, with Retry now - which was only
// in the Settings window, and a host that came back stayed hidden for a
// minute or more (persona runs).
// Pure: `url` when it is an http(s) address, else "": a page address the
// server gave is not trusted to pick the scheme.
const webUrl = u => /^https?:\/\//i.test(String(u || "")) ? String(u) : "";
function openWeb(u){
  if (webUrl(u)) window.open(webUrl(u), "_blank", "noopener");
}
async function retryHosts(){
  say("asking every remote machine again…");
  const r = await post("/api/remote/refresh", {}).catch(() => ({ok: false}));
  if (!r.ok) return say("the dispatcher did not answer");
  setTimeout(() => { loadHosts(); reloadLog(); }, 1500);
}
// Pure: the Host Line for /api/hosts' answer: the machines that failed
// their last poll, how long ago they last answered and when they are tried
// again; "" when every one answers.
// A host that answers but whose tunnel does not reach here (its hooks,
// replies and tools reach nothing, 2026-12-09) is named too.
function hostLineHtml(d, now){
  const st = (d && d.status) || {};
  const down = Object.entries(st).filter(([, r]) => r && r.fails > 0);
  const cut = ((d && d.hosts) || []).filter(h => h.tunnel_status && h.tunnel_status.error && !h.tunnel_status.up
    && !(st[h.name] && st[h.name].fails > 0));
  if (!down.length && !cut.length) return "";
  const one = ([name, r]) => {
    const since = r.polled_at ? " (last answered " + age(r.polled_at) + " ago)" : " (has not answered yet)";
    const next = r.next_attempt ? Math.max(0, Math.round(r.next_attempt - now)) : 0;
    return `<span title="${esc(r.error || "")}"><b>${esc(name)}</b> is not answering${esc(since)}${next ? " · next try in " + fmtDuration(next) : ""}</span>`;
  };
  const tunnel = h => `<span title="${esc(h.tunnel_status.error)}"><b>${esc(h.label || h.name)}</b>: its sessions cannot reach this machine (the tunnel is down)</span>`;
  return down.map(one).join("") + cut.map(tunnel).join("") + (down.length ? `<button class="tiny" data-retry>Retry now</button>` : "");
}
let hostsAt = 0;
async function loadHosts(){
  let d;
  try { d = await get("/api/hosts"); } catch (e) { return; }
  hostsAt = Date.now();
  const html = hostLineHtml(d, Date.now() / 1000);
  const el = $("#hostline");
  if (el.dataset.sig !== html){ el.innerHTML = html; el.dataset.sig = html; }
  el.hidden = !html;
}
$("#hostline").addEventListener("click", e => { if (e.target.closest("[data-retry]")) retryHosts(); });
// The Session Subtitle's PR Badge opens the PR, as the tile's does.
$("#sub").addEventListener("click", e => {
  const el = e.target.closest(".badge.pr");
  if (el) openWeb(el.dataset.url);
});
whileVisible(15000, () => { if (sessions.some(s => s.remote) || $("#hostline").innerHTML) loadHosts(); });
loadHosts();
// The update badge (gap J3): while the native binary's last check saw a
// newer release. A click opens Settings at its Updates section, which shows
// what is new and installs it. The Python dispatcher answers 404: no badge.
async function showUpdate(){
  let d = null;
  try { const r = await fetch("/api/update", {cache: "no-store"}); if (r.ok) d = await r.json(); } catch (e) { return; }
  const b = $("#updbtn"), on = !!(d && d.ok && d.check && d.newer && !d.applying);
  b.hidden = !on;
  if (on) b.title = `Imperatorium ${d.latest} is out (this is ${d.current}): see what is new and update`;
}
$("#updbtn").onclick = () => {
  const w = window.open("/settings#updates", "imperatorium-settings", "popup,width=1080,height=820");
  if (!w) $("#say").textContent = "the browser blocked the Settings window - allow pop-ups for this page";
  else w.focus();
};
showUpdate();
setInterval(showUpdate, 10 * 60 * 1000);

$("#new").onclick = () => openNew(true);
$("#find").addEventListener("input", () => { psel = 0; drawProjects(); });
$("#nbg").addEventListener("change", () => { drawProjects(); if ($("#nbg").checked) $("#ntask").focus(); });
$("#ncon").addEventListener("change", () => { drawProjects(); if ($("#ncon").value) $("#ntask").focus(); });
$("#newbox").addEventListener("keydown", e => {
  if (e.key === "Escape"){ e.preventDefault(); e.stopPropagation(); openNew(false); return; }
  if (e.target.id === "nmode" || e.target.tagName === "BUTTON") return;
  // The task box is for writing: Enter there starts only with ctrl.
  if (e.target.id === "ntask" && !(e.key === "Enter" && (e.ctrlKey || e.metaKey))) return;
  const hit = projectHits(projects, $("#find").value);
  if (e.key === "ArrowDown"){ e.preventDefault(); psel = wrapStep(psel, 1, hit.length); drawProjects(); }
  else if (e.key === "ArrowUp"){ e.preventDefault(); psel = wrapStep(psel, -1, hit.length); drawProjects(); }
  else if (e.key === "Enter"){ e.preventDefault(); startProject(hit[psel]); }
});
$("#projects").addEventListener("click", e => {
  if (e.target.closest("[data-setroots]")){ openSettingsAt("projects"); return; }
  const el = e.target.closest("[data-pi]");
  if (!el) return;
  psel = +el.dataset.pi; drawProjects();
});
$("#projects").addEventListener("dblclick", e => {
  const el = e.target.closest("[data-pi]");
  if (el) startProject(projectHits(projects, $("#find").value)[+el.dataset.pi]);
});
$("#nstart").onclick = () => startProject(projectHits(projects, $("#find").value)[psel]);
$("#ncancel").onclick = () => openNew(false);
$("#newbox").addEventListener("click", e => { if (e.target.id === "newbox") openNew(false); });

$("#mic").onclick = dictate;
$("#stop").onclick = e => { if (e.shiftKey) stopAll(); else stopTurn(); };
$("#stopallbtn").onclick = () => { $("#viewmenu").open = false; stopAll(); };
$("#servebtn").onclick = () => {
  $("#viewmenu").open = false;
  const s = current();
  if (s) savePrefs({serving: toggleIn("serving", key(s))}).then(() => drawHead());
};
let f9Held = false;
document.addEventListener("keydown", e => {
  if (e.key !== "F9") return;
  e.preventDefault();
  if (e.repeat) return;
  if (dictMode !== "hold"){ dictate(); return; }
  if (f9Held) return;
  f9Held = true;
  if (!(rec && rec.state === "recording")) dictate();
});
document.addEventListener("keyup", e => {
  if (e.key !== "F9" || !f9Held) return;
  e.preventDefault();
  f9Held = false;
  stopDictation();
});
// Focus lost mid-hold: the release goes elsewhere, so stop here.
addEventListener("blur", () => { if (f9Held){ f9Held = false; stopDictation(); } });
addEventListener("focus", loadDictMode);
loadDictMode();

$("#send").onclick = () => send("auto");
$("#sendtyped").onclick = sendTyped;
document.querySelectorAll("#sendmore [data-spawn]").forEach(b => b.onclick = () => {
  closeMenus();
  const [kind, where] = b.dataset.spawn.split(" ");
  if (view === "fleet" || view === "constellation") return;
  spawnFrom(kind, where);
});
$("#queue").onclick = queue;
$("#prompt").addEventListener("keydown", e => {
  const sk = e.ctrlKey || e.altKey || e.shiftKey ? false :
    slashKey(!$("#slashlist").hidden && slashShown.length > 0, $("#prompt").value, slashShown.map(c => c.name), e.key);
  if (sk === "close"){ e.preventDefault(); e.stopPropagation(); $("#slashlist").hidden = true; return; }
  if (sk === "move"){
    e.preventDefault();
    slashSel = (slashSel + (e.key === "ArrowDown" ? 1 : -1) + slashShown.length) % slashShown.length;
    drawSlashList(); return;
  }
  if (sk === true){ e.preventDefault(); completeSlash(slashSel); return; }
  if (quick.key && comboOf(e) === quick.key){ e.preventDefault(); openQuick(true); return; }
  if (e.key === "Enter" && e.altKey){ e.preventDefault(); queue(); return; }
  // ctrl+Enter: a new background session; ctrl+shift+Enter: one with this
  // session's context.
  if (e.key === "Enter" && e.ctrlKey && view !== "fleet" && view !== "constellation"){
    e.preventDefault(); spawnFrom(e.shiftKey ? "fork" : "new", "background"); return;
  }
  if (e.key === "Enter" && !e.shiftKey){ e.preventDefault(); send("auto"); }
});
$("#filter").addEventListener("input", drawSessions);
["#sessions", "#status", "#log", "#decide"].forEach(holdPresses);
// The prompt box's top edge (2026-11-29): drag it up and the box grows by
// what the chat gives up; double-click and it is back to its usual size. The
// height is kept per window, and never leaves the chat less than CHAT_KEEP.
const PROMPT_MIN = 62, CHAT_KEEP = 120;
// Pure: height `want` held between the box's minimum and what leaves the
// chat (`pane` tall while the box is `now` tall) its CHAT_KEEP.
const promptClamp = (want, now, pane) => Math.round(Math.max(PROMPT_MIN, Math.min(want, now + pane - CHAT_KEEP)));
function setPromptHeight(h, keep){
  const box = $("#prompt");
  if (!h){ box.style.height = ""; }
  else box.style.height = promptClamp(h, box.offsetHeight, $("#sessionpane").clientHeight) + "px";
  if (keep) try { localStorage.setItem("imperatorium.promptHeight", box.style.height ? String(box.offsetHeight) : ""); } catch (e) {}
}
(() => {
  const grip = $("#promptgrip");
  let from = null;
  grip.addEventListener("pointerdown", e => {
    if (e.button !== 0) return;
    e.preventDefault();
    from = {y: e.clientY, h: $("#prompt").offsetHeight};
    grip.setPointerCapture(e.pointerId);
    grip.classList.add("drag");
  });
  grip.addEventListener("pointermove", e => { if (from) setPromptHeight(from.h + from.y - e.clientY); });
  const end = () => { if (!from) return; from = null; grip.classList.remove("drag"); setPromptHeight($("#prompt").offsetHeight, true); };
  grip.addEventListener("pointerup", end);
  grip.addEventListener("pointercancel", end);
  grip.addEventListener("dblclick", () => setPromptHeight(0, true));
  let h = 0;
  try { h = +localStorage.getItem("imperatorium.promptHeight") || 0; } catch (e) {}
  if (h) requestAnimationFrame(() => setPromptHeight(h));
  // A smaller window: the box gives the chat back its room.
  window.addEventListener("resize", () => { if ($("#prompt").style.height) setPromptHeight($("#prompt").offsetHeight); });
})();
// On the window, so a press released outside the panel still lets it redraw.
window.addEventListener("pointerup", releasePresses, true);
window.addEventListener("pointercancel", releasePresses, true);
window.addEventListener("blur", releasePresses);
$("#group").onchange = () => savePrefs({group: $("#group").value});
$("#tabpick").onchange = () => setTab($("#tabpick").value);
$("#curbtn").onclick = () => { closeMenus(); showCurrent = !showCurrent; currentFolded = false; drawCurrent(); };
// The header's menus: one open at a time, shut by a click elsewhere or Esc.
// A change inside one (a display shape) leaves it open.
function closeMenus(except){
  document.querySelectorAll("details.menu[open]").forEach(d => { if (d !== except) d.open = false; });
}
document.querySelectorAll("details.menu").forEach(d =>
  d.addEventListener("toggle", () => { if (d.open) closeMenus(d); }));
document.addEventListener("click", e => {
  if (!(e.target.closest && e.target.closest("details.menu"))) closeMenus();
});
document.addEventListener("keydown", e => {
  if (e.key === "Escape" && document.querySelector("details.menu[open]")){ closeMenus(); e.preventDefault(); }
});
// The menus from the keyboard (2026-12-07, user request): Down or Up on a
// menu's button opens it at its first or last item; in an open menu Up and
// Down move through its items, wrapping, Home and End go to either end, and
// Left and Right change a choice (View's display shapes). Enter or Space
// presses; Esc closes and goes back to the menu's button.
const MENU_ITEMS = ".pop button, .pop select, .pop input";
document.addEventListener("keydown", e => {
  const menu = e.target.closest && e.target.closest("details.menu");
  if (!menu || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const onButton = e.target.tagName === "SUMMARY";
  if (e.key === "Escape"){ menu.open = false; menu.querySelector("summary").focus(); return; }
  if (["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)){
    if (onButton && (e.key === "Home" || e.key === "End") && !menu.open) return;
    e.preventDefault();
    if (!menu.open) menu.open = true;
    const items = arrowItems(menu, MENU_ITEMS);
    if (!items.length) return;
    const i = onButton ? -1 : items.indexOf(e.target);
    items[e.key === "Home" ? 0 : e.key === "End" ? items.length - 1
      : wrapStep(i, e.key === "ArrowDown" ? 1 : -1, items.length)].focus();
  } else if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && e.target.tagName === "SELECT"){
    const sel = e.target, n = sel.selectedIndex + (e.key === "ArrowRight" ? 1 : -1);
    e.preventDefault();
    if (n < 0 || n >= sel.options.length) return;
    sel.selectedIndex = n;
    sel.dispatchEvent(new Event("change", {bubbles: true}));
  }
});
$("#curhd").onclick = () => { currentFolded = !currentFolded; drawCurrent(); };
$("#jprev").onclick = () => jump(-1);
$("#status").addEventListener("keydown", e => {
  const a = e.target.closest("[data-stact]");
  if (a && (e.key === "Enter" || e.key === " ")){ e.preventDefault(); a.click(); }
});
$("#status").addEventListener("click", e => {
  const a = e.target.closest("[data-stact]");
  if (a && a.dataset.stact === "mode" && current()) return openPicker(current(), "mode");
  if (a && a.dataset.stact === "mcp" && current()) return openTask(a.dataset.task);
  if (!e.target.closest(".hd")) return;
  statusFolded = !statusFolded;
  try { localStorage.setItem("imperatorium.statusFolded", statusFolded ? "1" : ""); } catch (e) {}
  drawStatus();
  loadTimeline();
});
$("#jnext").onclick = () => jump(1);
drawShape();
// The shapes are drawn anew on a change: the control that changed keeps the
// focus, so the keyboard can go on from it.
$("#shape").addEventListener("change", e => {
  const all = () => [...$("#shape").querySelectorAll("select, input")];
  const at = all().indexOf(e.target);
  setTimeout(() => { const el = all()[at]; if (at >= 0 && el && el !== document.activeElement) el.focus(); });
}, true);
$("#shape").addEventListener("change", e => {
  if (e.target.matches("[data-times]")){
    showTimes = e.target.checked;
    try { localStorage.setItem("imperatorium.times", showTimes ? "1" : "0"); } catch (x) {}
    drawLog();
    return;
  }
  if (e.target.matches("[data-group]")){
    groupTools = e.target.checked;
    try { localStorage.setItem("imperatorium.group", groupTools ? "1" : "0"); } catch (x) {}
    drawShape();
    drawLog();
    return;
  }
  const cat = e.target.dataset.shape;
  if (!cat) return;
  if (e.target.value === "full") delete shape[cat]; else shape[cat] = e.target.value;
  try { localStorage.setItem("imperatorium.shape", JSON.stringify(shape)); } catch (e) {}
  drawShape();
  drawLog();
});
// -- paths in the chat -------------------------------------------------------
// A click on a marked path (Settings > Highlighting) opens the Path Menu, as
// a click on one does in Claude Code's terminal (2026-11-16): Open (with the
// program the file's type is associated with), Open folder (the folder that
// holds it, with it selected) or Copy path. The dispatcher resolves a
// relative path against the session's folder; a remote session's files are
// not on this machine, so it can only copy. A click that ended a selection
// is the selection's.
function pathClicked(e){
  const pth = e.target.closest && e.target.closest(".pth");
  if (!pth || String(getSelection() || "")) return false;
  // A Markdown link is a link whatever is highlighted.
  if (!pth.classList.contains("mdlink") &&
      !document.documentElement.classList.contains(pth.classList.contains("tp") ? "hl-tools" : "hl-prose")) return false;
  e.preventDefault();
  openPathMenu(pth.dataset.copy || pth.textContent, e.clientX, e.clientY);
  return true;
}
// `from` (the file viewer, fileview.js): the path is already resolved on
// this machine, `from.session`'s; without it, the selected session's.
// A file the viewer reads (viewKind) gets View in window / View split
// screen first (2026-12-25).
let pathFor = null;
function openPathMenu(p, x, y, from){
  const s = from ? null : current(), remote = from ? false : !s || !!s.remote;
  pathFor = {path: p, session: from ? from.session || "" : s ? key(s) : "", from: !!from};
  const away = `the file is on ${esc(s && s.host || "another machine")}`;
  const viewable = !!viewKind(p);
  const m = $("#pathmenu");
  m.innerHTML = `<div class="cap" title="${esc(p)}">${esc(p)}</div>` + (viewable ?
    `<button data-pact="view-full"${remote ? ` disabled title="${away}"` : ` title="read it here, in place of the chat (Esc: back to the chat)"`}>View in window</button>` +
    `<button data-pact="view-split"${remote ? ` disabled title="${away}"` : ` title="read it beside the chat, which stays as it is"`}>View split screen</button>`
    : "") +
    `<button data-pact="open"${remote ? " disabled" : ""} title="${remote ? "the file is on " + esc(s && s.host || "another machine")
      : "open it with the program its type is associated with"}">Open</button>` +
    `<button data-pact="reveal"${remote ? " disabled" : ""} title="${remote ? "the file is on " + esc(s && s.host || "another machine")
      : "open the folder it is in, with it selected"}">Open folder</button>` +
    `<button data-pact="copy">Copy path</button>`;
  m.hidden = false;
  const w = m.offsetWidth, h = m.offsetHeight;
  m.style.left = Math.max(4, Math.min(x, innerWidth - w - 4)) + "px";
  m.style.top = Math.max(4, y + h + 8 > innerHeight ? y - h - 4 : y + 4) + "px";
  const first = m.querySelector("button:not([disabled])");
  if (first) first.focus();
}
function closePathMenu(){ $("#pathmenu").hidden = true; pathFor = null; }
$("#pathmenu").addEventListener("click", async e => {
  const b = e.target.closest("[data-pact]");
  if (!b || !pathFor || b.disabled) return;
  const {path, session, from} = pathFor, how = b.dataset.pact;
  closePathMenu();
  if (how === "view-full" || how === "view-split"){
    viewFile(path, session, how === "view-full" ? "full" : "split", from);
    return;
  }
  if (how === "copy"){
    navigator.clipboard.writeText(path).then(() => { $("#say").textContent = "copied: " + path; }, () => {});
    return;
  }
  let r;
  try { r = await post("/api/open_path", {path, session_id: session, reveal: how === "reveal"}); }
  catch (x) { r = {ok: false, error: "the dispatcher did not answer"}; }
  $("#say").textContent = r.ok ? (how === "reveal" ? "shown in its folder: " : r.how === "edit" ? "opened in an editor: " : "opened: ") + (r.path || path)
    : (r.error || "could not open it");
});
$("#pathmenu").addEventListener("keydown", e => {
  const bs = [...$("#pathmenu").querySelectorAll("button:not([disabled])")];
  const i = bs.indexOf(document.activeElement);
  if (e.key === "Escape"){ e.preventDefault(); e.stopPropagation(); closePathMenu(); }
  else if (e.key === "ArrowDown" || e.key === "ArrowUp"){
    e.preventDefault();
    if (bs.length) bs[(i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length].focus();
  }
});
document.addEventListener("pointerdown", e => {
  if (!$("#pathmenu").hidden && !e.target.closest("#pathmenu")) closePathMenu();
}, true);
window.addEventListener("blur", closePathMenu);
$("#tvtext").addEventListener("click", pathClicked);

$("#log").addEventListener("click", e => {
  const cp = e.target.closest && e.target.closest(".cpb");
  if (cp){ e.preventDefault(); copyClicked(cp); return; }
  if (pathClicked(e)) return;
  if (e.target.closest && e.target.closest("[data-showwin]")){ act("show"); return; }
  const un = e.target.closest && e.target.closest("[data-unpend]");
  if (un){ dropPending(+un.dataset.unpend); return; }
  const b = e.target.closest && e.target.closest("[data-earlier]");
  if (b) showEarlier(b.dataset.earlier === "all");
  if (e.target.closest && e.target.closest("[data-newest]")) showNewest();
});
// The expired-cache bar's Dismiss: away until the cache next expires.
$("#coldbar").addEventListener("click", e => {
  if (!e.target.closest("[data-coldact=dismiss]")) return;
  const s = current();
  if (s){ coldGone[coldKey(s)] = true; drawCold(s); }
});

// A scroll is the reader's, or ours to the end (which lands at the end, so
// it keeps following). Content growing does not fire one.
$("#log").addEventListener("scroll", () => {
  logFollow = logAtEnd($("#log"));
  markAway();
  maybeReviewed();
}, {passive: true});
// The window coming to the front can be the moment a session is looked at.
window.addEventListener("focus", maybeReviewed);
// The log resized - the drawer, status panel or prompt box changed, the
// window did, or the tab came back into view: stay at the end if following.
new ResizeObserver(() => { if (logFollow) showNewest(); else markAway(); }).observe($("#log"));
if (document.fonts) document.fonts.ready.then(() => { if (logFollow) showNewest(); });
// `toggle` does not bubble; listen on the way down.
$("#log").addEventListener("toggle", e => {
  const d = e.target;
  if (!d.matches || !d.matches("details.cmp,details.tgroup")) return;
  if (d.open) opened.add(d.dataset.k); else opened.delete(d.dataset.k);
  // Opening a block is not new text: the view stays put, and if that pushed
  // the end out of view the log stops following, as if scrolled.
  logFollow = logAtEnd($("#log"));
  markAway();
}, true);
document.addEventListener("keydown", e => {
  if (!e.altKey || view !== "session" || tab !== "log") return;
  if (e.key === "ArrowUp"){ e.preventDefault(); jump(-1); }
  if (e.key === "ArrowDown"){ e.preventDefault(); jump(1); }
});
$("#prompt").addEventListener("input", noteDraft);
$("#prompt").addEventListener("input", () => { slashSel = 0; drawSlashList(); });
$("#prompt").addEventListener("blur", () => setTimeout(() => { if (document.activeElement !== $("#prompt")) $("#slashlist").hidden = true; }, 150));
$("#slashlist").addEventListener("mousedown", e => {
  const o = e.target.closest("[data-sli]");
  if (o){ e.preventDefault(); completeSlash(+o.dataset.sli); }
});
document.querySelectorAll("[data-view]").forEach(b => b.onclick = () => openPopup(b.dataset.view, true));
for (const [which, sel] of Object.entries(POPUPS)){
  $(sel).addEventListener("click", e => {
    if (e.target.id === sel.slice(1) || e.target.closest("[data-popclose]")) openPopup(which, false);
  });
  $(sel).addEventListener("keydown", e => {
    if (e.key === "Escape"){ e.preventDefault(); e.stopPropagation(); openPopup(which, false); }
  });
}
// Esc closes the open pop-up wherever focus is: each pop-up's own handler
// needs focus inside it, and Insights took none, nor Project changes after
// a merge (persona runs, 2026-11-24). An editor inside one that uses Esc
// itself (a comment box, the slash list) stops it first.
document.addEventListener("keydown", e => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  const which = openPopupName();
  if (!which) return;
  // Only the pop-up: not also a turn stopped by Esc in the prompt box.
  e.preventDefault(); e.stopImmediatePropagation();
  openPopup(which, false);
});
function openPopupName(){
  const open = Object.entries(POPUPS).find(([, sel]) => !$(sel).hidden);
  return open ? open[0] : null;
}
let hqTimer;
$("#hq").addEventListener("input", () => { clearTimeout(hqTimer); hqTimer = setTimeout(search, 350); });
["#hfolder", "#hsort", "#hdays"].forEach(sel => $(sel).addEventListener("change", search));
$("#histbias").addEventListener("click", e => {
  if (!e.target.closest("#hall")) return;
  $("#hfolder").value = ""; $("#histbias").hidden = true; search();
});
// One range for both cards: picking it on either sets the other (they had
// different choices, and 90 days of failures could not be asked for:
// persona runs, 2026-11-24).
$("#days").onchange = () => { $("#cdays").value = $("#days").value; loadInsights(); };
$("#pjpick").onchange = () => { projFor = $("#pjpick").value; loadProject(); };
$("#pjrefresh").onclick = () => loadProject();
// A new dispatcher came up: load its page, on the same session. The prompt
// box's draft is already in localStorage.
function reloadForNewDispatcher(){
  noteDraft();
  location.replace(location.pathname + (selected ? "?session=" + encodeURIComponent(selected) : ""));
}

// Named, so a popped-out Chat Matrix or Map can find this window again;
// opened by one to show a session, it selects that session once it is
// listed, and opened with ?view=matrix or ?view=map, it shows that view
// (once views.js, after this file, has loaded).
window.name = "imperatorium-main";
{
  const q = new URLSearchParams(location.search), asked = q.get("session"), v = q.get("view");
  if (asked) follow(asked);
  if (v === "matrix" || v === "map") addEventListener("DOMContentLoaded", () => setView(v), {once: true});
  if (asked || v) history.replaceState(null, "", location.pathname);
}

// -- quick phrases -----------------------------------------------------------
// The Settings window's phrase list, opened from the prompt box by its own
// shortcut. Read when opened, so a change in Settings needs no reload.
let quick = {key: "ctrl+space", phrases: []}, qsel = 0;
async function loadQuick(){
  try { const d = await get("/api/quick"); if (d.ok) quick = d; } catch (e) {}
}
function quickHits(){
  const q = $("#qq").value.trim().toLowerCase();
  return (quick.phrases || []).map((p, i) => ({p, i}))
    .filter(h => !q || h.p.toLowerCase().includes(q));
}
function drawQuick(){
  const hit = quickHits();
  qsel = Math.max(0, Math.min(qsel, hit.length - 1));
  $("#qlist").innerHTML = hit.map((h, n) =>
    `<div class="ji${n === qsel ? " on" : ""}" data-qi="${h.i}"><span class=qn>${h.i < 9 ? h.i + 1 : ""}</span>` +
    `<span>${esc(h.p)}</span></div>`).join("") ||
    `<div class=note>${(quick.phrases || []).length ? "no match"
      : "No phrases yet - add them in Settings, under Quick phrases."}</div>`;
  const on = $("#qlist .ji.on");
  if (on) on.scrollIntoView({block: "nearest"});
}
async function openQuick(show){
  $("#quickbox").hidden = !show;
  if (!show){ $("#prompt").focus(); return; }
  $("#qq").value = ""; qsel = 0; drawQuick(); $("#qq").focus();
  await loadQuick(); drawQuick();
}
// Into the prompt box at the cursor, replacing a selection, with a space
// either side where it would otherwise run into the text around it.
function takeQuick(i){
  const phrase = (quick.phrases || [])[i];
  openQuick(false);
  if (phrase == null) return;
  const box = $("#prompt"), v = box.value;
  const a = box.selectionStart ?? v.length, b = box.selectionEnd ?? v.length;
  const before = a && !/\s$/.test(v.slice(0, a)) ? " " : "";
  const after = b < v.length && !/^\s/.test(v.slice(b)) ? " " : "";
  box.setRangeText(before + phrase + after, a, b, "end");
  box.focus();
  noteDraft();
}
$("#qq").addEventListener("input", () => { qsel = 0; drawQuick(); });
$("#qq").addEventListener("keydown", e => {
  const hit = quickHits();
  // Up on the first phrase is the last (2026-12-07, user request), and Down
  // on the last the first.
  if (e.key === "ArrowDown"){ e.preventDefault(); qsel = wrapStep(qsel, 1, hit.length); drawQuick(); }
  else if (e.key === "ArrowUp"){ e.preventDefault(); qsel = wrapStep(qsel, -1, hit.length); drawQuick(); }
  else if (e.key === "Enter"){ e.preventDefault(); if (hit[qsel]) takeQuick(hit[qsel].i); }
  else if (e.key === "Escape" || comboOf(e) === quick.key){ e.preventDefault(); openQuick(false); }
  // A digit picks by number until something has been typed to filter with.
  else if (/^[1-9]$/.test(e.key) && !$("#qq").value && !e.ctrlKey && !e.altKey && !e.metaKey){
    e.preventDefault(); if (+e.key <= (quick.phrases || []).length) takeQuick(+e.key - 1);
  }
});
$("#qlist").addEventListener("click", e => {
  const el = e.target.closest("[data-qi]");
  if (el) takeQuick(+el.dataset.qi);
});
$("#quickbox").addEventListener("click", e => { if (e.target.id === "quickbox") openQuick(false); });
loadQuick();

$("#jq").addEventListener("input", () => { jsel = 0; drawJump(); });
$("#jq").addEventListener("keydown", e => {
  const hit = jumpHits();
  if (e.key === "ArrowDown"){ e.preventDefault(); jsel = wrapStep(jsel, 1, hit.length); drawJump(); }
  else if (e.key === "ArrowUp"){ e.preventDefault(); jsel = wrapStep(jsel, -1, hit.length); drawJump(); }
  else if (e.key === "Enter"){ e.preventDefault(); const s = hit[jsel]; openJump(false); if (s) pick(key(s)); }
  else if (e.key === "Escape"){ e.preventDefault(); openJump(false); }
});
// One listener for the whole list, so a redraw binds nothing: the clicks
// land on whatever is there now. The small controls inside a tile come first
// and end the click, as their own handlers did by stopping it.
$("#sessions").addEventListener("click", e => {
  const t = e.target;
  let el;
  if ((el = t.closest("[data-unreview]"))) return unreview(el.dataset.unreview);
  if ((el = t.closest("[data-pin]"))) return savePrefs({pinned: toggleIn("pinned", el.dataset.pin)});
  if ((el = t.closest("[data-arch]"))) return savePrefs({archived: toggleIn("archived", el.dataset.arch)});
  if ((el = t.closest("[data-close]"))) return closeSession(el.dataset.close);
  if ((el = t.closest("[data-dismiss]"))) return dismissSession(el.dataset.dismiss);
  if ((el = t.closest("[data-force]"))) return forceRemove(el.dataset.force);
  if ((el = t.closest("[data-termfocus]"))) return showTerminal(el.dataset.termfocus);
  if (t.closest("[data-retry]")) return retryHosts();
  if ((el = t.closest(".badge.pr"))){ openWeb(el.dataset.url); return; }
  if (t.closest("#archfold")){ showArchived = !showArchived; drawSessions(); return; }
  if ((el = t.closest("[data-fam]"))) return famClicked(el.dataset.fam);
  // A fork's or Helper's mark: where it hangs, on the Map (2026-12-18).
  if ((el = t.closest("[data-mapof]"))) return showOnMap(el.dataset.mapof);
  const s = t.closest(".s");
  if (!s) return;
  if (t.closest("[data-hookerr]")) return openHookHelp();
  if (t.closest("[data-tasks-toggle]")) return foldTasks(!tasksOpen);
  if (t.closest("[data-done-toggle]")) return foldDone(!doneOpen);
  if (t.closest("[data-tasks-map]")){ const c = current(); if (c) showOnMap(mapIdOf(c)); return; }
  const item = t.closest("[data-task]");
  if (item && s.dataset.k === selected) return item.dataset.task === "hooks" ? openHookHelp() : openTask(item.dataset.task);
  closeTask();
  select(s.dataset.k);
});

$("#jlist").addEventListener("click", e => {
  const el = e.target.closest("[data-jk]");
  if (el){ openJump(false); pick(el.dataset.jk); }
});
$("#jumpbox").addEventListener("click", e => { if (e.target.id === "jumpbox") openJump(false); });
document.addEventListener("keydown", e => {
  const k = (e.key || "").toLowerCase(), ctl = (e.ctrlKey || e.metaKey) && !e.altKey;
  if (ctl && k === "k"){ e.preventDefault(); openJump($("#jumpbox").hidden); return; }
  if (ctl && k === "f" && view === "session" && tab === "log"){ e.preventDefault(); openFind(true); return; }
  if (!$("#jumpbox").hidden || !$("#newbox").hidden || !$("#spawnbox").hidden || !$("#histbox").hidden || !$("#insightbox").hidden || !$("#projbox").hidden || !$("#hookbox").hidden || !$("#slashbox").hidden) return;
  if (e.altKey && !e.ctrlKey && /^[1-9]$/.test(e.key)){ e.preventDefault(); pick(visibleKeys()[+e.key - 1]); return; }
  if (e.altKey && !e.ctrlKey && k === "n"){ e.preventDefault(); goWaiting(); return; }
  // Esc in the prompt box stops a working session's turn, as at its
  // terminal; with nothing to stop it leaves the box, as before.
  if (typing(e)){
    if (e.key === "Escape" && e.target.id === "prompt"){
      if (view === "session" && canStop(current())){ e.preventDefault(); stopTurn(); }
      else e.target.blur();
    }
    return;
  }
  if (e.ctrlKey || e.altKey || e.metaKey) return;
  // A / D answer the first permission request in the Decision Bar, as the
  // number keys answer a question card (Allow and Deny needed the mouse).
  // Only a fresh press (a held key repeats), and only a button the person
  // can see (the bar is hidden in the Map view but still in the page).
  const shown = b => !!b && b.offsetParent !== null;
  const verdict = decisionKey(k, shown($(permissionButton())));
  if (verdict){
    e.preventDefault();
    if (e.repeat) return;
    if (performance.now() - decideDrawnAt < DECIDE_SETTLE_MS)
      $("#say").textContent = "the requests just changed - check which one is first and press again";
    else $(permissionButton(verdict)).click();
    return;
  }
  if (k === "j"){ e.preventDefault(); stepSession(1); }
  else if (k === "k"){ e.preventDefault(); stepSession(-1); }
  else if (k === "n"){ e.preventDefault(); goWaiting(); }
  else if (e.key === "/"){ e.preventDefault(); $("#filter").focus(); }
});

let findTimer;
$("#cfind").addEventListener("input", () => { clearTimeout(findTimer); findTimer = setTimeout(runFind, 200); });
$("#cfilter").onchange = runFind;
$("#cfind").addEventListener("keydown", e => {
  if (e.key === "Enter"){ e.preventDefault(); goFind(e.shiftKey ? 1 : -1); }
});
// The find window: the Find button (or ctrl+F) opens it with the box ready;
// the button again, its close, or Esc in it closes it and clears the find,
// so no highlights are left behind with nothing on screen to explain them.
// It is not modal: the chat stays usable while it is open.
function openFind(on){
  $("#findpop").hidden = !on;
  $("#findbtn").classList.toggle("on", on);
  $("#findbtn").setAttribute("aria-expanded", String(on));
  if (on){ $("#cfind").focus(); $("#cfind").select(); return; }
  if (finds.q || finds.filter){ resetFind(); drawLog(); }
  else resetFind();
}
$("#findbtn").onclick = () => openFind($("#findpop").hidden);
$("#cfclose").onclick = () => { openFind(false); $("#findbtn").focus(); };
$("#findpop").addEventListener("keydown", e => {
  if (e.key === "Escape"){ e.preventDefault(); e.stopPropagation(); openFind(false); $("#findbtn").focus(); }
});
$("#cfprev").onclick = () => goFind(-1);
$("#cfnext").onclick = () => goFind(1);
$("#cdays").onchange = () => { $("#days").value = $("#cdays").value; loadInsights(); };

loadPrefs().then(tick);
openStream();
procLoop();
