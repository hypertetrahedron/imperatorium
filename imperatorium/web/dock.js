// -- the dock: a pane in the chat's place or beside it (2026-12-25) -------------------
// User request: the file viewer (fileview.js) opens "in window" or "split
// screen", chosen as it opens, and the layout is meant for other features
// too. The dock is one pane with a header (a title, a line under it, its
// owner's tools, the layout switch and close) and a body its owner draws.
//   full:  in the window - the chat's place (the main column steps aside);
//          another session or view (Fleet, the Map, the Matrix) takes the
//          place back, as Esc and close do.
//   split: beside the chat, which stays as it was and keeps working; the
//          grip between them sets the share (double-click: half and half),
//          kept across opens. A narrow window shows it as full.
// One owner at a time: another dockOpen takes the dock, and the owner it
// took it from hears so through its onClose.
//
// An owner calls dockOpen({owner, layout, title, sub, subTitle, onClose})
// for the body element, dockHead(...) to retitle, dockTools(html) for its
// buttons (it handles their clicks itself, on #docktools), and dockClose().
const DOCK_LAYOUTS = {
  full: {label: "Split screen", tip: "put it beside the chat instead"},
  split: {label: "Fill window", tip: "give it the chat's place instead"},
};
let dockNow = null;
let dockShare = 0.5;
try { dockShare = Math.min(.8, Math.max(.2, parseFloat(localStorage.getItem("imperatorium.dockShare")) || .5)); } catch (e) {}

function dockOpen(o){
  if (dockNow && dockNow.owner !== o.owner) dockLeft();
  dockNow = {owner: o.owner, layout: o.layout === "full" ? "full" : "split", onClose: o.onClose || null};
  dockHead(o.title, o.sub, o.subTitle);
  dockTools("");
  $("#dock").hidden = false;
  dockLayout(dockNow.layout);
  const body = $("#dockbody");
  body.scrollTop = 0;
  return body;
}
// Its owner told it has lost the dock (closed, or taken by another).
function dockLeft(){
  const was = dockNow;
  dockNow = null;
  if (was && was.onClose) try { was.onClose(); } catch (e) {}
}
function dockHead(title, sub, subTitle){
  setText($("#dockname"), title || "");
  setText($("#docksub"), sub || "");
  $("#docksub").title = subTitle || sub || "";
}
function dockTools(html){ setHtml("#docktools", html); }
function dockShown(owner){ return !!dockNow && (!owner || dockNow.owner === owner); }

function dockLayout(layout){
  if (!dockNow) return;
  dockNow.layout = layout === "full" ? "full" : "split";
  const full = dockNow.layout === "full", app = $("#app");
  app.classList.toggle("dock-full", full);
  app.classList.toggle("dock-split", !full);
  $("#dockgrip").hidden = full;
  const L = DOCK_LAYOUTS[dockNow.layout], b = $("#docklayout");
  b.textContent = L.label;
  b.title = L.tip;
  dockSize();
}
// The split's share of the room right of the session list.
function dockSize(){
  const side = $("#side").offsetWidth || 0;
  $("#dock").style.flexBasis = dockNow && dockNow.layout === "split"
    ? `calc((100% - ${side}px) * ${dockShare.toFixed(3)})` : "";
}
function dockClose(){
  if (!dockNow) return;
  dockLeft();
  const app = $("#app");
  app.classList.remove("dock-full", "dock-split");
  $("#dock").hidden = true;
  $("#dockgrip").hidden = true;
  $("#dockbody").innerHTML = "";
  $("#dockbody").className = "";
  dockTools("");
  const p = $("#prompt");
  if (p && p.offsetParent) p.focus();
}
// Another session or view wants the main column: a full dock gives it back.
function dockYield(){ if (dockNow && dockNow.layout === "full") dockClose(); }

$("#dockclose").onclick = () => dockClose();
$("#docklayout").onclick = () => { if (dockNow) dockLayout(dockNow.layout === "full" ? "split" : "full"); };

// -- the grip ---------------------------------------------------------------------
function dockSetShare(f){
  dockShare = Math.min(.8, Math.max(.2, f));
  try { localStorage.setItem("imperatorium.dockShare", dockShare.toFixed(3)); } catch (e) {}
  dockSize();
}
$("#dockgrip").addEventListener("pointerdown", e => {
  if (e.button !== 0) return;
  e.preventDefault();
  const grip = e.currentTarget, app = $("#app").getBoundingClientRect(), left = $("#side").getBoundingClientRect().right;
  grip.classList.add("drag");
  grip.setPointerCapture(e.pointerId);
  const move = ev => dockSetShare((app.right - ev.clientX) / Math.max(1, app.right - left));
  const up = () => {
    grip.classList.remove("drag");
    grip.removeEventListener("pointermove", move);
    grip.removeEventListener("pointerup", up);
    grip.removeEventListener("pointercancel", up);
  };
  grip.addEventListener("pointermove", move);
  grip.addEventListener("pointerup", up);
  grip.addEventListener("pointercancel", up);
});
$("#dockgrip").addEventListener("dblclick", () => dockSetShare(.5));
$("#dockgrip").addEventListener("keydown", e => {
  if (e.key === "ArrowLeft" || e.key === "ArrowRight"){
    e.preventDefault();
    dockSetShare(dockShare + (e.key === "ArrowLeft" ? .05 : -.05));
  }
});

// Esc closes it: from inside it, or anywhere while it fills the window -
// after an open pop-up, menu or the Path Menu, which Esc closes first.
document.addEventListener("keydown", e => {
  if (e.key !== "Escape" || e.defaultPrevented || !dockNow) return;
  if (!$("#pathmenu").hidden || document.querySelector("details.menu[open]")) return;
  if (typeof openPopupName === "function" && openPopupName()) return;
  if (!$("#newbox").hidden || !$("#spawnbox").hidden) return;
  if (dockNow.layout !== "full" && !$("#dock").contains(document.activeElement)) return;
  e.preventDefault();
  dockClose();
});
