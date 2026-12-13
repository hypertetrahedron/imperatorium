// -- the Map in its own window ----------------------------------------------------
// Popped out of the main window (Pop out, where the Map shows there), so it
// can sit on another screen. Back to main window closes it and shows the Map
// where the chat goes again. It reads the session list itself, for the
// cards' states and names: pushed down /api/stream as the main window has
// it, asked for every 3 s while the stream is down.
let sessions = [];
const mapPop = poppedOut("map");
mapHost.shown = () => true;
mapHost.openSession = k => mapPop.open(k);
mapHost.counted = m => {
  const n = (m && m.counts.needs) || 0;
  document.title = n ? `Map - ${n} need${n === 1 ? "s" : ""} you` : "Map";
};
$("#mapview").innerHTML = mapFrameHtml(`<button class=tiny id=mapdock title="close this window and show the Map in the main window, where the chat goes">Back to main window</button>`);
$("#mapdock").onclick = () => mapPop.dock();

function gotSessions(list){
  sessions = list || [];
  $("#gone").hidden = true;
  drawMap();
}
let sessionsPushed = false;
function openSessionStream(){
  if (!("EventSource" in window)) return;
  const es = new EventSource("/api/stream");
  es.addEventListener("sessions", e => {
    let d;
    try { d = JSON.parse(e.data); } catch (x) { return; }
    sessionsPushed = true;
    gotSessions(d.sessions);
  });
  // A restarted dispatcher may serve different code: reload on it.
  es.onopen = () => checkBoot(() => location.reload());
  es.onerror = () => { sessionsPushed = false; };
}
async function pollSessions(){
  if (sessionsPushed) return;
  try { gotSessions((await get("/api/sessions")).sessions); }
  catch (e) { $("#gone").hidden = false; }
}
openSessionStream();
pollSessions();
whileVisible(3000, pollSessions);
whileVisible(10000, () => checkBoot(() => location.reload()));
drawMap();
