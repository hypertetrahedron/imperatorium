// -- clock times ---------------------------------------------------------------
// How the window says a time of day: the chat's Display Times, and the Map's
// cards and timeline (in the main window and in its own, /map).

// Settings > Chat > Times shown in (2026-12-07, user request: models often
// say times in UTC): "local", "utc" or "both". Kept in this browser, like
// Display Times itself; a change in Settings redraws the chat at once.
const TIME_ZONES = ["local", "utc", "both"];
const zoneOf = v => TIME_ZONES.includes(v) ? v : "local";
let timeZone = "local";
try { timeZone = zoneOf(localStorage.getItem("imperatorium.timezone")); } catch (e) {}
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// Pure: the stamp for a block written at `at` (ISO), seen at `now` (ms), in
// `zone` (TIME_ZONES): "14:05" today, "Nov 14 14:05" before - "today" as
// that zone's calendar has it - with UTC said as "19:05 UTC" and both as
// "14:05 · 19:05 UTC"; null when there is no time. The title has both.
function blockTime(at, now, zone){
  const d = new Date(at || "");
  if (!at || isNaN(d)) return null;
  const p = n => String(n).padStart(2, "0");
  const n = new Date(now);
  const one = utc => {
    const get = k => d[(utc ? "getUTC" : "get") + k]();
    const day = utc ? n.getUTCFullYear() === get("FullYear") && n.getUTCMonth() === get("Month") && n.getUTCDate() === get("Date")
      : d.toDateString() === n.toDateString();
    return (day ? "" : MONTHS[get("Month")] + " " + get("Date") + " ") + p(get("Hours")) + ":" + p(get("Minutes"));
  };
  zone = zoneOf(zone);
  const text = zone === "utc" ? one(true) + " UTC" : zone === "both" ? one(false) + " · " + one(true) + " UTC" : one(false);
  return {text, title: d.toLocaleString() + " · " + d.toISOString().slice(0, 16).replace("T", " ") + " UTC"};
}
