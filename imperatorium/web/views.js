// -- the Chat Matrix and the Map in the main window (2026-12-12) ---------------
// User request: the Matrix Button and the Map Button beside it show the Chat
// Matrix (matrix.js) or the Task Map (taskmap.js) where the chat goes, as
// Fleet does. Pop out moves either to a window of its own (/matrix, /map)
// that can sit on another screen, and that window's Back to main window
// brings it back here. Both show the whole system, not one session, so the
// prompt box and the session's controls step aside while one shows.
const SYS = {
  matrix: {el: "#matrixview", btn: "#matrixbtn", url: "/matrix", title: "Chat Matrix",
           sub: "every running session at once - double-click a tile to open its conversation"},
  map: {el: "#mapview", btn: "#mapbtn", url: "/map", title: "Map", sub: MAP_SUB},
};
for (const v of Object.values(SYS)) v.tip = $(v.btn).title;
$("#mapview").innerHTML = mapFrameHtml();

// -- popped out ---------------------------------------------------------------------
// A popped-out window says it is up once a second on its channel (poppedOut,
// in shared.js); a silence of 2.5 s means it closed. `win` is the handle
// while this page has one: a reload loses it, and the channel still works.
const pops = {};
for (const which of Object.keys(SYS)){
  pops[which] = {win: null, seen: 0,
    channel: "BroadcastChannel" in window ? new BroadcastChannel("imperatorium-" + which) : null};
  if (pops[which].channel) pops[which].channel.onmessage = e => popHeard(which, e.data);
}
function popUp(which){
  const p = pops[which];
  return (p.win && !p.win.closed) || Date.now() - p.seen < 2500;
}
// What a popped-out window says: it is up, it closed, open this session's
// conversation (answered, so it does not open another main window), or
// put me back where the chat goes.
function popHeard(which, m){
  const p = pops[which];
  if (m && m.select){
    p.channel.postMessage({selected: m.select});
    if (sessions.some(x => key(x) === m.select)) select(m.select); else follow(m.select);
    window.focus();
    return;
  }
  if (m && m.dock){
    p.channel.postMessage({docked: true});
    p.win = null;
    p.seen = 0;
    openSysView(which);
    window.focus();
    return;
  }
  if (m === "open" || m === "closed"){
    p.seen = m === "open" ? Date.now() : 0;
    drawSysButtons();
  }
}
// Its own window, 85% of the screen. One already up is brought forward,
// not opened again: without a handle (this page reloaded) it is found by
// its name, and a window that turns out new is pointed at the view. False
// when the browser blocked it.
function popOut(which){
  const p = pops[which], name = "imperatorium-" + which, url = SYS[which].url;
  const size = `popup,width=${Math.round(screen.availWidth * .85)},height=${Math.round(screen.availHeight * .85)}`;
  let win = p.win && !p.win.closed ? p.win : null;
  if (!win && popUp(which)){
    win = window.open("", name, size);
    try { if (win && win.location.href === "about:blank") win.location.href = url; } catch (e) {}
  }
  if (!win) win = window.open(url, name, size);
  if (!win){
    $("#say").textContent = `the browser blocked the ${SYS[which].title} window - allow pop-ups for this page`;
    return false;
  }
  p.win = win;
  try { win.focus(); } catch (e) {}
  drawSysButtons();
  return true;
}

// -- where the chat goes ------------------------------------------------------------
// The session stays selected behind the view, so leaving it (a tile, j/k,
// the button again) goes straight back to the session.
function openSysView(which){
  if (view !== which){
    if (view === "fleet") leaveFleet();
    leaveSysView();
    closeTask();
    if (!$("#findpop").hidden) openFind(false);
    view = which;
    $("#app").classList.add("sys", which);
    $("#sessionpane").hidden = true;
    $(SYS[which].el).hidden = false;
    setText($("#title"), SYS[which].title);
    $("#sub").textContent = SYS[which].sub;
    $("#sub").dataset.sig = "";
    $("#sub").title = "";
    drawSessions();
  }
  if (which === "map"){ drawMap(); loadMap(); } else matrixShow(true);
  drawSysButtons();
}
function leaveSysView(){
  const was = view;
  if (!SYS[was]) return;
  view = "session";
  $("#app").classList.remove("sys", was);
  $(SYS[was].el).hidden = true;
  $("#sessionpane").hidden = false;
  if (was === "matrix") matrixShow(false);
  drawSysButtons();
}
function backToChat(){
  if (selected) select(selected); else setView("session");
}

// -- the buttons ---------------------------------------------------------------------
// Lit while their view shows, here or in its own window. A click shows it
// here; again, it goes back to the chat; popped out, it brings that window
// forward. The Map Button turns amber while something on the Map needs you.
let mapNeeds = 0;
function drawSysButtons(){
  for (const [which, v] of Object.entries(SYS)){
    const b = $(v.btn), here = view === which, up = popUp(which);
    b.classList.toggle("on", here || up);
    b.setAttribute("aria-pressed", here || up ? "true" : "false");
    const needs = which === "map" && mapNeeds ? ` - ${mapNeeds} need${mapNeeds === 1 ? "s" : ""} you` : "";
    b.title = v.tip + needs + (here ? " (click: back to the chat)" : up ? " (in its own window - click: bring it forward)" : "");
  }
  $("#mapbtn").classList.toggle("attn", !!mapNeeds);
}
function sysButton(which){
  if (view === which) backToChat();
  else if (popUp(which)) popOut(which);
  else openSysView(which);
}
$("#matrixbtn").onclick = () => sysButton("matrix");
$("#mapbtn").onclick = () => sysButton("map");
$("#popbtn").onclick = () => { if (SYS[view] && popOut(view)) backToChat(); };
whileVisible(1000, drawSysButtons);

mapHost.shown = () => view === "map";
mapHost.openSession = k => select(k);
mapHost.counted = m => {
  const n = (m && m.counts.needs) || 0;
  if (n !== mapNeeds){ mapNeeds = n; drawSysButtons(); }
};
matrixHost.open = sid => { if (sessions.some(x => key(x) === sid)) select(sid); else follow(sid); };
drawSysButtons();
