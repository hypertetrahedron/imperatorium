// -- Relay: the Plan Card ---------------------------------------------------
// A message that asks for one model to build and another to review ("add X
// using opus and then review with gpt-6.2 sol") is offered as a Relay
// (2026-12-04): the card says what would run, and nothing runs until Start.
// Pure: worth asking the dispatcher about (it reads the sentence itself).
const mayBeRelay = t => !/^\//.test(t) && /\bthen\b[\s\S]*\b(review|reviewed|check|checked)\b[\s\S]*\b(with|using|by|on|via)\b/i.test(t);
// Pure: free wording worth a model's reading (the planner): a review word and
// at least two model families named. One family ("have this reviewed by
// gpt") is a Helper request, sent at once.
const MODEL_FAMILIES = /\b(opus|sonnet|haiku|fable|claude|gpt|o\d|gemini|kimi|glm|deepseek|qwen|grok|minimax|mistral|llama|codestral)\b/gi;
const needsPlanner = t => !/^\//.test(t) && /\b(review\w*|look\w* (it )?over|check\w*)\b/i.test(t) &&
  new Set((t.match(MODEL_FAMILIES) || []).map(m => m.toLowerCase())).size >= 2;
// Pure: the card for /api/relay/plan's answer `d`, for session `s`.
function relayCard(d, s){
  const r = d.relay || {};
  const who = (x, fallback) => (x && x.label ? `<b>${esc(x.label)}</b>` : x && x.asked ? `<b>${esc(x.asked)}</b>` : fallback) +
    (x && x.note ? ` <span class=sbmute>(${esc(x.note)})</span>` : "");
  const body = [
    `<p><b>Task:</b> ${esc(r.task || "")}</p>`,
    r.planner ? `<p class=sbmute>Read by a model from your wording: check the task and the models before you start.</p>` : "",
    r.plan ? `<p><b>Plans first:</b> ${typeof r.plan === "string" ? `<b>${esc(r.plan)}</b>` : who(r.plan, "")} - reads the code and writes the plan the builder follows</p>` : "",
    `<p><b>Builds:</b> ${who(r.implement, `<b>${esc((s && s.model) || "this session's model")}</b>`)}` +
      ` - in a new worktree from ${esc((s && nameOf(s)) || "this session")}'s branch, committing there</p>`,
    `<p><b>Reviews:</b> ${(Array.isArray(r.reviewers) ? r.reviewers : []).map(x => typeof x === "string" ? `<b>${esc(x)}</b>` : who(x, "")).join(" and ")}` +
      `${(r.reviewers || []).length > 1 ? " - in parallel; approved only when every one approves" : ""} - reads the diff, can change nothing</p>`,
    r.recipe ? `<p><b>Recipe:</b> ${esc(r.recipe)}</p>` : "",
    r.check ? `<p><b>Check:</b> <code>${esc(r.check)}</code> before each review</p>` : "",
    `<p><b>Rounds:</b> up to ${esc(String(r.rounds || 2))}: review, fix, review again, until the reviewer approves</p>`,
    `<p class=sbmute>The outcome comes back into this session and starts a turn there. The branch is in the Worktrees tab to merge, open a PR or discard.</p>`,
  ];
  if (d.error) body.push(`<p class=sbwarn>${esc(d.error)}</p>`);
  const buttons = d.ok ? [["relay", "Start Relay", ""], ["send", "Send as a message instead", "ghost"], ["cancel", "Cancel", "ghost"]]
    : [["send", "Send as a message instead", ""], ["cancel", "Cancel", "ghost"]];
  return {body: body.join(""), buttons, foot: ""};
}
// Asks, and starts it if wanted: true when the message was dealt with.
async function maybeRelay(s, text){
  const phrased = mayBeRelay(text), free = !phrased && needsPlanner(text);
  if (!phrased && !free) return false;
  if (free) say("reading it as a possible Relay…", key(s));
  let d;
  try { d = await post("/api/relay/plan", {text, llm: free}); } catch (e) { return false; }
  if (!d || !d.relay) return false;
  const pick = await spawnDialog("Relay", relayCard(d, s));
  if (pick === "cancel") return true;
  if (pick === "send") return false;
  const r = d.relay;
  const body = {task: r.task, reviewers: (r.reviewers || []).map(x => ({model: x.model, provider: x.provider})),
                rounds: r.rounds, parent: key(s), cwd: s.cwd};
  if (r.recipe) body.recipe = r.recipe;
  if (r.plan && r.plan.model){ body.plan = r.plan.model; body.plan_provider = r.plan.provider; }
  if (r.check) body.check = r.check;
  if (r.implement && r.implement.model){ body.implement = r.implement.model; body.implement_provider = r.implement.provider; }
  let out;
  try { out = await post("/api/relay", body); } catch (e) { out = {ok: false, error: "the dispatcher did not answer"}; }
  if (out.ok){ clearPrompt(key(s), text); say(`Relay ${out.id} started: ${out.implement} builds, ${out.review} reviews`, key(s)); }
  else say(out.error || "the Relay did not start", key(s));
  return true;
}

// -- constellations ------------------------------------------------------------
// "add CSV export with constellation build-review" (or "... with the
// build-review constellation") starts that constellation at once, its task
// the rest of the message (user decision 2026-12-20: no card; the person
// answers for their own files).
// Pure: {name, task} a message asks for, or null.
function constellationAsked(text){
  const m = /^([\s\S]*\S)\s+(?:with|using|via)\s+(?:the\s+)?(?:constellation\s+([A-Za-z0-9][\w.-]{0,60})|([A-Za-z0-9][\w.-]{0,60})\s+constellation)\s*[.!]?$/i.exec(String(text || "").trim());
  return m && !/^\//.test(text) ? {name: m[2] || m[3], task: m[1].trim()} : null;
}
async function maybeConstellation(s, text){
  const asked = constellationAsked(text);
  if (!asked) return false;
  say("starting the " + asked.name + " constellation…", key(s));
  let r;
  try { r = await post("/api/constellation", {file: asked.name, task: asked.task, cwd: s.cwd, parent: key(s)}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  if (r.ok){ clearPrompt(key(s), text); say(constellationStarted(r), key(s)); }
  else say(r.error || "the constellation did not start", key(s));
  return true;
}
// Pure: what the window says once one started.
function constellationStarted(r){
  const who = (r.members || []).map(m => m.name).join(", ");
  return `constellation ${r.id} (${r.name}) started: ${who}` +
    (r.mode === "led" ? " - its lead opens in a new terminal tab" : " - its outcome comes back into this session, and its row under Fleet shows each agent's answer");
}

async function send(mode){
  if (view === "fleet"){ if (mode !== "background") askFleet(); return; }
  if (view === "constellation"){ if (mode !== "background") conSend(); return; }
  const s = sessions.find(x => key(x) === selected);
  const text = $("#prompt").value.trim();
  if (!s || !text || busy) return;
  if (mode !== "background" && !s.remote && await maybeConstellation(s, text)) return;
  if (mode !== "background" && !s.remote && await maybeRelay(s, text)) return;
  busy = true; say("sending…", key(s));
  // A background send starts another session; only this one's goes in its chat.
  const p = mode === "background" ? null : addPending(key(s), text);
  let r;
  try {
    r = await post("/api/dispatch", {
      session_id: key(s), project: s.cwd, prompt: text, confirm: true, mode: mode || "auto"
    });
  } catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  busy = false;
  if (p && /^\/[^\s/]/.test(text)){
    // A slash command: its output, or the picker or view the window shows.
    $("#slashlist").hidden = true;
    if (slashSettled(s, p, r) || r.ok) clearPrompt(key(s), text);
    return;
  }
  if (p) settleSend(key(s), p, r, r.action === "typed" ? "typed at its prompt" : "sent");
  if (r.ok){ clearPrompt(key(s), text); say(outcome(r), key(s)); }
  else say(r.error || "refused", key(s));
  reloadLog();
}

// Typed at the session's prompt, so it counts as you there - what a sent
// message cannot (see Control.send_typed).
async function sendTyped(){
  closeMenus();
  if (view === "fleet" || view === "constellation") return;
  const s = sessions.find(x => key(x) === selected);
  const text = $("#prompt").value.trim();
  if (!s || !text || busy) return;
  busy = true; say("typing…", key(s));
  const p = addPending(key(s), text);
  let r;
  try { r = await post("/api/typed", {session_id: key(s), prompt: text}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  busy = false;
  settleSend(key(s), p, r, "typed at its prompt");
  if (r.ok){ clearPrompt(key(s), text); say(outcome(r), key(s)); }
  else say(r.error || "refused", key(s));
  reloadLog();
}

// -- dictation ----------------------------------------------------------
// The mic lives here, beside the box it fills. The browser records (localhost
// is a secure context) and the dispatcher transcribes on the model it already
// holds - loading costs seconds, using it costs hundredths.
let rec = null, chunks = [];

// The recording as a 16 kHz mono WAV: the browser decodes its own
// MediaRecorder output (WebM/Opus) and resamples it, so the dictation
// process only ever reads WAV - whisper.cpp in imperatorium-voice has no
// Opus decoder, and faster-whisper reads WAV as well. Anything the browser
// cannot decode goes as it was recorded.
async function wav16k(blob){
  try {
    const ctx = new AudioContext();
    const decoded = await ctx.decodeAudioData(await blob.arrayBuffer());
    ctx.close();
    const n = Math.max(1, Math.ceil(decoded.duration * 16000));
    const off = new OfflineAudioContext(1, n, 16000);
    const src = off.createBufferSource();
    src.buffer = decoded; src.connect(off.destination); src.start();
    const pcm = (await off.startRendering()).getChannelData(0);
    const out = new DataView(new ArrayBuffer(44 + pcm.length * 2));
    const tag = (o, s) => { for (let i = 0; i < 4; i++) out.setUint8(o + i, s.charCodeAt(i)); };
    tag(0, "RIFF"); out.setUint32(4, 36 + pcm.length * 2, true); tag(8, "WAVE");
    tag(12, "fmt "); out.setUint32(16, 16, true); out.setUint16(20, 1, true); out.setUint16(22, 1, true);
    out.setUint32(24, 16000, true); out.setUint32(28, 32000, true); out.setUint16(32, 2, true);
    out.setUint16(34, 16, true); tag(36, "data"); out.setUint32(40, pcm.length * 2, true);
    for (let i = 0; i < pcm.length; i++){
      const s = Math.max(-1, Math.min(1, pcm[i]));
      out.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
    }
    return new Blob([out.buffer], {type: "audio/wav"});
  } catch (e) { return blob; }
}

// " on CPU (small)" when the dictation process has fallen back to the CPU,
// which is why a dictation is slow there; "" on a GPU or before it is known.
const onCpu = r => r && r.device === "cpu" ? " on CPU" + (r.model ? " (" + r.model + ")" : "") : "";

// F9 held (voice.shortcut = hold, the default) records until it is let go;
// toggle records from one press to the next. A release that comes while
// the microphone is still opening stops the recording as soon as it starts.
let dictMode = "hold", opening = false, stopWanted = false;
async function loadDictMode(){
  try {
    const s = await get("/api/settings");
    const f = (s.fields || []).find(x => x.key === "voice.shortcut");
    if (f && f.value) dictMode = f.value;
  } catch (e) {}
}
function stopDictation(){
  if (rec && rec.state === "recording") rec.stop();
  else if (opening) stopWanted = true;
}

async function dictate(){
  if (rec && rec.state === "recording"){ rec.stop(); return; }
  if (opening) return;
  let stream;
  opening = true; stopWanted = false;
  try { stream = await navigator.mediaDevices.getUserMedia({audio:true}); }
  catch (e) { opening = false; $("#say").textContent = "no microphone: " + e.name; return; }
  opening = false;
  chunks = [];
  let cpuAt = null;  // the warm-up's answer: where the model runs
  // A recording stops itself at voice.max_seconds (120 s until the warm-up
  // says otherwise): the upload stays a few MB of WAV, well under the
  // dispatcher's 32 MiB cap, and what was said is transcribed, not lost.
  const started = Date.now();
  let capTimer = null, capped = 0;
  const cap = secs => {
    clearTimeout(capTimer);
    capTimer = setTimeout(() => {
      if (rec && rec.state === "recording"){ capped = secs; rec.stop(); }
    }, Math.max(0, secs * 1000 - (Date.now() - started)));
  };
  cap(120);
  rec = new MediaRecorder(stream);
  rec.ondataavailable = e => { if (e.data.size) chunks.push(e.data); };
  rec.onstop = async () => {
    clearTimeout(capTimer);
    stream.getTracks().forEach(t => t.stop());
    $("#mic").classList.remove("rec");
    $("#mic").textContent = "\u{1F3A4} Dictate";
    if (!chunks.length) return;
    $("#say").textContent = "transcribing" + onCpu(cpuAt) + "\u2026";
    let data;
    try {
      // Like post(): a deadline (a model that stalls must not leave
      // "transcribing" up for good) and the window header.
      const r = await timed("/api/transcribe", {method:"POST", cache:"no-store",
        headers:{"Content-Type":"application/octet-stream", "X-Imperatorium-Window": windowToken()},
        body: await wav16k(new Blob(chunks))}, TRANSCRIBE_MS);
      data = await r.json();
    } catch (e) {
      $("#say").textContent = e && e.down ? "transcription failed: the dispatcher did not answer" : "transcription failed";
      return;
    }
    if (!data.ok){ $("#say").textContent = data.error || "transcription failed"; return; }
    if (!data.text){ $("#say").textContent = "nothing heard"; return; }
    const box = $("#prompt");
    box.value = (box.value.trim() ? box.value.replace(/\s*$/, " ") : "") + data.text;
    box.focus();
    noteDraft();
    $("#say").textContent = "dictated " + data.text.length + " chars" + onCpu(data) +
      (capped ? " - stopped at " + capped + " s (voice.max_seconds)" : "");
  };
  rec.start();
  // The model lives in its own process, ended when idle; start it now so it
  // is built while you speak rather than after.
  post("/api/voice/warm", {}).then(r => {
    cpuAt = r;
    if (r && r.max_seconds > 0) cap(r.max_seconds);
    if (rec && rec.state === "recording" && onCpu(r)) $("#say").textContent = "listening" + onCpu(r) + "\u2026";
  }).catch(() => {});
  $("#mic").classList.add("rec");
  $("#mic").textContent = "\u25A0 Stop";
  $("#say").textContent = dictMode === "hold" && f9Held ? "listening - let go of F9 to stop\u2026" : "listening\u2026";
  if (stopWanted){ stopWanted = false; rec.stop(); }
}

// -- the New Session dialog --------------------------------------------------
// From the sidebar's ☰ menu (2026-11-16, in place of the picker that opened
// in the sidebar): any project in the catalogue - including one nobody is
// working in now, which the sidebar would not otherwise reach - and the
// permission mode the session starts in. A project on this machine opens in
// a new terminal tab (/api/new) and is selected here once it starts; one on
// a remote host has no terminal here, so it starts as a background session
// there (/api/dispatch), in the mode Settings gives background sessions.
let projects = [], projectRoots = null, psel = 0;
const TRANSCRIBE_MS = 180000;   // a long recording on a slow CPU
const MODE_KEY = "imperatorium.newMode", MODEL_KEY = "imperatorium.newModel", BG_KEY = "imperatorium.newBackground";

// The New Session dialog's model and effort, from Claude Code's own list;
// "" is Claude Code's default. The effort levels follow the model chosen.
async function fillModelPicks(){
  const cat = await loadCatalog();
  let want = ["", "", ""];
  try { want = JSON.parse(localStorage.getItem(MODEL_KEY) || "[]") || want; } catch (e) {}
  const groups = modelGroups(cat);
  const models = groups.flatMap(g => g.models);
  const opt = m => `<option value="${esc(m.value)}" data-provider="${esc(m.provider)}">${esc(m.label)}${
    m.desc ? " - " + esc(m.desc) : ""}</option>`;
  $("#nmodel").innerHTML = `<option value="" data-provider="">Default${cat && cat.models && cat.models[0] && cat.models[0].value === "default"
    ? " - " + esc(cat.models[0].description || "") : ""}</option>` +
    groups.map(g => groups.length > 1 ? `<optgroup label="${esc(g.label)}">${g.models.map(opt).join("")}</optgroup>`
                                      : g.models.map(opt).join("")).join("");
  const at = [...$("#nmodel").options].findIndex(o => o.value === (want[0] || "") && o.dataset.provider === (want[2] || ""));
  $("#nmodel").selectedIndex = Math.max(0, at);
  const efforts = () => {
    const cur = $("#neffort").value || want[1] || "";
    const chosen = models.find(m => m.value === $("#nmodel").value && m.provider === newProvider());
    const levels = chosen && chosen.efforts ? chosen.efforts : effortLevels(cat, "");
    $("#neffort").innerHTML = `<option value="">Default effort</option>` + levels.map(l => `<option>${esc(l)}</option>`).join("");
    $("#neffort").value = levels.includes(cur) ? cur : "";
  };
  // A provider's own starting mode (Settings > Providers > Starts in) is
  // put in the mode list when one of its models is picked, and the person's
  // own mode comes back with a Claude model: the dialog always sends a mode,
  // so the provider's went unused (2026-12-02).
  // Said beside the list, so the change is not a silent one (2026-12-03).
  const follow = () => {
    const m = providerMode(cat, newProvider());
    let own = "default";
    try { own = localStorage.getItem(MODE_KEY) || own; } catch (e) {}
    $("#nmode").value = m || own;
    if (!$("#nmode").value) $("#nmode").value = "default";
    $("#nmodenote").textContent = providerModeNote(cat, newProvider());
  };
  $("#nmodel").onchange = () => { efforts(); follow(); };
  efforts();
  follow();
}

// Pure: the mode a provider's sessions start in ("" none of its own).
function providerMode(cat, provider){
  const p = provider && cat && (cat.providers || []).find(x => x.name === provider);
  return (p && p.permission_mode) || "";
}

// Pure: what New session says beside the mode a provider's model put
// there: whose starting mode it is and where it is set; "" for none.
function providerModeNote(cat, provider){
  const m = providerMode(cat, provider);
  if (!m) return "";
  const p = (cat.providers || []).find(x => x.name === provider) || {};
  return (p.label || provider) + "'s starting mode (Settings > Providers > Starts in)";
}

// The provider of the model New Session has chosen ("" the login).
function newProvider(){
  const o = $("#nmodel").selectedOptions && $("#nmodel").selectedOptions[0];
  return (o && o.dataset.provider) || "";
}

// Pure: the catalogue entries matching `q`, at most 40.
function projectHits(list, q){
  q = String(q || "").trim().toLowerCase();
  const norm = s => String(s).toLowerCase().replace(/[-_\/]+/g," ");
  const nq = norm(q);
  return list.filter(p => !q || norm(p.name).includes(nq) || norm(p.path || "").includes(nq) ||
                          norm(p.name).replace(/ /g,"").includes(q.replace(/ /g,""))).slice(0, 40);
}
function drawProjects(){
  const hit = projectHits(projects, $("#find").value);
  psel = Math.min(psel, Math.max(0, hit.length - 1));
  $("#projects").innerHTML = hit.map((p,i) =>
    `<div class="p${i===psel?" on":""}" role=option aria-selected="${i===psel}" data-pi="${i}">${esc(p.name)}${
      p.host ? ` <span class="badge">${esc(p.host)}</span>` : ""}
      <small>${esc(p.path)}</small></div>`).join("") || noProjectsHtml($("#find").value, projectRoots);
  const on = $("#projects").querySelector(".p.on");
  if (on) on.scrollIntoView({block: "nearest"});
  const p = hit[psel];
  $("#nstart").disabled = !p;
  $("#nbnote").textContent = !p ? "" : p.host
    ? "on " + p.host + ": starts as a background session there, in the mode Settings gives background sessions"
    : "";
  // A host's project still takes a model, an OpenRouter one too (the
  // dispatcher hands that host the key through its tunnel, 2026-12-02).
  $("#nmode").disabled = $("#neffort").disabled = $("#nbg").disabled = !!(p && p.host);
  $("#nmodel").disabled = false;
  drawConstellations(p);
  drawTaskBox(p);
  return hit;
}
// The task box shows for a session that starts in the background (ticked,
// or on a host, where every session does): the dialog used to take the
// prompt box as the task, so opening it first started the job idle
// (persona runs, 2026-11-24). It starts with what the prompt box holds.
function drawTaskBox(p){
  $("#ntask").hidden = !taskBoxShown($("#nbg").checked || !!$("#ncon").value, !!(p && p.host));
}
// The constellations the picked project can start (GET /api/constellation/files),
// read once per folder while the dialog is open. Chosen, its file decides
// the models and modes, and the task box asks for its task.
let conFiles = {};
function drawConstellations(p){
  const row = $("#ncrow"), sel = $("#ncon");
  if (!p || p.host){ row.hidden = true; sel.value = ""; return; }
  const list = conFiles[p.path];
  if (!list){
    conFiles[p.path] = [];
    get("/api/constellation/files?cwd=" + encodeURIComponent(p.path)).then(d => {
      conFiles[p.path] = (d && d.constellations) || [];
      const now = projectHits(projects, $("#find").value)[psel];
      if (now && now.path === p.path) drawProjects();
    }).catch(() => {});
    row.hidden = true;
    return;
  }
  const keep = sel.value;
  sel.innerHTML = constellationOptions(list);
  sel.value = list.some(c => c.path === keep && !c.error) ? keep : "";
  row.hidden = !list.length;
  const c = list.find(x => x.path === sel.value);
  $("#nconnote").textContent = constellationNote(c);
  $("#ntask").placeholder = constellationTaskHint(c);
  $("#nmode").disabled = $("#nmodel").disabled = $("#neffort").disabled = $("#nbg").disabled = !!c;
}
// Pure: the Constellation list's options.
function constellationOptions(list){
  return `<option value="">None - one session</option>` + list.map(c => c.error
    ? `<option disabled>${esc(c.file || c.name)} (does not read: ${esc(String(c.error).slice(0, 80))})</option>`
    : `<option value="${esc(c.path)}" title="${esc(c.description || c.mode)}">${esc(c.name)}${c.built_in ? " (built in)" : ""}</option>`).join("");
}
// Pure: the line beside the list - what the chosen one is; its name alone is
// in the list, which is too narrow for a description (seen 2026-12-21).
function constellationNote(c){
  if (!c) return "";
  const shape = c.mode === "led" ? "a lead session and " + (c.members.length - 1) + " agents" : "fixed steps: " + c.members.join(", ");
  return (c.description ? c.description + " (" + shape + ")" : shape) +
    (c.built_in ? " - built in; imperatorium constellation new copies it into the project to change its models" : " - its file sets their models");
}
// Pure: the task box's hint. Either kind may start without one and wait
// for you (a flow since 2026-12-22): a led one's lead, a flow in its row.
function constellationTaskHint(c){
  if (!c) return "its task - what it should do (empty: it starts idle and waits for you)";
  return c.mode === "led" ? "the task - the lead's first message (empty: the lead starts and waits for you)"
    : "the task - what the constellation should do (empty: it opens and waits for your first message)";
}
async function startConstellation(p){
  const file = $("#ncon").value, task = newTask($("#ntask").value);
  openNew(false);
  say("starting the constellation in " + p.name + "…");
  let r;
  try { r = await post("/api/constellation", {file, task, cwd: p.path}); }
  catch (e) { r = {ok: false, error: "the dispatcher did not answer"}; }
  say(r.ok ? (r.waiting ? `constellation ${r.id} (${r.name}) is open: give it its task in the box below` : constellationStarted(r))
    : (r.error || "the constellation did not start"));
  if (r.ok && task) clearPrompt(undefined, task);
  // A flow opens where the chat goes, as a new session would.
  if (r.ok && r.mode === "flow"){ await loadCons(); openConView(r.id); }
}
// Pure: whether New session asks for a task.
function taskBoxShown(bg, onHost){ return !!(bg || onHost); }
// Pure: the task a new background session gets: the task box, else nothing.
function newTask(box){ return String(box || "").trim(); }
// Pure: what the project list says when it lists nothing. With no
// project folders set it says where to add one (Settings > Projects): a
// first run used to list the folders around the config folder instead.
function noProjectsHtml(typed, roots){
  if (String(typed || "").trim() || !roots || roots.length)
    return `<div class="note">no match</div>`;
  return `<div class="note">No project folders yet: tell Imperatorium where your code lives, and each folder in it is a project.
    <button class="sm" data-setroots>Add a project folder in Settings</button></div>`;
}
async function startProject(p){
  if (!p) return;
  if ($("#ncon").value && !p.host) return startConstellation(p);
  const mode = $("#nmode").value;
  // Remembered only as the person's own: a provider's mode is put back each
  // time one of its models is picked.
  if (!newProvider()) try { localStorage.setItem(MODE_KEY, mode); } catch (e) {}
  if (p.host){
    // No terminal here for a remote host: a background session over there.
    const text = newTask($("#ntask").value);
    $("#say").textContent = "starting " + p.name + " on " + p.host + "…";
    const hostModel = $("#nmodel").value, hostProvider = newProvider();
    const r = await post("/api/dispatch", {project: p.name, path: p.path, host: p.host,
      prompt: text || "Ready when you are.", confirm: true, mode: "background", model: hostModel, provider: hostProvider});
    $("#say").textContent = r.ok ? outcome(r) : (r.error || "refused");
    if (r.ok){ if (text) clearPrompt(undefined, text); openNew(false); }
    return;
  }
  const model = $("#nmodel").value, effort = $("#neffort").value, provider = newProvider();
  try { localStorage.setItem(MODEL_KEY, JSON.stringify([model, effort, provider])); } catch (e) {}
  // In the background it needs a task: the prompt box, else a greeting.
  const bg = $("#nbg").checked, text = bg ? newTask($("#ntask").value) : "";
  try { localStorage.setItem(BG_KEY, bg ? "1" : ""); } catch (e) {}
  openNew(false);
  const r = await spawnFrom("new", bg ? "background" : "window", {session_id: null, cwd: p.path,
    prompt: bg ? text : "", permission_mode: mode, model, effort, provider});
  if (r && r.ok && bg && text) clearPrompt(undefined, text);
}
async function openNew(show){
  const open = show === undefined ? $("#newbox").hidden : show;
  $("#newbox").hidden = !open;
  if (!open) return;
  closeMenus();
  try { $("#nmode").value = localStorage.getItem(MODE_KEY) || "default"; } catch (e) {}
  if (!$("#nmode").value) $("#nmode").value = "default";
  try { $("#nbg").checked = localStorage.getItem(BG_KEY) === "1"; } catch (e) {}
  $("#ntask").value = $("#prompt").value.trim();
  conFiles = {}; $("#ncon").value = "";
  $("#find").value = ""; psel = 0; drawProjects(); $("#find").focus();
  fillModelPicks();
  try { const d = await get("/api/projects"); projects = d.projects || []; projectRoots = d.roots || null; } catch (e) {}
  if (!$("#newbox").hidden) drawProjects();
}

