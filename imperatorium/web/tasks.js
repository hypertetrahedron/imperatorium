// -- what the session is waiting on ------------------------------------------
// The shells, monitors and subagents the selected session has going, for its
// tile's task list (an item there opens in place of the chat). The strip of
// their output that sat under the chat went 2026-11-15: the tile shows it.
let procTasks = [], procFor = null;

function procWanted(){
  const s = current(), w = (s && s.work) || {};
  return view === "session" && tab === "log" && s && (s.remote ? !!s.pid || !!s.status : w.alive);
}

let remoteAskedAt = 0;
// Pure: whether the task list is asked for again on this tick: always for a
// newly opened session or one with something running; else every 4th.
function procsDue(s, same, shown, tick){
  if (!same || shown) return true;
  const t = (s && (s.tasks || {})) || {};
  const busy = Object.values(t).some(n => n > 0) || (s && s.status === "busy");
  return !!busy || tick % 4 === 0;
}
async function loadProcs(){
  const want = selected;
  if (!procWanted()){ procTasks = []; procFor = want; drawProcs(); return; }
  const s = current();
  if (s && s.remote && procFor === want && Date.now() - remoteAskedAt < 3000) return;
  // Nothing running by the row's count: asked every fourth tick, not every
  // one (it was the window's busiest call: persona runs, 2026-11-24).
  if (!procsDue(s, procFor === want, procTasks.length, ticks)) return;
  if (s && s.remote) remoteAskedAt = Date.now();
  loadTaskExtra();
  let d;
  try { d = await get("/api/awaited?session=" + encodeURIComponent(want)); } catch (e) { return; }
  if (want !== selected || !d.ok) return;
  procTasks = d.tasks || []; procFor = want;
  drawProcs();
}

function drawProcs(){
  drawTileTasks();
  drawTaskView();
  drawStatus();
}

// -- the session's tasks, in its tile ------------------------------------------
// The open tile ends in a folded list of what the session has going: the
// tool call in flight, background shells, monitors, subagents (each with the
// call it is in the middle of beneath it), scheduled wakeups, the processes
// its shells started, its MCP servers and any hook failures. What ended in
// the last half hour waits under its own folded "Recently completed" row.
// An item opens in place of the chat (the tool call jumps to it in the chat
// instead); a click anywhere else on the tile, Chat, or Escape returns.
// Teammates waiting for a message fold under their own "Idle Agents" row,
// between what runs and what ended; one that takes up work again is back
// among the running rows on the next poll.
let tasksOpen = false, doneOpen = false, idleOpen = false, watchesOpen = false, scheduledOpen = false, taskView = null, taskLast = null, tvShown = "";
try {
  tasksOpen = localStorage.getItem("imperatorium.tasksOpen") === "1";
  doneOpen = localStorage.getItem("imperatorium.doneOpen") === "1";
  idleOpen = localStorage.getItem("imperatorium.idleOpen") === "1";
  watchesOpen = localStorage.getItem("imperatorium.watchesOpen") === "1";
  scheduledOpen = localStorage.getItem("imperatorium.scheduledOpen") === "1";
} catch (e) {}
const TASK_MARK = {tool: "tool", shell: "$", monitor: "mon", agent: "agent", wakeup: "wake",
                   process: "proc", mcp: "mcp", hooks: "hook", watch: "watch", other: "task", helper: "help"};
const TASK_KINDS_SAID = [["tool", "tool call"], ["shell", "shell"], ["monitor", "monitor"],
                         ["agent", "subagent"], ["helper", "Helper"], ["wakeup", "wakeup"], ["process", "process"]];
const LIVE_KINDS = new Set(["shell", "monitor", "agent", "wakeup", "helper"]);

// Pure: {running, idle, done, extra, watches, scheduled, mcp} for row `s`, given what
// /api/awaited said. `idle` is teammates waiting for a message; `extra` is
// what describes the session rather than runs in it; `watches` are its
// artifact watches, drawn under a Watches line of their own; `scheduled`
// what it set to run later (a wakeup or cron job, soonest first), under a
// Scheduled line of its own below Watches (2026-12-14); `mcp` (its MCP
// servers) is drawn apart from the Task List, as a line of the tile's own
// summary.
function taskList(s, tasks){
  const out = {running: [], idle: [], done: [], extra: [], watches: [], scheduled: [], mcp: null};
  if (!s) return out;
  if (s.doing && (RUNNING[s.status] || s.state === "working"))
    out.running.push({id: "tool", kind: "tool", label: s.doing, started: s.doing_since});
  for (const t of tasks || []){
    if (t.done) out.done.push(t);
    else if (t.idle) out.idle.push(t);
    else if (t.kind === "mcp") out.mcp = t;
    else if (t.kind === "wakeup") out.scheduled.push(t);
    else if (LIVE_KINDS.has(t.kind)) out.running.push(t);
    else out.extra.push(t);
  }
  const n = (s.work || {}).processes || 0;
  if (n) out.running.push({id: "processes", kind: "process", count: n,
                           label: n + (n === 1 ? " process" : " processes") + " started by its shells"});
  // Work only Claude Code's Stop hook reports (an MCP task, a workflow): it
  // counts as running (the dispatcher waits on it), but the transcript has
  // no output for it to show (2026-11-28: it was counted and never named).
  for (const t of s.other_tasks || [])
    out.running.push({id: "other:" + t.id, kind: "other",
                      label: [t.type, t.description].filter(Boolean).join(" · ") || "a task"});
  // The live subscription Claude Code arms on an artifact the session
  // published: it describes the session (comments reach it) rather than runs
  // in it, so it is not counted as running (2026-11-28: it read as a monitor).
  for (const w of s.artifact_watches || [])
    out.watches.push({id: "watch:" + (w.id || w.url), kind: "watch", url: w.url,
                      label: w.url || "an artifact"});
  out.scheduled.sort((a, b) => (a.fires_at || Infinity) - (b.fires_at || Infinity));
  return out;
}
// Pure: "2 shells · 1 subagent · 3 processes", or "none running". Every row
// in `list` is counted (a processes row by how many it stands for), so the
// heading never says none above a running row. Idle teammates are counted
// on their own row, not here.
function taskSummary(list){
  const n = {};
  for (const t of list){
    const k = TASK_KINDS_SAID.some(([w]) => w === t.kind) ? t.kind : "task";
    n[k] = (n[k] || 0) + (t.count || 1);
  }
  const said = TASK_KINDS_SAID.concat([["task", "task"]]).filter(([k]) => n[k])
    .map(([k, w]) => n[k] + " " + w + (n[k] === 1 ? "" : w.endsWith("s") ? "es" : "s"));
  return said.join(" · ") || "none running";
}
const taskWhen = (t, now) => t.done ? (t.ended ? age(t.ended) + " ago" : "")
  : t.kind === "wakeup" ? schedWhen(t, now)
  : age(t.started);
// Pure: when a scheduled job runs: "14:07 · in 3 h", "due" once its time is
// past (a job runs only while its session is idle), "" with no time.
function schedWhen(t, now){
  if (!t.fires_at) return "";
  if (t.fires_at <= now) return "due";
  return clock(t.fires_at, {zone: timeZone}) + " · in " + age(2 * now - t.fires_at);
}
// What set a scheduled job, as its row's mark says it.
const SCHED_MARK = {CronCreate: "cron", ScheduleWakeup: "wake", schtasks: "task", "Register-ScheduledTask": "task",
                    crontab: "cron", at: "at", "systemd-run": "timer", "systemd timer": "timer", launchd: "launchd"};
// Pure: a scheduled job's details, for its row's tooltip and its view.
function schedLines(t, now){
  const at = f => f ? new Date(f * 1000).toLocaleString([], {weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit"}) : "";
  // A job left to the machine's own scheduler (a Windows task, a cron line,
  // a timer) outlives the session, and runs whether or not it is idle.
  if (t.outlives_session) return [
    (t.source || "the machine's scheduler") + (t.cron ? ": " + t.cron : "") + (t.host ? ", on " + t.host : ""),
    t.fires_at ? "Next run: " + at(t.fires_at) + (t.fires_at > now ? " (in " + age(2 * now - t.fires_at) + ")" : "") +
      (t.state ? " - Windows says it is " + t.state : "")
      : t.confirmed ? "Windows says it has no next run" + (t.state ? " (" + t.state + ")" : "") + "." : "When: as the command said; not checked with the machine.",
    "It outlives its session: the machine runs it until it is deleted.",
  ];
  return [
    (t.source || "a scheduled job") + (t.recurring ? ", repeating" + (t.cron ? " (" + t.cron + ")" : "") : t.cron ? " (" + t.cron + ")" : ""),
    t.fires_at ? "Next run: " + at(t.fires_at) + (t.fires_at > now ? " (in " + age(2 * now - t.fires_at) + ")" : " - due, once the session is idle") : "",
    t.late_up_to >= 60 ? "Claude Code may run it up to " + Math.round(t.late_up_to / 60) + " min late." : "",
    t.expires_at ? "Its last run: " + at(t.expires_at) + " (a repeating job ends after 30 days)." : "",
    "It ends with its session.",
  ].filter(Boolean);
}
const STATUS_WORD = {completed: "done", failed: "failed", killed: "killed", stopped: "stopped",
                     cancelled: "cancelled", fired: "fired", "timed out": "timed out"};
function foldTasks(open){
  tasksOpen = open;
  try { localStorage.setItem("imperatorium.tasksOpen", open ? "1" : "0"); } catch (e) {}
  drawTileTasks();
}
function foldDone(open){
  doneOpen = open;
  try { localStorage.setItem("imperatorium.doneOpen", open ? "1" : "0"); } catch (e) {}
  drawTileTasks();
}
function foldIdle(open){
  idleOpen = open;
  try { localStorage.setItem("imperatorium.idleOpen", open ? "1" : "0"); } catch (e) {}
  drawTileTasks();
}
function foldScheduled(open){
  scheduledOpen = open;
  try { localStorage.setItem("imperatorium.scheduledOpen", open ? "1" : "0"); } catch (e) {}
  drawTileTasks();
}
function foldWatches(open){
  watchesOpen = open;
  try { localStorage.setItem("imperatorium.watchesOpen", open ? "1" : "0"); } catch (e) {}
  drawTileTasks();
}
function taskRow(t, now, sub, running){
  if (t.kind === "wakeup" && !t.done)
    return `<div class="tki sched${taskView && taskView.id === t.id ? " on" : ""}" data-task="${esc(t.id)}" title="${
      esc([t.prompt || t.label || ""].concat(schedLines(t, now)).filter(Boolean).join("\n") + "\n\nClick for the whole prompt and where it was set.")
    }"><span class=k>${SCHED_MARK[t.source] || TASK_MARK.wakeup}</span><span class=l>${t.recurring ? "&#8635; " : ""}${
      esc(t.label || t.prompt || t.id)}</span><span class=a>${esc(schedWhen(t, now))}</span></div>`;
  if (t.kind === "watch")
    return `<div class="tki" data-watch="${esc(t.url || "")}" title="${
      esc("Claude Code watches this artifact for comments and republishes, and tells the session; nothing waits on it. Click to open it.")
    }"><span class=k>${TASK_MARK.watch}</span><span class=l>${esc(t.label)}</span><span class=a></span></div>`;
  if (t.kind === "other")
    return `<div class="tki run nolink" title="${
      esc("Claude Code reports this task at the end of a turn; it has no output here to show")
    }"><span class=k>${TASK_MARK.other}</span><span class=l>${esc(t.label)}</span><span class=a></span></div>`;
  const on = (taskView && taskView.id === t.id ? " on" : "") +
    (running && t.kind !== "wakeup" ? " run" : "") + (t.idle ? " idle" : "");
  const live = !t.done && t.mtime && now - t.mtime < 5;
  const why = t.kind === "tool" ? "show it in the chat: " : "show it: ";
  const status = t.idle ? `<span class=st title="waiting for a message">idle</span>`
    : t.waiting_for_person ? `<span class="st bad" title="${esc("waiting for you: " + t.waiting_for_person.join("; "))}">asks you</span>`
    : t.done && t.status && t.status !== "completed"
    ? `<span class="st ${t.status === "failed" ? "bad" : ""}">${esc(STATUS_WORD[t.status] || t.status)}</span>` : "";
  // A subagent's own calls are not listed beneath it: opening it shows them.
  return `<div class="tki${on}${t.done ? " done" : ""}${sub ? " sub" : ""}" data-task="${esc(t.id)}" title="${
    esc(why + (t.label || t.id))}"><span class=k>${TASK_MARK[t.kind] || "?"}</span><span class=l>${
    esc(t.label || t.id)}</span>${status}${live ? "<span class=live></span>" : ""}<span class=a>${
    esc(taskWhen(t, now))}</span></div>`;
}
// Pure: the rows under the tile's Tasks header for taskList's `l`. Nothing
// running says so in the header ("Tasks · none running"), not again in a row
// beneath it, so with nothing else to list this is "".
function taskItems(l, now){
  let items = l.running.map(t => taskRow(t, now, false, true)).join("");
  if (l.idle.length)
    items += `<div class="tki grp" data-idle-toggle title="teammates waiting for a message">` +
      `<span class=ar>${idleOpen ? "&#9662;" : "&#9656;"}</span><span class=l>Idle Agents (${l.idle.length})</span></div>` +
      (idleOpen ? l.idle.map(t => taskRow(t, now, true)).join("") : "");
  if (l.done.length)
    items += `<div class="tki grp" data-done-toggle title="tasks that ended in the last half hour">` +
      `<span class=ar>${doneOpen ? "&#9662;" : "&#9656;"}</span><span class=l>Recently completed (${l.done.length})</span></div>` +
      (doneOpen ? l.done.map(t => taskRow(t, now, true)).join("") : "");
  return items + l.extra.map(t => taskRow(t, now)).join("");
}
// -- hook errors --------------------------------------------------------------
// The tile's "hook errors" chip opens a pop-up saying what went wrong and what
// to do (2026-11-18: the chip said nothing more, and nothing opened from it).
// The errors are what Claude Code recorded for the session's Stop hooks, its
// last ten. The chip is for the ones since the hooks last ran cleanly: once a
// later turn's Stop hooks run without an error, they are earlier ones.

// Pure: the hooks row's errors since the Stop hooks last ran cleanly.
const hookErrorsNow = h => !h ? [] : (h.errors || []).filter(e => !h.ok_at || (e.at || 0) > h.ok_at);

// What a hook's error text says went wrong, the first that matches.
const HOOK_KINDS = [
  {re: /not recognized as|command not found|not found|no such file|cannot find|ENOENT/i,
   what: "The hook's program could not be found",
   why: "Claude Code could not start the command - it is not installed, the path is wrong, or it is not on the PATH Claude Code runs it with.",
   fix: "Check the path in the hook's command, or install what it runs."},
  {re: /timed? ?out|timeout|deadline/i,
   what: "The hook took too long",
   why: "Claude Code stopped waiting for it.",
   fix: "Make the hook faster, or give it a longer \"timeout\" (seconds) in its settings entry."},
  {re: /permission denied|access is denied|EACCES|EPERM/i,
   what: "The hook was not allowed to run or to reach a file",
   why: "The system refused it - a script without permission to run, or a file it cannot open.",
   fix: "Check the script can be run (chmod +x on a script) and the files it uses are readable."},
  {re: /ECONNREFUSED|connection refused|actively refused|could not connect|failed to connect|unreachable/i,
   what: "The hook could not reach a service",
   why: "It calls something - a local server, a port, a URL - that did not answer.",
   fix: "Start that service, or check the address the hook uses."},
  {re: /json|parse|unexpected token|invalid output/i,
   what: "Claude Code could not read the hook's output",
   why: "A hook that prints to stdout must print the JSON Claude Code expects, or nothing.",
   fix: "Send the hook's own messages to stderr, or print valid JSON."},
  {re: /exit(ed)? (with )?(code|status)|non-?zero|status \d|code \d/i,
   what: "The hook ran and failed",
   why: "Its command ended with an error code.",
   fix: "Run it yourself to see why (below)."},
];
const HOOK_OTHER = {what: "The hook reported an error", why: "Claude Code recorded the text below.",
                    fix: "Run it yourself to see all of its output (below)."};
const hookKind = text => HOOK_KINDS.find(k => k.re.test(text || "")) || HOOK_OTHER;

// Pure: the program an error says could not be found - bash's "python3:
// command not found", sh's "python3: not found", cmd's and PowerShell's
// "'python3' is not recognized", Windows' Store stub "Python was not
// found" - or null.
function missingProgram(text){
  const t = String(text || "");
  const m = /(?:^|[\s:])([\w.\-\/\\]+): (?:command )?not found/m.exec(t)
    || /'([^']+)' is not recognized as/.exec(t)
    || /The term '([^']+)' is not recognized/.exec(t);
  if (m) return m[1].split(/[\\\/]/).pop();
  return /Python was not found/i.test(t) ? "python" : null;
}
// Pure: which of `hooks` (their commands) the error `text` came from, when
// it names a program that could not be found and one hook runs it; else
// null. (2026-11-21: users read a plugin's missing python3 as Imperatorium's
// error, because the pop-up listed every hook and said one was ours.)
function failingHook(text, hooks){
  const prog = missingProgram(text);
  if (!prog) return null;
  const runs = c => {
    const first = String(c).trim().replace(/^"([^"]+)".*$/, "$1").split(/\s+/)[0];
    const name = first.split(/[\\\/]/).pop().toLowerCase().replace(/\.exe$/, "");
    const want = prog.toLowerCase().replace(/\.exe$/, "");
    return name === want || (want === "python" && /^python3?$/.test(name));
  };
  return (hooks || []).find(runs) || null;
}

// Pure: the pop-up's body for the hooks row `h` of session `s`.
function hookHelpHtml(h, s){
  const errors = (h && h.errors) || [], now = hookErrorsNow(h);
  if (!errors.length) return `<p class=none>No hook errors recorded for this session.</p>`;
  const cwd = (s && s.cwd) || "the session's folder";
  const hooks = [...new Set(errors.flatMap(e => e.hooks || []))];
  const isOurs = c => /imperatorium/i.test(c);
  // The hooks the current errors came from, where the error names them.
  const culprits = [...new Set(now.map(e => failingHook(e.error, e.hooks || hooks)).filter(Boolean))];
  // Ours may be to blame: a named culprit is, or an error that names none
  // came while ours ran.
  const loose = now.filter(e => !failingHook(e.error, e.hooks || hooks));
  const ours = culprits.some(isOurs) || (now.length ? loose : errors).some(e => (e.hooks || hooks).some(isOurs));
  const notOurs = culprits.length > 0 && !ours;
  const kinds = [...new Set(now.map(e => hookKind(e.error)))];
  const errHtml = e => {
    const from = failingHook(e.error, e.hooks || hooks);
    return `<li class="${now.includes(e) ? "" : "old"}"><span class=when>${
      esc(e.at ? clock(e.at) : "")}</span> <b>${esc(e.event || "Stop")}</b> - ${esc(hookKind(e.error).what)}${
      from ? ` - from <code>${esc(from)}</code>${isOurs(from) ? "" : " (not an Imperatorium hook)"}` : ""}<pre>${esc(e.error || "")}</pre></li>`;
  };
  return [
    now.length
      ? `<p>A hook is a command Claude Code runs at a point in a session - these ran when a turn ended (Stop). One that fails does not stop the session, but whatever it was for (a check, a notification, a log) did not happen.</p>`
      : `<p class=ok>The Stop hooks ran without an error at ${esc(clock(h.ok_at))}: these are earlier ones, kept for reference.</p>`,
    kinds.map(k => `<div class=hkkind><b>${esc(k.what)}.</b> ${esc(k.why)} ${esc(k.fix)}</div>`).join(""),
    culprits.length ? `<p class=hkfrom>The failing hook: ${culprits.map(c => `<code>${esc(c)}</code>`).join(", ")}${
      notOurs ? " - not one of Imperatorium's; it comes from your settings or a plugin (run <code>/hooks</code> to see which)." : "."}</p>` : "",
    hooks.length ? `<h4>Stop hooks that ran</h4><ul class=hkcmds>${hooks.map(c => `<li><code>${esc(c)}</code></li>`).join("")}</ul>` : "",
    `<h4>What to do</h4><ol class=hksteps>`,
    `<li>Find the hook: in the session's terminal (View &gt; Show Window) run <code>/hooks</code> - it lists each hook and the settings file it comes from.</li>`,
    `<li>See why it fails: run its command yourself in <code>${esc(cwd)}</code>; or start the session with <code>claude --debug</code>, which logs each hook's full output.</li>`,
    `<li>Fix or remove it where it is set: <code>~/.claude/settings.json</code> (every project), <code>.claude/settings.json</code> or <code>.claude/settings.local.json</code> in the project, or the plugin that adds it (<code>/plugin</code>).</li>`,
    ours ? `<li>${culprits.some(isOurs) && !loose.length ? "It is" : "One of them is"} Imperatorium's own hook. Check the dispatcher answers with <code>imperatorium status</code>; <code>imperatorium install</code> puts its hooks back as they should be.</li>` : "",
    `<li>The chip goes once a later turn's Stop hooks run without an error.</li></ol>`,
    `<h4>Errors (newest last)</h4><ul class=hkerrs>${errors.map(errHtml).join("")}</ul>`,
  ].join("");
}
function hooksRow(){
  return procFor === selected ? (procTasks || []).find(t => t.kind === "hooks") || null : null;
}
function drawHookHelp(){
  const s = current();
  $("#hksub").textContent = s ? nameOf(s) : "";
  $("#hookpane").innerHTML = hookHelpHtml(hooksRow(), s);
}
function openHookHelp(){
  openPopup("hooks", true);
  $("#hookbox [data-popclose]").focus();
}

function drawTileTasks(){
  const box = document.querySelector("#sessions .s.on .tk");
  if (!box) return;
  const s = current(), now = Date.now() / 1000;
  const l = taskList(s, procFor === selected ? procTasks : []);
  const items = taskItems(l, now);
  // The chip is a button of its own beside the header, which folds the list.
  const hooks = l.extra.find(t => t.kind === "hooks");
  const html = `<div class=tkhr><button type=button class=tkh data-tasks-toggle aria-expanded="${tasksOpen}">` +
    `<span class=ar>&#9656;</span>Tasks · ${esc(taskSummary(l.running))}</button>${
      hookErrorsNow(hooks).length ? `<button type=button class="st bad hkchip" data-hookerr title="what went wrong, and what to do">hook errors</button>` : ""
    }</div><div class=tkl>${items}</div>`;
  box.classList.toggle("open", tasksOpen);
  if (box.dataset.sig !== html){ box.innerHTML = html; box.dataset.sig = html; }
  const wbox = document.querySelector("#sessions .s.on .wt");
  if (wbox){
    const w = watchesHtml(l.watches, now);
    wbox.classList.toggle("open", watchesOpen);
    if (wbox.dataset.sig !== w){ wbox.innerHTML = w; wbox.dataset.sig = w; }
  }
  const sbox = document.querySelector("#sessions .s.on .sc");
  if (sbox){
    const h = scheduledHtml(l.scheduled, now);
    sbox.classList.toggle("open", scheduledOpen);
    if (sbox.dataset.sig !== h){ sbox.innerHTML = h; sbox.dataset.sig = h; }
  }
}
// Pure: the open tile's Scheduled line, below Watches and folded like it:
// what the session set to run later, soonest first (2026-12-14, user
// request: an agent acting hours after the last prompt should not be a
// mystery). "" when there is nothing scheduled.
function scheduledHtml(list, now){
  if (!list.length) return "";
  const next = schedWhen(list[0], now);
  return `<button type=button class=tkh data-sched-toggle aria-expanded="${scheduledOpen}" title="${
    esc("what this session set to run later, by itself: wakeups and cron jobs (they end with the session), and jobs it left to the machine's scheduler (they outlive it)")
  }"><span class=ar>&#9656;</span>Scheduled · ${list.length}${next ? `<span class=nx>next ${esc(next)}</span>` : ""}</button><div class=tkl>${
    list.map(t => taskRow(t, now)).join("")}</div>`;
}
// Pure: the open tile's Watches line, folded like Tasks: the artifacts Claude
// Code watches for this session (comments and republishes reach it). "" when
// there are none, so the line is only there while a watch runs (2026-11-28,
// user request: watches had no place of their own on the tile).
function watchesHtml(watches, now){
  if (!watches.length) return "";
  return `<button type=button class=tkh data-watches-toggle aria-expanded="${watchesOpen}" title="${
    esc("artifacts Claude Code watches for comments and republishes; nothing waits on them")
  }"><span class=ar>&#9656;</span>Watches · ${watches.length}</button><div class=tkl>${
    watches.map(t => taskRow(t, now)).join("")}</div>`;
}
const taskShown = () => !!taskView && taskView.k === selected && view === "session" && tab === "log";
function openTask(id){
  if (id === "tool"){ closeTask(); jumpToTool(); return; }
  if (taskView && taskView.id === id){ closeTask(); return; }
  if (tab !== "log") setTab("log");
  taskView = {k: selected, id}; taskLast = null; tvShown = ""; tvExtra = null; tvArm = "";
  drawProcs();
  loadTaskExtra(true);
}
function closeTask(){
  if (!taskView) return;
  taskView = null; taskLast = null; tvShown = ""; tvExtra = null; tvArm = "";
  drawProcs();
}
// The tool call in flight is the newest one in the chat.
function jumpToTool(){
  const t = [...$("#log").querySelectorAll(".tool")].pop();
  if (!t) return;
  t.scrollIntoView({block: "center"});
  logFollow = logAtEnd($("#log"));
  markAway();
}

// The tool call `id` in the chat (a scheduled job's, by its call): every
// turn drawn first if it is further back than the chat shows.
function jumpToCall(id){
  let at = null;
  logItems.forEach((it, i) => (it.blocks || []).forEach((b, j) => { if (!at && b.kind === "tool" && b.id === id) at = i + "." + j; }));
  if (!at) return say("the call that set it is no longer in the conversation (compacted away)");
  let btn = $("#log").querySelector(`[data-cpb="${at}"]`);
  if (!btn){ showEarlier(true); btn = $("#log").querySelector(`[data-cpb="${at}"]`); }
  const blk = btn && btn.closest(".blk");
  if (!blk) return say("the call that set it is hidden - see View > Display shapes");
  blk.scrollIntoView({block: "center"});
  blk.classList.add("flash");
  setTimeout(() => blk.classList.remove("flash"), 1600);
  logFollow = logAtEnd($("#log"));
  markAway();
}

// What a view needs beyond the task list: a subagent's whole chat, or the
// processes' numbers. Fetched when opened and every 2 s while it shows.
let tvExtra = null, tvExtraAt = 0, tvArm = "";
async function loadTaskExtra(force){
  if (!taskShown()) return;
  const v = taskView, t = currentTask();
  const kind = v.id === "processes" ? "process" : t && t.kind;
  if (kind !== "agent" && kind !== "process") return;
  if (!force && Date.now() - tvExtraAt < 2000) return;
  tvExtraAt = Date.now();
  let d;
  try {
    d = kind === "agent"
      ? await get("/api/subagent?session=" + encodeURIComponent(v.k) + "&agent=" + encodeURIComponent(v.id))
      : await get("/api/processes?session=" + encodeURIComponent(v.k));
  } catch (e) { return; }
  if (taskView !== v) return;
  tvExtra = d; tvShown = "";
  drawTaskView();
}
function currentTask(){
  if (!taskView) return null;
  return (procFor === selected ? procTasks : []).find(x => x.id === taskView.id) || null;
}

// The head's buttons, by kind: copying needs nothing, the others are asked
// twice (the first click arms, the second acts).
function taskActions(t){
  const out = [];
  if (!t) return "";
  if (t.text && (t.kind === "shell" || t.kind === "monitor")) out.push(`<button class="ghost sm" data-tvact="copy">Copy output</button>`);
  if (t.path) out.push(`<button class="ghost sm" data-tvact="path" title="${esc(t.path)}">Copy path</button>`);
  if (t.kind === "wakeup" && t.tool_id)
    out.push(`<button class="ghost sm" data-tvact="call" title="the tool call that set it, in the chat">Show where it was set</button>`);
  // A Helper (2026-12-04) is the dispatcher's own child: stopped directly.
  if (t.kind === "helper" && !t.done)
    out.push(`<button class="ghost sm${tvArm === "hstop" ? " danger" : ""}" data-tvact="hstop" title="stop this Helper; nothing is sent to the session">${
      tvArm === "hstop" ? "Click again to stop" : "Stop"}</button>`);
  if (t.kind === "helper" && t.text) out.push(`<button class="ghost sm" data-tvact="copy">Copy</button>`);
  const s = current();
  if (!t.done && (t.kind === "shell" || t.kind === "monitor" || t.kind === "agent") && s && s.dispatchable)
    out.push(`<button class="ghost sm${tvArm === "stop" ? " danger" : ""}" data-tvact="stop" title="stops this task through the session's mod, as TaskStop would; a session without it is asked to stop it instead">${
      tvArm === "stop" ? "Click again to stop" : "Stop"}</button>`);
  return out.join("");
}
function drawTaskView(){
  if (taskView && taskView.k !== selected){ taskView = null; taskLast = null; tvShown = ""; tvExtra = null; }
  const on = taskShown();
  $("#taskview").hidden = !on;
  if (tab === "log") $("#log").hidden = on;
  if (!on) return;
  const now = Date.now() / 1000;
  if (taskView.id === "processes") return drawProcView(now);
  const t = currentTask();
  if (t) taskLast = t;
  const show = t || taskLast;
  if (!show){ setHead(`<button class="ghost sm" data-taskback>&#8592; Chat</button><b>loading…</b>`); return; }
  const gone = !t || show.done;
  const when = gone ? `<span class="when ended">${show.done ? esc((STATUS_WORD[show.status] || show.status || "ended") +
      (show.ended ? " " + age(show.ended) + " ago" : "")) : "ended"} - its last output</span>`
    : `<span class=when>${show.kind === "wakeup" ? esc(taskWhen(show, now))
      : show.started ? "started " + esc(age(show.started)) + " ago" : ""}</span>`;
  let numbers = "";
  if (show.kind === "agent" && tvExtra && tvExtra.ok){
    const tk = tvExtra.tokens || {}, all = (tk.input || 0) + (tk.output || 0) + (tk.cache_read || 0) + (tk.cache_write || 0);
    numbers = `<span class=when title="this subagent's own model, tokens and list-price cost">${esc([
      tvExtra.model, tvExtra.context_tokens ? "context " + fmtTokens(tvExtra.context_tokens) : "",
      all ? fmtTokens(all) + " tokens" : "", tvExtra.cost_usd != null ? "≈ $" + tvExtra.cost_usd.toFixed(2) : ""]
      .filter(Boolean).join(" · "))}</span>`;
  }
  setHead(`<button class="ghost sm" data-taskback title="back to the chat (Esc)">&#8592; Chat</button>` +
    `<span class=k>${TASK_MARK[show.kind] || "?"}</span><b title="${esc(show.label || show.id)}">${esc(show.label || show.id)}</b>` +
    numbers + when + `<span class=acts>${taskActions(show)}</span>`);
  // A subagent reads as a chat once its transcript has come.
  if (show.kind === "agent" && tvExtra && tvExtra.ok && (tvExtra.items || []).length){
    const sig = show.id + "\nchat\n" + tvExtra.sig;
    if (sig === tvShown) return;
    const box = $("#tvtext"), atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 24 || !tvShown.startsWith(show.id + "\n");
    box.classList.add("chat");
    box.innerHTML = tvExtra.items.map(it => `<div class="turn${it.speaker === "you" ? " you-turn" : ""}"><div class="who ${
      esc(it.speaker || it.role)}">${esc(it.speaker === "you" ? "its task" : SPEAKER[it.speaker] || it.speaker || it.role)}</div>${
      renderBlocks(it.blocks)}</div>`).join("");
    tvShown = sig;
    if (atEnd) box.scrollTop = box.scrollHeight;
    return;
  }
  const text = show.kind === "wakeup"
    ? (show.done ? "" : schedLines(show, now).join("\n") + "\n\n") + (show.outlives_session ? "What it runs:\n\n" : "What it will be asked:\n\n") +
      (show.prompt || show.label || "")
    : show.kind === "hooks" ? (show.errors || []).map(e => (e.at ? clock(e.at) + "  " : "") + e.event + ": " + e.error).join("\n")
    : show.kind === "mcp" ? "MCP servers connected to this session:\n\n" + (show.servers || []).map(n => "  " + n).join("\n")
    : show.text || "";
  setText2(show.id, text);
}
function setHead(html){
  if ($("#tvhead").dataset.sig !== html){ $("#tvhead").innerHTML = html; $("#tvhead").dataset.sig = html; }
}
function setText2(id, text){
  const pre = $("#tvtext"), sig = id + "\n" + text;
  if (sig === tvShown) return;
  pre.classList.remove("chat");
  const atEnd = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 4 || !tvShown.startsWith(id + "\n");
  pre.innerHTML = text.trim() ? esc(text.replace(/\n+$/, "")) : `<span class=none>no output yet</span>`;
  tvShown = sig;
  if (atEnd) pre.scrollTop = pre.scrollHeight;
}
// The processes under the session, with what each costs; End is asked twice.
function drawProcView(now){
  setHead(`<button class="ghost sm" data-taskback title="back to the chat (Esc)">&#8592; Chat</button>` +
    `<span class=k>proc</span><b>Processes started by its shells</b><span class=when>refreshed every 2 s</span>`);
  const d = tvExtra;
  if (!d){ setText2("processes", ""); return; }
  const rows = (d.processes || []).map(p => `<tr><td style="padding-left:${(p.depth - 1) * 14}px">${esc(p.name)}</td><td>${p.pid}</td>` +
    `<td>${p.started ? esc(age(p.started)) : ""}</td><td>${p.cpu_s != null ? p.cpu_s.toFixed(1) + " s" : ""}</td>` +
    `<td>${p.mem_mb != null ? Math.round(p.mem_mb) + " MB" : ""}</td><td class=exe title="${esc(p.exe || "")}">${esc(p.exe || "")}</td>` +
    `<td><button class="ghost sm${tvArm === "kill:" + p.pid ? " danger" : ""}" data-kill="${p.pid}">${
      tvArm === "kill:" + p.pid ? "Click again to end" : "End"}</button></td></tr>`).join("");
  const html = rows ? `<table class=procs><tr><th>process</th><th>pid</th><th>age</th><th>CPU</th><th>memory</th><th>executable</th><th></th></tr>${rows}</table>`
    : `<span class=none>${esc(d.error || "no processes beneath the session")}</span>`;
  const sig = "processes\n" + html;
  if (sig === tvShown) return;
  const box = $("#tvtext");
  box.classList.remove("chat");
  box.innerHTML = html;
  tvShown = sig;
}
$("#taskview").addEventListener("click", async e => {
  if (e.target.closest("[data-taskback]")) return closeTask();
  const t = currentTask() || taskLast;
  const act = e.target.closest("[data-tvact]");
  if (act && t){
    const what = act.dataset.tvact;
    if (what === "copy" || what === "path"){
      try { await navigator.clipboard.writeText(what === "copy" ? t.text : t.path); act.textContent = "copied"; }
      catch (x) { act.textContent = "copy failed"; }
      return;
    }
    if (what === "call"){ closeTask(); jumpToCall(t.tool_id); return; }
    if (what === "hstop"){
      if (tvArm !== "hstop"){ tvArm = "hstop"; $("#tvhead").dataset.sig = ""; return drawTaskView(); }
      tvArm = "";
      const r = await post("/api/helper/stop", {id: t.helper, why: "stopped from the Imperatorium window"});
      $("#say").textContent = r.ok ? "stopping the Helper" : (r.error || "not stopped");
      $("#tvhead").dataset.sig = "";
      return drawTaskView();
    }
    if (what === "stop"){
      if (tvArm !== "stop"){ tvArm = "stop"; $("#tvhead").dataset.sig = ""; return drawTaskView(); }
      tvArm = "";
      // Straight through the session's mod (TaskStop, no turn) when it can;
      // else the session is asked (2026-12-05).
      let direct;
      try { direct = await post("/api/task_stop", {session_id: taskView.k, task_id: t.id}); } catch (e) { direct = {ok: false}; }
      if (direct.ok){
        $("#say").textContent = "stopped it";
        $("#tvhead").dataset.sig = ""; loadProcs();
        return drawTaskView();
      }
      const r = await post("/api/dispatch", {session_id: taskView.k, prompt:
        `Please stop the background task ${t.id} (${t.label || t.kind}) now, with TaskStop. ` +
        `I asked for this from the Imperatorium window.`});
      $("#say").textContent = r.ok ? "asked the session to stop it" : (r.error || "not sent");
      $("#tvhead").dataset.sig = "";
      return drawTaskView();
    }
  }
  const kill = e.target.closest("[data-kill]");
  if (kill){
    const pid = +kill.dataset.kill;
    if (tvArm !== "kill:" + pid){ tvArm = "kill:" + pid; tvShown = ""; return drawTaskView(); }
    tvArm = "";
    const r = await post("/api/kill_process", {session_id: taskView.k, pid});
    $("#say").textContent = r.ok ? "ended process " + pid : (r.error || "not ended");
    loadTaskExtra(true);
  }
});
document.addEventListener("keydown", e => {
  if (e.key === "Escape" && taskShown() && !typing(e)){ e.preventDefault(); closeTask(); }
});

async function procLoop(){
  try { await loadProcs(); } catch (e) {}
  setTimeout(procLoop, 1000);
}

// Where `el` sits in the log's own scroll coordinates. Not `offsetTop`: the
// chat text size zooms every turn (`#log>*{zoom:var(--chatz)}`), and Chrome
// gives a zoomed element's offsetTop in its zoomed units while the log
// scrolls in plain pixels - at 15px text (zoom 1.07) a jump overshot by 7% of
// the distance, thousands of pixels in a long chat. The bounding rect is in
// viewport pixels whatever the zoom.
function logY(el){
  const log = $("#log");
  return el.getBoundingClientRect().top - log.getBoundingClientRect().top - log.clientTop + log.scrollTop;
}

