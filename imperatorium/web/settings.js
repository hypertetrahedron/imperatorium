
let form = null, original = {};
const LIST = {paths: 1, hotkeys: 1, names: 1, phrases: 1};
const WHEN = {live: "applies at once", dispatcher: "after a dispatcher restart",
              hotkey: "after the palette restarts", streamdeck: "after the Stream Deck restarts"};

// What a field holds, as the form shows it, so "changed" is a string compare.
function shown(f, v){
  if (f.type === "bool") return !!v;
  if (LIST[f.type]) return (v || []).join("\n");
  if (f.type === "numbers") return (v || []).join(", ");
  return v == null ? "" : String(v);
}
function control(f){
  const id = "f-" + f.key.replace(/\W/g, "_"), v = shown(f, f.value);
  if (f.type === "bool") return `<input type=checkbox id="${id}"${v ? " checked" : ""}>`;
  if (f.type === "choice")
    return `<select id="${id}"${f.locked ? " disabled" : ""}>` + f.choices.map(c =>
      `<option value="${esc(c)}"${c === v ? " selected" : ""}>${esc((f.labels && f.labels[c]) || c || "(your own setting)")}</option>`).join("") +
      `</select>` + (f.locked ? `<span class="help">Set in config.json; change it there.</span>` : "");
  if (LIST[f.type]) return `<textarea id="${id}" rows=${Math.max(2, Math.min(8, (f.value || []).length + 1))}` +
    ` spellcheck=false>${esc(v)}</textarea>`;
  if (f.type === "key")
    return `<input type=text id="${id}" value="${esc(v)}" spellcheck=false data-record=1 ` +
      `placeholder="press the keys">`;
  if (f.type === "color")
    return `<span class="clr"><input type=color data-for="${id}" value="${esc(v || themeColor(f.name))}" ` +
      `aria-label="${esc(f.label)}"><input type=text id="${id}" value="${esc(v)}" placeholder="theme default" ` +
      `spellcheck=false size=9><button type=button class=small data-clear="${id}">Theme default</button>` +
      `<span class="ex" data-ex="${esc(f.name)}">Sample</span></span>`;
  if (f.type === "int" || f.type === "optint")
    return `<input type=number id="${id}" min="${f.min}" max="${f.max}" step=1 value="${esc(v)}">`;
  if (f.type === "optnum")
    return `<input type=number id="${id}" min="${f.min}" max="${f.max}" step=any value="${esc(v)}" placeholder="none">`;
  return `<input type=text id="${id}" value="${esc(v)}" spellcheck=false>`;
}
// The theme's own colour for a highlight (the CSS --hl-* custom property).
const themeColor = name => getComputedStyle(document.documentElement).getPropertyValue("--hl-" + name).trim() || "#000000";
const HEX = /^#[0-9a-fA-F]{6}$/;
function wireColors(){
  const ex = (id) => {
    const t = document.getElementById(id), s = t && t.closest(".clr").querySelector(".ex");
    if (s) s.style.color = HEX.test(t.value.trim()) ? t.value.trim() : themeColor(s.dataset.ex);
  };
  for (const pick of document.querySelectorAll("#set input[type=color][data-for]")){
    const text = document.getElementById(pick.dataset.for);
    pick.oninput = () => { text.value = pick.value; ex(text.id); };
    text.addEventListener("input", () => { if (HEX.test(text.value.trim())) pick.value = text.value.trim(); ex(text.id); });
    ex(text.id);
  }
  for (const b of document.querySelectorAll("#set [data-clear]")) b.onclick = () => {
    const text = document.getElementById(b.dataset.clear);
    text.value = "";
    text.closest(".clr").querySelector("input[type=color]").value = themeColor(text.closest(".clr").querySelector(".ex").dataset.ex);
    ex(text.id);
    mark();
  };
}
function read(f){
  const el = document.getElementById("f-" + f.key.replace(/\W/g, "_"));
  return f.type === "bool" ? el.checked : el.value;
}
// The value as the server wants it.
function wire(f, v){
  if (LIST[f.type]) return v.split("\n").map(x => x.trim()).filter(Boolean);
  if (f.type === "int") return v === "" ? null : Number(v);
  if (f.type === "optint" || f.type === "optnum") return v === "" ? null : Number(v);
  return v;
}

function draw(d){
  form = d; original = {};
  const by = {};
  for (const f of d.fields) { (by[f.section] = by[f.section] || []).push(f); original[f.key] = shown(f, f.value); }
  const wait = (d.waiting || []).map(p => `<div>${esc(WHEN[p] || p)}: <code>${esc(d.restart[p] || "")}</code></div>`).join("");
  const cats = d.sections.map(sec => ({id: sec.id, title: sec.title}));
  if ((d.shortcuts || []).length) cats.push({id: "keys", title: "Keyboard shortcuts"});
  const findWas = $("#find") ? $("#find").value : "";
  $("#set").innerHTML = `<nav id="cats" aria-label="Settings categories"><h1>Settings</h1>` +
    `<input type=search id=find placeholder="Find a setting" aria-label="Find a setting" spellcheck=false>` +
    `<div id=catlist role=tablist aria-orientation=vertical>${cats.map(c =>
      `<button type=button role=tab data-cat="${esc(c.id)}"><span>${esc(c.title)}</span><i class=cm></i></button>`).join("")}</div>` +
    `<div class="path" title="the config file these settings are saved to">${esc(d.path || "")}</div></nav><div id=pane>` +
    (wait ? `<div id="wait"><b>Saved, waiting for a restart</b>${wait}</div>` : "") +
    d.sections.map(sec => `<section id="sec-${esc(sec.id)}" data-cat="${esc(sec.id)}"><h2>${esc(sec.title)}</h2>` + (by[sec.id] || []).map(f => {
      const id = "f-" + f.key.replace(/\W/g, "_");
      return `<div class="f" data-key="${esc(f.key)}"><label for="${id}">${esc(f.label)}</label><div class="ctl">` +
        control(f) + (f.help ? `<span class="help">${esc(f.help)}</span>` : "") +
        `<span class="when ${f.applies === "live" ? "live" : ""}">${esc(WHEN[f.applies] || "")}</span>` +
        `<span class="err" hidden></span></div></div>`;
    }).join("") + (sec.id === "remote" ? hostsHtml(d.hosts) : "") +
      (sec.id === "chat" ? timesHtml() : "") +
      (sec.id === "notify" ? notifyExtrasHtml(d) : "") +
      (sec.id === "voice" ? voiceFilesHtml() : "") +
      (sec.id === "updates" ? updatesHtml() + updateMoreHtml() : "") +
      (sec.id === "service" ? serviceHtml() : "") +
      (sec.id === "providers" ? providersHtml() : "") +
      (sec.id === "events" ? eventsHtml() : "") + `</section>`).join("") +
    shortcutsHtml(d) + `<div id=nofind hidden>No setting matches.</div></div>`;
  $("#set").oninput = $("#set").onchange = e => { if (e.target.id !== "find") mark(); };
  // A redraw (after a save) reads the open category's data again.
  shownOnce.clear();
  wireCats(cats, findWas);
  wireColors();
  wireDesk();
  wireTimes();
  wireHosts();
  wireUpdates();
  wireUpdateMore();
  wireService();
  wireProviders();
  wireVoiceFiles();
  wireEvents();
  // A key field takes the combination pressed in it rather than typed text.
  for (const el of document.querySelectorAll("#set [data-record]")) el.onkeydown = e => {
    if (e.key === "Tab" || (!e.ctrlKey && !e.altKey && !e.metaKey && e.key !== "Backspace")) return;
    e.preventDefault();
    if (e.key === "Backspace" && !e.ctrlKey && !e.altKey && !e.metaKey) { el.value = ""; mark(); return; }
    const c = comboOf(e);
    if (c) { el.value = c; mark(); }
  };
  mark();
}
// Read-only: every key the window answers to (ui.SHORTCUTS). A key that is
// itself a setting shows that setting's saved value.
function shortcutsHtml(d){
  const list = d.shortcuts || [];
  if (!list.length) return "";
  const val = k => { const f = d.fields.find(x => x.key === k); return f ? f.value : null; };
  const keys = k => {
    const v = val(k);
    if (v == null) return esc(k);
    return (Array.isArray(v) ? v : [v]).map(x => `<kbd>${esc(prettyKey(x))}</kbd>`).join(" or ");
  };
  // "Up / Down, Enter" -> each key boxed, the separators left as text.
  const SEP = /^(, | \/ | - )$/;
  const caps = text => text.split(/(, | \/ | - )/)
    .map(p => SEP.test(p) ? esc(p) : `<kbd>${esc(p)}</kbd>`).join("");
  let where = null, rows = "";
  for (const s of list) {
    if (s.where !== where) { where = s.where; rows += `<tr><th colspan=2>${esc(where)}</th></tr>`; }
    rows += `<tr><td>${/^[a-z]+\.[a-z_]+$/.test(s.keys) ? keys(s.keys) : caps(s.keys)}</td>` +
      `<td>${esc(s.what)}</td></tr>`;
  }
  return `<section id="keys" data-cat="keys"><h2>Keyboard shortcuts</h2><table class="keys">${rows}</table></section>`;
}

// -- categories -------------------------------------------------------------
// One category shows at a time; which one is in the address (#updates, from
// the window's update badge, opens that one) and kept for next time. Every
// section stays in the page, hidden, so Save still reads every field.
let cat = null;
function catFromHash(){ return decodeURIComponent(location.hash.replace(/^#(sec-)?/, "")); }
function showCat(id){
  const ids = [...document.querySelectorAll("#catlist [data-cat]")].map(b => b.dataset.cat);
  if (!ids.includes(id)) id = ids[0];
  cat = id;
  for (const s of document.querySelectorAll("#pane section[data-cat]")) s.hidden = s.dataset.cat !== id;
  for (const b of document.querySelectorAll("#catlist [data-cat]")) {
    const on = b.dataset.cat === id;
    b.classList.toggle("on", on); b.setAttribute("aria-selected", on ? "true" : "false");
    b.tabIndex = on ? 0 : -1;
  }
  $("#pane").scrollTop = 0;
  try { localStorage.setItem("imperatorium.settings.cat", id); } catch (e) {}
  if (catFromHash() !== id) history.replaceState(null, "", "#" + encodeURIComponent(id));
  if (onShow[id] && !shownOnce.has(id)) { shownOnce.add(id); onShow[id](); }
}
// Find: every field whose label, help or key has the text, across all
// categories; the category list dims while the results stand in for it.
function findSettings(q){
  q = q.trim().toLowerCase();
  $("#pane").classList.toggle("finding", !!q);
  $("#catlist").classList.toggle("finding", !!q);
  if (!q) {
    for (const f of document.querySelectorAll("#pane .f[data-key], #pane .f[data-find]")) f.hidden = false;
    $("#nofind").hidden = true;
    showCat(cat);
    return;
  }
  let any = false;
  for (const s of document.querySelectorAll("#pane section[data-cat]")) {
    const title = (s.querySelector("h2") || {}).textContent || "";
    const whole = title.toLowerCase().includes(q);
    let hits = 0;
    for (const f of s.querySelectorAll(".f[data-key], .f[data-find]")) {
      const hit = whole || (f.textContent + " " + (f.dataset.key || f.dataset.find)).toLowerCase().includes(q);
      f.hidden = !hit; if (hit) hits++;
    }
    s.hidden = !hits && !whole;
    if (!s.hidden) any = true;
  }
  $("#nofind").hidden = any;
}
function markCats(){
  for (const b of document.querySelectorAll("#catlist [data-cat]")) {
    const s = document.querySelector(`#pane section[data-cat="${CSS.escape(b.dataset.cat)}"]`);
    b.classList.toggle("dirty", !!(s && s.querySelector(".f.dirty")));
    b.classList.toggle("bad", !!(s && s.querySelector(".f.bad")));
  }
}
function wireCats(cats, findWas){
  let saved = null;
  try { saved = localStorage.getItem("imperatorium.settings.cat"); } catch (e) {}
  const list = $("#catlist");
  list.onclick = e => {
    const b = e.target.closest("[data-cat]");
    if (!b) return;
    if ($("#find").value) { $("#find").value = ""; findSettings(""); }
    showCat(b.dataset.cat);
  };
  // Up and Down move through the categories, as in a list, wrapping.
  list.onkeydown = e => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const bs = [...list.querySelectorAll("[data-cat]")];
    const i = bs.findIndex(b => b.dataset.cat === cat);
    const next = bs[wrapStep(i, e.key === "ArrowDown" ? 1 : -1, bs.length)];
    showCat(next.dataset.cat); next.focus();
  };
  $("#find").oninput = () => findSettings($("#find").value);
  $("#find").onkeydown = e => { if (e.key === "Escape") { $("#find").value = ""; findSettings(""); } };
  showCat(cat || catFromHash() || saved || (cats[0] || {}).id);
  if (findWas) { $("#find").value = findWas; findSettings(findWas); }
}
addEventListener("hashchange", () => { const id = catFromHash(); if (id && id !== cat) showCat(id); });
// Desktop notifications belong to the browser, not config.json: each
// browser asks for its own permission, so the switch takes effect at once
// and is kept beside the main window's other per-browser state.
function notifyExtrasHtml(d){
  const err = d.notify_error ? `<div class="f"><label>Last error</label><div class="ctl">` +
    `<span class="err">${esc(d.notify_error)}</span></div></div>` : "";
  if (!("Notification" in window)) return err;
  let on = false;
  try { on = localStorage.getItem("imperatorium.desknotify") === "1" && Notification.permission === "granted"; } catch (e) {}
  return `<div class="f" id="deskrow"><label for="desk">Desktop notification</label><div class="ctl">` +
    `<input type=checkbox id="desk"${on ? " checked" : ""}>` +
    `<span class="help">From the main window when a session starts waiting for you, only while that window ` +
    `is not in front. This browser only; it asks the browser's permission.` +
    (Notification.permission === "denied" ? " The browser has blocked notifications for this page - allow them in its site settings." : "") +
    `</span><span class="when live">applies at once</span></div></div>` + err;
}
function wireDesk(){
  const box = document.getElementById("desk");
  if (!box) return;
  box.onchange = async e => {
    e.stopPropagation();
    if (box.checked && Notification.permission !== "granted"){
      const p = await Notification.requestPermission();
      if (p !== "granted"){ box.checked = false; say("the browser did not allow notifications (" + p + ")", true); return; }
    }
    try { localStorage.setItem("imperatorium.desknotify", box.checked ? "1" : ""); } catch (x) {}
    say(box.checked ? "Desktop notifications on." : "Desktop notifications off.");
  };
}
// Times shown in (2026-12-07, user request): the zone of the times View >
// Display Times puts on the chat - local, UTC (models often say times in
// UTC) or both. Kept in this browser beside Display Times itself, so it
// applies at once; the main window redraws on the storage event.
const TIME_ZONES = [["local", "Local"], ["utc", "UTC"], ["both", "Local + UTC"]];
function timesHtml(){
  let now = "local";
  try { now = localStorage.getItem("imperatorium.timezone") || "local"; } catch (e) {}
  return `<div class="f" data-find="chat.times time zone utc local clock display times"><label for="timezone">Times shown in</label>` +
    `<div class="ctl"><select id="timezone">${TIME_ZONES.map(([v, label]) =>
      `<option value="${v}"${v === now ? " selected" : ""}>${label}</option>`).join("")}</select>` +
    `<span class="help">The times View &gt; Display Times puts on each part of the chat: your computer's clock, UTC, ` +
    `or both side by side. This browser only.</span><span class="when live">applies at once</span></div></div>`;
}
function wireTimes(){
  const box = document.getElementById("timezone");
  if (!box) return;
  box.onchange = e => {
    e.stopPropagation();
    try { localStorage.setItem("imperatorium.timezone", box.value); } catch (x) {}
    say("Times shown in " + box.options[box.selectedIndex].text + ".");
  };
}
// Pure: how an entry is reached, in words - an SSH machine, or a container
// on this computer or on one (2026-12-18: a container and its host are two
// places, and the list says which is which).
function routeText(h){
  if (!h || !h.container) return h && h.ssh && h.ssh !== h.name ? `SSH ${h.ssh}` : "SSH";
  return `container ${h.container} on ${h.ssh || "this computer"}${h.user ? ` as ${h.user}` : ""}`;
}
// Each host with how its last poll went (`/api/hosts`), a Test button that
// checks it piece by piece (`/api/remote/test`, what `remote check` prints),
// a button that polls them all now - a parked one too - rather than at their
// next turn, the containers found on this computer and on each SSH machine
// (`/api/remote/containers`) with a form to set one up, and the form that
// adds a machine (`remote add`, run by the dispatcher: `/api/remote/add`,
// followed with `/api/remote/job`).
function hostsHtml(hosts){
  const list = !hosts || !hosts.length ? `<div class="f"><label>Added</label><div class="ctl">` +
    `<span class="help">Nothing added yet. Set up a container or add a machine below.</span></div></div>` :
    `<div class="f"><label>Added</label><div class="ctl"><ul class="hosts">` + hosts.map(h =>
    `<li>${esc(h.label || h.name)}${h.label && h.label !== h.name ? ` (${esc(h.name)})` : ""} · ${esc(routeText(h))}${
      h.tunnel ? " · tunnel" : ""} <span class="hst" data-host="${esc(h.name)}"></span> ` +
    `<button type=button class="small inl" data-test="${esc(h.name)}">Test</button> ` +
    `<button type=button class="small inl" data-remove="${esc(h.name)}">Remove</button>` +
    `<div class="rres" data-res="${esc(h.name)}" hidden></div></li>`).join("") +
    `</ul><button type=button class="small" id="rrefresh">Refresh now</button>` +
    `<span class="help">Polls every host at once instead of on its next turn (every 20 s, ` +
    `longer for a host that is failing).</span></div></div>`;
  const containers = `<div class="f" id="rctr"><label>Containers</label><div class="ctl">` +
    `<div id="rctr-list"><span class="help">Looking…</span></div>` +
    `<span><button type=button class="small" id="rctr-find">Look again</button></span>` +
    `<span class="help">Running containers, found with docker on this computer and on each SSH machine above. ` +
    `A container is a place of its own: the sessions in a dev container are listed only inside it, so the ` +
    `machine it runs on never shows them. Set one up to have its sessions polled and reported like a ` +
    `machine's; their permission requests stay in their own terminal.</span></div></div>`;
  return list + containers + `<div class="f" id="radd"><label for="radd-host">Add a machine</label><div class="ctl">` +
    `<input type=text id="radd-host" spellcheck=false autocomplete=off placeholder="user@host or an ~/.ssh/config alias">` +
    `<input type=text id="radd-label" spellcheck=false autocomplete=off placeholder="label (optional)">` +
    `<label class="chk"><input type=checkbox id="radd-tunnel" checked> Tunnel: reply to its sessions ` +
    `and answer their permission requests from here</label>` +
    `<label class="chk"><input type=checkbox id="radd-claude"> Install or update Claude Code there if it is ` +
    `missing or too old (Anthropic's installer)</label>` +
    `<span><button type=button class="small" id="radd-test">Test connection</button> ` +
    `<button type=button class="small" id="radd-go">Add</button></span>` +
    `<div class="rres" id="radd-res" hidden></div>` +
    `<pre class="rlog" id="radd-log" hidden></pre><div id="radd-done" hidden></div>` +
    `<span class="help">Imperatorium logs in with an SSH key, never a password: if Test connection says ` +
    `the login was refused, it offers to set one up. Add checks a recent Claude Code is on ` +
    `the machine (installing it if you tick the box), copies Imperatorium's binary there, installs its reporting hooks ` +
    `(with a tunnel) and writes the machine into config.json; the dispatcher polls it after a restart.</span>` +
    `</div></div>`;
}
const MARK = {"ok": ["ok", "ok"], "MISSING": ["missing", "miss"], "--": ["not yet", "na"], "WARN": ["check", "warn"]};
// The answer of /api/remote/test as rows: what is there and what is missing.
function testHtml(d){
  if (!d || (!d.rows && d.error)) return `<div class="rhead miss">${esc((d && d.error) || "not answered")}</div>`;
  const head = d.ok ? (!d.reachable ? "" : d.warn ? "Connected, but look at the rows marked check:"
      : "Connected. Everything it needs is there.")
    : d.reachable ? "Connected, but something is missing:" : d.container ? "Cannot reach the container:" : "Cannot log in:";
  return `<div class="rhead ${d.ok && !d.warn ? "ok" : "miss"}">${esc(head)}</div><ul class="rrows">` + (d.rows || []).map(r => {
    const [word, cls] = MARK[r.mark] || [r.mark, "na"];
    return `<li class="${cls}"><b>${esc(word)}</b> ${esc(r.what)}: ${esc(r.detail)}</li>`;
  }).join("") + `</ul>` + (d.hint ? `<div class="help">${esc(d.hint)}</div>` : "") +
    (d.auth && d.host ? `<button type=button class="small" data-keyfor="${esc(d.host)}">Set up key login</button>` +
      `<div class="rkey" hidden></div>` : "") +
    (d.reachable && !d.ok && !d.configured ? `<div class="help">Add sets up what it can: the binary and the hooks, ` +
      `and Claude Code if you tick the box.</div>` : "");
}
// Pure: /api/remote/containers' answer, a list per place. A container an
// entry already reaches says which; another has Set up, which opens its
// form: the entry's name (suggested), a label, the user its commands run as
// (a dev container's remoteUser, else the image's default), and Test / Add.
function containersHtml(d){
  if (!d || !d.places) return `<div class="rhead miss">${esc((d && d.error) || "not answered")}</div>`;
  let i = 0;
  return d.places.map(p => {
    const where = p.ssh ? esc(p.label || p.ssh) : "this computer";
    if (!p.ok) return `<div class="cplace"><b>${where}</b> <span class="help">${esc(p.error || "could not look")}</span></div>`;
    const list = p.containers || [];
    if (!list.length) return `<div class="cplace"><b>${where}</b> <span class="help">no containers running</span></div>`;
    return `<div class="cplace"><b>${where}</b><ul class="hosts">` + list.map(c => {
      const n = i++;
      const what = `${esc(c.name)} <span class="hst">- ${esc(c.image)}${c.folder ? ` · ${esc(c.folder)}` : ""}${
        c.networks === "host" ? " · host networking" : ""}</span>`;
      if (c.configured) return `<li>${what} <span class="hst">· set up as ${esc(c.configured)}</span></li>`;
      return `<li>${what} <button type=button class="small inl" data-csetup="${n}">Set up…</button>` +
        `<div class="cform" id="cform-${n}" data-container="${esc(c.name)}" data-ssh="${esc(p.ssh || "")}" hidden>` +
        `<label class="cl">Name <input type=text class="c-name" spellcheck=false autocomplete=off value="${esc(c.suggest || c.name)}"></label>` +
        `<label class="cl">Label <input type=text class="c-label" spellcheck=false autocomplete=off placeholder="optional"></label>` +
        `<label class="cl">User <input type=text class="c-user" spellcheck=false autocomplete=off value="${esc(c.remote_user || "")}" ` +
        `placeholder="the image's default user"></label>` +
        (c.remote_user ? `<span class="help">VS Code runs this dev container's terminals and sessions as ${esc(c.remote_user)}.</span>` : "") +
        `<label class="chk"><input type=checkbox class="c-tunnel" checked> Tunnel: its sessions report here, and prompts reach them</label>` +
        `<label class="chk"><input type=checkbox class="c-claude"> Install or update Claude Code in it if it is missing or too old</label>` +
        `<span><button type=button class="small" data-ctest="${n}">Test</button> ` +
        `<button type=button class="small" data-cadd="${n}">Add</button></span>` +
        `<div class="rres" hidden></div><pre class="rlog" hidden></pre><div class="cdone" hidden></div></div></li>`;
    }).join("") + `</ul></div>`;
  }).join("");
}
// /api/remote/key's answer: the key (made just now, or the one there was)
// and the one command, run in a terminal, that copies it to the host. The
// host's password goes to ssh there, never through Imperatorium.
function keyHtml(d, host){
  if (!d || !d.ok) return `<div class="rhead miss">${esc((d && d.error) || "not answered")}</div>`;
  return `<div class="help">${d.made ? `Made a key for this computer: <code>${esc(d.key)}</code>. ` : ""}` +
    `Run this once in a terminal. It asks for ${esc(host)}'s password, then copies the key there; ` +
    `then press Test again.</div><pre class="rcmd">${esc(d.command)}</pre>` +
    `<button type=button class="small" data-copy>Copy</button>`;
}
async function testHost(host, tunnel, out){
  out.hidden = false; out.innerHTML = `<div class="rhead">Testing ${esc(host)}…</div>`;
  let d;
  try { d = await post("/api/remote/test", {host, tunnel}); } catch (e) { d = {error: "dispatcher not answering"}; }
  out.innerHTML = testHtml(d);
  return d;
}
function hostState(st, now){
  if (!st) return {text: "not polled yet", bad: false};
  if (st.error) return {text: `failing, next try in ${Math.max(0, Math.round(st.next_attempt - now))}s: ${st.error}`, bad: true};
  const ago = Math.max(0, Math.round(now - (st.polled_at || now)));
  return {text: `answered ${ago < 60 ? ago + "s" : Math.round(ago / 60) + " min"} ago`, bad: false};
}
async function drawHosts(){
  let d;
  try { d = await get("/api/hosts"); } catch (e) { return; }
  const now = Date.now() / 1000;
  for (const el of document.querySelectorAll("#set .hst[data-host]")) {
    const s = hostState((d.status || {})[el.dataset.host], now);
    el.textContent = "- " + s.text; el.classList.toggle("bad", s.bad);
  }
}
// Where the add under way shows: the machine form's log, or the log in the
// container form whose Add started it.
let addOut = null;
function addTarget(){
  if (addOut && document.body.contains(addOut.log)) return addOut;
  return {log: document.getElementById("radd-log"), done: document.getElementById("radd-done"),
    buttons: ["radd-go", "radd-test"].map(id => document.getElementById(id))};
}
// The add under way or last finished: its lines, then what comes next.
function drawAddJob(j){
  const {log, done, buttons} = addTarget();
  if (!log || !j || !j.job) return;
  log.hidden = false; log.textContent = (j.log || []).join("\n") + (j.running ? "\n…" : "");
  log.scrollTop = log.scrollHeight;
  for (const b of buttons) if (b) b.disabled = !!j.running;
  done.hidden = j.running;
  if (j.running) return;
  done.innerHTML = j.added
    ? `<div class="rhead ok">${esc(j.host)} is added. The dispatcher starts polling it when it restarts.</div>` +
      (j.can_restart ? `<button type=button class="small" id="radd-restart">Restart the dispatcher now</button>`
        : `<div class="help">Restart it with <code>imperatorium restart dispatcher</code>.</div>`)
    : `<div class="rhead miss">${esc(j.host)} was not added: the lines above say why.</div>`;
  const rb = done.querySelector("#radd-restart");
  if (rb) rb.onclick = async () => {
    rb.disabled = true;
    let d;
    try { d = await post("/api/remote/restart", {}); } catch (e) { d = {error: "dispatcher not answering"}; }
    // A new dispatcher is noticed by checkBoot, which reloads this page.
    say(d.ok ? "Restarting the dispatcher - this page reloads when it is back." : (d.error || "not restarted"), !d.ok);
    if (!d.ok) rb.disabled = false;
  };
}
// A poll that fails is tried again after a growing wait, and given up after
// POLL_RETRIES failures in a row (2026-12-12 review: it retried for ever).
const POLL_RETRIES = 10;
// Pure: ms to wait before retry `n` (1 for the first) of a failed poll:
// 2 s, doubling to 15 s; null once `n` is past the cap.
const pollBackoff = n => n > POLL_RETRIES ? null : Math.min(2000 * 2 ** (n - 1), 15000);
async function followAdd(tries = 0){
  let j;
  try { j = await get("/api/remote/job"); } catch (e) {
    const wait = pollBackoff(tries + 1);
    if (wait == null) say("The dispatcher stopped answering, so this page cannot follow the add - reload it to look again.", true);
    else setTimeout(() => followAdd(tries + 1), wait);
    return;
  }
  drawAddJob(j);
  if (j.running) { setTimeout(followAdd, 1000); return; }
  if (j.added && !document.querySelector(`#set .hst[data-host="${CSS.escape(j.host)}"]`)) {
    // Redraw for the new host and the restart banner, unless that would drop unsaved edits.
    if (form && Object.keys(changes()).length) say(`${j.host} added - save or revert your other changes, then reload to see it listed.`);
    else load();
  }
}
// /api/remote/containers into the Containers list.
async function findContainers(){
  const box = document.getElementById("rctr-list"), again = document.getElementById("rctr-find");
  if (!box) return;
  box.innerHTML = `<span class="help">Looking…</span>`;
  if (again) again.disabled = true;
  let d;
  try { d = await post("/api/remote/containers", {}); } catch (e) { d = {error: "dispatcher not answering"}; }
  box.innerHTML = containersHtml(d);
  if (again) again.disabled = false;
}
// A container form's route and choices, as /api/remote/test and /add take them.
function containerAsk(f){
  const v = c => f.querySelector(c).value.trim();
  return {host: v(".c-name"), label: v(".c-label"), user: v(".c-user"), container: f.dataset.container,
    ssh: f.dataset.ssh, tunnel: f.querySelector(".c-tunnel").checked, install_claude: f.querySelector(".c-claude").checked};
}
async function containerClick(e){
  const s = e.target.closest("[data-csetup]"), t = e.target.closest("[data-ctest]"), a = e.target.closest("[data-cadd]");
  if (s) { const f = document.getElementById("cform-" + s.dataset.csetup); f.hidden = !f.hidden; return; }
  const b = t || a;
  if (!b) return;
  const f = document.getElementById("cform-" + (t ? t.dataset.ctest : a.dataset.cadd)), ask = containerAsk(f);
  if (!ask.host) { say("Give the container a name to be known by.", true); f.querySelector(".c-name").focus(); return; }
  const out = f.querySelector(".rres");
  if (t) {
    t.disabled = true;
    out.hidden = false; out.innerHTML = `<div class="rhead">Testing ${esc(ask.container)}…</div>`;
    let d;
    try { d = await post("/api/remote/test", ask); } catch (x) { d = {error: "dispatcher not answering"}; }
    out.innerHTML = testHtml(d);
    t.disabled = false;
    return;
  }
  const buttons = [...f.querySelectorAll("button")];
  for (const x of buttons) x.disabled = true;
  let d;
  try { d = await post("/api/remote/add", ask); } catch (x) { d = {error: "dispatcher not answering"}; }
  if (!d.ok) { say(d.error || "not started", true); for (const x of buttons) x.disabled = false; return; }
  out.hidden = true;
  addOut = {log: f.querySelector(".rlog"), done: f.querySelector(".cdone"), buttons};
  say(`Adding ${d.host}…`);
  followAdd();
}
function wireHosts(){
  const list = document.getElementById("rctr-list");
  // Looked for when the section is first shown (onShow), not on every draw:
  // it runs docker here and over SSH on each machine.
  if (list) list.onclick = containerClick;
  const find = document.getElementById("rctr-find");
  if (find) find.onclick = findContainers;
  const btn = document.getElementById("rrefresh");
  if (btn) {
    drawHosts();
    btn.onclick = async () => {
      btn.disabled = true;
      try {
        const d = await post("/api/remote/refresh", {});
        say(d.ok ? `Polling ${d.hosts} host${d.hosts === 1 ? "" : "s"} now.` : (d.error || "not refreshed"), !d.ok);
      } catch (e) { say("dispatcher not answering", true); }
      // An answering host is back within seconds; one that times out, in ~30.
      for (const ms of [3000, 10000, 35000]) setTimeout(drawHosts, ms);
      setTimeout(() => { btn.disabled = false; }, 3000);
    };
  }
  for (const b of document.querySelectorAll("#set [data-test]")) b.onclick = async () => {
    b.disabled = true;
    await testHost(b.dataset.test, true, document.querySelector(`#set [data-res="${CSS.escape(b.dataset.test)}"]`));
    b.disabled = false;
  };
  // Key setup, under any test that says the login was refused.
  const pane = document.getElementById("sec-remote");
  if (pane) pane.onclick = async e => {
    const kb = e.target.closest("[data-keyfor]"), cb = e.target.closest("[data-copy]");
    const rm = e.target.closest("[data-remove]"), ra = e.target.closest("[data-restart-after]");
    if (rm) {
      const h = rm.dataset.remove;
      confirmIn(rm, `Remove ${h}? Its hooks come off it and it leaves config.json.`, "Remove",
        row => removeHost(h, row.querySelector("input").checked, document.querySelector(`#set [data-res="${CSS.escape(h)}"]`)),
        `<label class="chk"><input type=checkbox> also delete ~/.claude/imperatorium there</label>`);
      return;
    }
    if (ra) {
      ra.disabled = true;
      let d;
      try { d = await post("/api/remote/restart", {}); } catch (x) { d = {error: "dispatcher not answering"}; }
      say(d.ok ? "Restarting the dispatcher - this page reloads when it is back." : (d.error || "not restarted"), !d.ok);
      if (!d.ok) ra.disabled = false;
      return;
    }
    if (kb) {
      kb.disabled = true;
      let d;
      try { d = await post("/api/remote/key", {host: kb.dataset.keyfor}); } catch (x) { d = {error: "dispatcher not answering"}; }
      const out = kb.nextElementSibling;
      out.hidden = false; out.innerHTML = keyHtml(d, kb.dataset.keyfor);
      kb.disabled = false;
    } else if (cb) {
      const text = cb.previousElementSibling.textContent;
      try { await navigator.clipboard.writeText(text); say("Copied."); }
      catch (x) { say("could not copy: select the command and copy it", true); }
    }
  };
  const host = document.getElementById("radd-host");
  if (!host) return;
  const value = () => host.value.trim(), tunnel = () => document.getElementById("radd-tunnel").checked;
  const need = () => { if (!value()) { say("Name the machine first: user@host or an ~/.ssh/config alias.", true); host.focus(); } return !!value(); };
  const test = document.getElementById("radd-test"), go = document.getElementById("radd-go");
  test.onclick = async () => {
    if (!need()) return;
    test.disabled = true;
    await testHost(value(), tunnel(), document.getElementById("radd-res"));
    test.disabled = false;
  };
  go.onclick = async () => {
    if (!need()) return;
    go.disabled = test.disabled = true;
    let d;
    try { d = await post("/api/remote/add", {host: value(), label: document.getElementById("radd-label").value.trim(),
      tunnel: tunnel(), install_claude: document.getElementById("radd-claude").checked}); }
    catch (e) { d = {error: "dispatcher not answering"}; }
    if (!d.ok) { say(d.error || "not started", true); go.disabled = test.disabled = false; return; }
    document.getElementById("radd-res").hidden = true;
    addOut = null;
    say(`Adding ${d.host}…`);
    followAdd();
  };
  host.onkeydown = e => { if (e.key === "Enter") { e.preventDefault(); test.click(); } };
  // An add started before this page was drawn (or before a reload).
  get("/api/remote/job").then(j => { drawAddJob(j); if (j && j.running) followAdd(); }).catch(() => {});
}
// The native binary's update check (`/api/update`): this version, the newest
// release the last check saw and what is new in it, and the button that
// installs it. Below it, a preview build, looked for only when asked
// ({preview: true}): the daily check and the badge stay on releases. The
// Python dispatcher has none and updates by git.
function updatesHtml(){
  return `<div class="f"><label>Version</label><div class="ctl"><span id="updst" class="help">…</span>` +
    `<pre id="updnotes" hidden></pre>` +
    `<span><button type=button class="small" id="updcheck">Check now</button> ` +
    `<button type=button class="small" id="updapply" hidden>Update</button></span>` +
    `<span class="help">Update downloads the new binary, checks its SHA-256 and restarts the ` +
    `dispatcher, the hotkey and the Stream Deck; Claude Code sessions keep running, and this ` +
    `window reloads when the dispatcher is back.</span></div></div>` +
    `<div class="f" id="prevf" hidden><label>Preview build</label><div class="ctl"><span id="prevst" class="help">…</span>` +
    `<pre id="prevnotes" hidden></pre>` +
    `<span><button type=button class="small" id="prevcheck">Check for a preview</button> ` +
    `<button type=button class="small" id="prevapply" hidden>Install preview</button></span>` +
    `<span class="help">Previews carry what is coming in the next release, sooner, and break more ` +
    `often. Installing one is checked and restarts things the same way as Update. To go back, ` +
    `Roll back (below) puts back the binary it replaced; the next ` +
    `release newer than the preview is offered as usual.</span></div></div>`;
}
function agoText(s){
  s = Math.max(0, Math.round(s));
  return s < 60 ? s + "s" : s < 7200 ? Math.round(s / 60) + " min" : Math.round(s / 3600) + " h";
}
function updateLine(d, now){
  if (!d || !d.ok) return {text: "Updates come with the native binary; this dispatcher updates by git.", bad: false};
  const head = `Imperatorium ${d.current}`;
  if (d.applying) return {text: head + ` · updating to ${d.applying_to || d.latest}…`, bad: false};
  if (!d.checked_at) return {text: head + (d.check ? " · not checked yet" : " · checking is off"), bad: false};
  const ago = agoText(now - d.checked_at);
  if (d.error) return {text: head + ` · the check ${ago} ago failed: ${d.error}`, bad: true};
  return {text: head + (d.newer ? ` · ${d.latest} is out` : " · up to date") + ` (checked ${ago} ago)`, bad: false};
}
// The preview line: what the last preview check (if any) found.
function previewLine(d, now){
  const p = d && d.preview, onPreview = /-preview/.test((d && d.current) || "");
  if (!p || !p.checked_at) return {text: onPreview ? "This is a preview build. Look for a newer one here."
    : "Not checked. The daily check never offers a preview; look for one here.", bad: false};
  const ago = agoText(now - p.checked_at);
  if (p.error) return {text: `The check ${ago} ago failed: ${p.error}`, bad: true};
  if (p.newer) return {text: `Preview ${p.latest} is available (checked ${ago} ago)` +
    (p.installable === false ? ", but has no build for this machine" : ""), bad: false};
  return {text: (p.latest === d.current ? `You are on the newest preview, ${p.latest}`
    : `The newest preview, ${p.latest}, is not newer than this version`) + ` (checked ${ago} ago)`, bad: false};
}
async function drawUpdates(d){
  if (d === undefined) {
    try { d = await get("/api/update"); } catch (e) { d = null; }
  }
  const st = document.getElementById("updst");
  if (!st) return d;
  const now = Date.now() / 1000, line = updateLine(d, now);
  st.textContent = line.text; st.classList.toggle("bad", line.bad);
  const notes = document.getElementById("updnotes"), apply = document.getElementById("updapply");
  const fresh = !!(d && d.ok && d.newer);
  notes.hidden = !(fresh && d.notes);
  notes.textContent = fresh && d.notes ? `What's new in ${d.latest}\n\n${d.notes}` : "";
  apply.hidden = !(fresh && d.installable !== false && !d.applying);
  apply.textContent = fresh ? `Update to ${d.latest}` : "Update";
  document.getElementById("updcheck").hidden = !(d && d.ok);
  // The preview row: only where the binary can update itself.
  const pf = document.getElementById("prevf");
  pf.hidden = !(d && d.ok);
  if (!pf.hidden) {
    const p = d.preview || {}, pl = previewLine(d, now), ps = document.getElementById("prevst");
    ps.textContent = pl.text; ps.classList.toggle("bad", pl.bad);
    const pn = document.getElementById("prevnotes"), pa = document.getElementById("prevapply");
    const pfresh = !!(p.newer && !p.error);
    pn.hidden = !(pfresh && p.notes);
    pn.textContent = pfresh && p.notes ? `What's new in ${p.latest}\n\n${p.notes}` : "";
    pa.hidden = !(pfresh && p.installable !== false && !d.applying);
    pa.textContent = pfresh ? `Install preview ${p.latest}` : "Install preview";
  }
  drawUpdateMore(d);
  return d;
}
async function postUpdate(path, body){
  try { return await post(path, body || {}); }
  catch (e) { return {ok: false, error: "not answered"}; }
}
function wireUpdates(){
  const check = document.getElementById("updcheck"), apply = document.getElementById("updapply");
  if (!check) return;
  const pcheck = document.getElementById("prevcheck"), papply = document.getElementById("prevapply");
  drawUpdates();
  check.onclick = async () => {
    check.disabled = true; say("checking for updates…");
    const d = await postUpdate("/api/update/check");
    drawUpdates(d);
    say(d.error ? "the check failed" : d.newer ? `${d.latest} is out` : "Imperatorium is up to date", !!d.error);
    check.disabled = false;
  };
  const install = (btn, preview) => async () => {
    btn.disabled = true;
    const d = await postUpdate("/api/update/apply", preview ? {preview: true} : {});
    say(d.ok ? `${preview ? "Installing preview" : "Updating to"} ${d.version}: the dispatcher restarts in a moment.`
      : (d.error || "not updated"), !d.ok);
    btn.disabled = false;
    drawUpdates();
  };
  apply.onclick = install(apply, false);
  pcheck.onclick = async () => {
    pcheck.disabled = true; say("looking for a preview…");
    const d = await postUpdate("/api/update/check", {preview: true});
    drawUpdates(d);
    const p = (d && d.preview) || {};
    say(!d.ok || p.error ? "the preview check failed" : p.newer ? `preview ${p.latest} is available` : "no newer preview",
      !d.ok || !!p.error);
    pcheck.disabled = false;
  };
  papply.onclick = install(papply, true);
}
// -- what the command line alone could do (2026-11-30) ------------------------
// docs/cli-only-tasks.md listed it; each of these runs the same command
// through the dispatcher (admin.rs).

// A step before anything that cannot be taken back: the button gives way to
// the question, a Yes and a Cancel, in place. `extra` is more of the
// question (a checkbox); `onYes` gets the row, to read it.
function confirmIn(btn, question, yes, onYes, extra){
  const row = document.createElement("span");
  row.className = "ask";
  row.innerHTML = `<span>${esc(question)}</span>${extra || ""}<button type=button class="small danger" data-yes>${
    esc(yes)}</button> <button type=button class="small" data-no>Cancel</button>`;
  btn.hidden = true;
  btn.after(row);
  const done = () => { row.remove(); btn.hidden = false; };
  row.querySelector("[data-no]").onclick = done;
  row.querySelector("[data-yes]").onclick = () => { onYes(row); done(); };
  row.querySelector("[data-yes]").focus();
}

// A job (`GET /api/job?kind=`): its lines in `pre` as it goes, then `onDone`.
async function followJob(kind, pre, onDone, tries = 0){
  let j;
  try { j = await get("/api/job?kind=" + encodeURIComponent(kind)); } catch (e) {
    const wait = pollBackoff(tries + 1);
    if (wait == null){
      pre.hidden = false;
      pre.textContent += (pre.textContent ? "\n" : "") + "(stopped waiting: the dispatcher did not answer - reload this page to look again)";
    } else setTimeout(() => followJob(kind, pre, onDone, tries + 1), wait);
    return;
  }
  if (!j || !j.job) return;
  pre.hidden = false;
  pre.textContent = (j.log || []).join("\n") + (j.running ? "\n…" : "");
  pre.scrollTop = pre.scrollHeight;
  if (j.running) { setTimeout(() => followJob(kind, pre, onDone), 1000); return; }
  if (onDone) onDone(j);
}

// -- Remotes and Containers: Remove ----------------------------------------
// `remote remove HOST -y --no-restart [--purge]`: its hooks come off the
// machine and it leaves config.json; the dispatcher polls it until restarted.
async function removeHost(host, purge, out){
  out.hidden = false; out.innerHTML = `<div class="rhead">Removing ${esc(host)}…</div><pre class="rlog" hidden></pre>`;
  let d;
  try { d = await post("/api/remote/remove", {host, purge}); } catch (e) { d = {error: "dispatcher not answering"}; }
  if (!d.ok) { out.innerHTML = `<div class="rhead miss">${esc(d.error || "not removed")}</div>`; return; }
  followJob("remote-remove", out.querySelector(".rlog"), j => {
    out.querySelector(".rhead").outerHTML = j.code === 0
      ? `<div class="rhead ok">${esc(host)} is removed. The dispatcher stops polling it when it restarts.</div>` +
        `<button type=button class="small" data-restart-after>Restart the dispatcher now</button>`
      : `<div class="rhead miss">${esc(host)} was not removed cleanly: the lines below say why.</div>`;
  });
}

// -- Updates: roll back, or one version ----------------------------------
function updateMoreHtml(){
  return `<div class="f" id="rollf" data-find="roll back rollback previous version" hidden><label>Roll back</label><div class="ctl">` +
    `<span id="rollst" class="help"></span>` +
    `<span><button type=button class="small" id="rollgo">Roll back</button></span>` +
    `<span class="help">Puts back the binary the last update replaced, and restarts like an update does. ` +
    `Rolling back again undoes it.</span></div></div>` +
    `<div class="f" id="pinf" data-find="install a version older newer release"><label for="pinv">Install a version</label><div class="ctl">` +
    `<span><input type=text id="pinv" spellcheck=false autocomplete=off placeholder="0.4.0 or 0.4.0-preview.2"> ` +
    `<button type=button class="small inl" id="pingo">Install</button></span>` +
    `<span class="help">Any release, newer or older, checked against its signed manifest like an update. ` +
    `An older version that finds state written by a newer one will not start, and says which version to ` +
    `install: then run <code>imperatorium update --version X</code> in a terminal.</span></div></div>`;
}
function drawUpdateMore(d){
  const f = document.getElementById("rollf");
  if (!f) return;
  f.hidden = !(d && d.ok && d.previous);
  if (!f.hidden) document.getElementById("rollst").textContent = `The binary before the last update, ${d.previous}, is kept.`;
  document.getElementById("pinf").hidden = !(d && d.ok);
}
function wireUpdateMore(){
  const roll = document.getElementById("rollgo"), pin = document.getElementById("pingo"), v = document.getElementById("pinv");
  if (!roll) return;
  const run = async (body, what) => {
    const d = await postUpdate("/api/update/apply", body);
    say(d.ok ? `${what} ${d.version}: the dispatcher restarts in a moment.` : (d.error || "not done"), !d.ok);
    drawUpdates();
  };
  roll.onclick = () => {
    const was = (document.getElementById("rollst").textContent.match(/update, (.+), is kept/) || [])[1] || "the previous version";
    confirmIn(roll, `Go back to ${was}?`, "Roll back", () => run({rollback: true}, "Rolling back to"));
  };
  pin.onclick = () => {
    const want = v.value.trim().replace(/^v/, "");
    if (!/^\d+\.\d+(\.\d+)?(-[\w.]+)?$/.test(want)) { say("Name a version: 0.4.0, or 0.4.0-preview.2.", true); v.focus(); return; }
    confirmIn(pin, `Install ${want} in place of this version?`, `Install ${want}`, () => run({version: want}, "Installing"));
  };
  v.onkeydown = e => { if (e.key === "Enter") { e.preventDefault(); pin.click(); } };
}

// -- Service ----------------------------------------------------------------
// Each part's unit and state (`GET /api/service`), and `imperatorium
// start|stop|restart PART` for it. Only the live dispatcher, run by its own
// unit, may: a test's or a foreground copy says to use a terminal.
const PART_NAMES = {dispatcher: "Dispatcher", streamdeck: "Stream Deck", hotkey: "Global hotkey"};
const PART_HELP = {dispatcher: "Serves this window and keeps track of the sessions.",
  streamdeck: "Draws the Stream Deck's keys.", hotkey: "Brings the window up from anywhere."};
function serviceHtml(){
  return `<div class="f" data-find="service stop start restart dispatcher stream deck hotkey"><label>Parts</label><div class="ctl">` +
    `<div id="svc"><span class="help">…</span></div>` +
    `<span><button type=button class="small" id="svcrefresh">Refresh</button> ` +
    `<button type=button class="small" data-svc="restart" data-part="all">Restart everything</button> ` +
    `<button type=button class="small danger" data-svc="stop" data-part="all">Stop everything</button></span>` +
    `<span class="help">Claude Code sessions keep running whatever is stopped here. Stopping the dispatcher ` +
    `closes this window's connection: start it again with <code>imperatorium start</code> in a terminal ` +
    `(it stays stopped until then, and through a restart of the computer only if the service is off).</span>` +
    `</div></div>`;
}
// Pure: whether a unit's state (schtasks, systemd or launchd words) is running.
function partRunning(state){ return /^(running|active|loaded)$/i.test(String(state || "").trim()); }
function serviceRows(d){
  if (!d || !d.ok) return `<span class="help">${esc((d && d.error) || "not answered")}</span>`;
  const no = d.can_control ? "" : " disabled";
  return `<ul class="hosts">` + d.parts.map(p => {
    const run = partRunning(p.state);
    const state = !p.installed ? "not installed" : run ? "running" : (p.state || "stopped").toLowerCase();
    const btns = !p.installed ? "" : p.part === "dispatcher"
      ? `<button type=button class="small inl" data-svc="restart" data-part="dispatcher"${no}>Restart</button> ` +
        `<button type=button class="small inl danger" data-svc="stop" data-part="dispatcher"${no}>Stop</button>`
      : (run ? `<button type=button class="small inl" data-svc="restart" data-part="${p.part}"${no}>Restart</button> ` +
               `<button type=button class="small inl" data-svc="stop" data-part="${p.part}"${no}>Stop</button>`
             : `<button type=button class="small inl" data-svc="start" data-part="${p.part}"${no}>Start</button>`);
    return `<li title="${esc(p.unit || "")}">${esc(PART_NAMES[p.part] || p.part)} <span class="hst${
      run || !p.installed ? "" : " bad"}">- ${esc(state)}</span> ${btns}<div class="help">${esc(PART_HELP[p.part] || "")}</div></li>`;
  }).join("") + `</ul>` + (d.can_control ? "" : `<span class="help">This dispatcher is not the one the service runs, ` +
    `so it leaves the service alone: use <code>imperatorium start|stop|restart</code> in a terminal.</span>`);
}
let svcCan = false;
async function drawService(){
  const box = document.getElementById("svc");
  if (!box) return;
  let d;
  try { d = await get("/api/service"); } catch (e) { d = {error: "dispatcher not answering"}; }
  svcCan = !!(d && d.can_control);
  box.innerHTML = serviceRows(d);
  for (const b of document.querySelectorAll('#sec-service [data-part="all"]')) b.disabled = !svcCan;
}
async function serviceDo(op, part){
  let d;
  try { d = await post("/api/service", {op, part}); } catch (e) { d = {error: "dispatcher not answering"}; }
  if (!d.ok) { say(d.error || "not done", true); return; }
  const what = part === "all" ? "everything" : PART_NAMES[part] || part;
  const ends = part === "all" || part === "dispatcher";
  say(op === "stop" && ends ? `Stopping ${what}: this window loses its dispatcher. Start it again with imperatorium start.`
    : op === "restart" && ends ? `Restarting ${what}: this page reloads when the dispatcher is back.`
    : `${op === "stop" ? "Stopping" : op === "start" ? "Starting" : "Restarting"} ${what}…`);
  for (const ms of [2500, 6000]) setTimeout(drawService, ms);
}
function wireService(){
  const sec = document.getElementById("sec-service");
  if (!sec) return;
  sec.onclick = e => {
    if (e.target.closest("#svcrefresh")) { drawService(); return; }
    const b = e.target.closest("[data-svc]");
    if (!b || b.disabled) return;
    const op = b.dataset.svc, part = b.dataset.part;
    if (op === "stop" && (part === "dispatcher" || part === "all")) {
      confirmIn(b, `Stop ${part === "all" ? "everything" : "the dispatcher"}? This window cannot start it again.`,
        "Stop", () => serviceDo(op, part));
    } else serviceDo(op, part);
  };
}

// -- Providers: OpenRouter and other gateways (2026-12-02) ------------------
// A profile sends a session's model calls to a gateway instead of the
// Claude login (docs/research-openrouter.md). Its key is kept encrypted
// beside config.json and only ever shown masked; its models are the ones
// New Session and /model offer. Each change here is saved at once
// (/api/providers/save), not with the form's Save.
let provData = null;
function providersHtml(){
  return `<div class="f" data-find="openrouter provider gateway api key model kimi glm deepseek qwen gpt gemini grok">` +
    `<label>Providers</label><div class="ctl"><div id="provs"><span class="help">…</span></div>` +
    `<span class="help">A session started on a provider's model runs in Claude Code as usual - hooks, approvals, ` +
    `this window - but its model calls go to that provider and are billed to its key, not your Claude plan. ` +
    `Pick its models in New session or with /model; picking one on the other side resumes the session there.</span>` +
    `</div></div>`;
}
// Pure: "$1.20 used today · $98.80 left of $100", from GET /v1/key.
function creditLine(c){
  if (!c) return "";
  const m = v => "$" + (Math.round(v * 100) / 100).toFixed(2);
  const parts = [];
  if (c.usage_daily != null) parts.push(m(c.usage_daily) + " today");
  if (c.usage_monthly != null) parts.push(m(c.usage_monthly) + " this month");
  if (c.limit != null && c.limit_remaining != null) parts.push(m(c.limit_remaining) + " left of " + m(c.limit));
  else if (c.limit == null) parts.push("no limit on this key");
  return parts.join(" · ");
}
// Pure: one profile's block.
function providerHtml(p, modes){
  const rows = (p.models || []).map((m, i) => `<tr data-model="${esc(m.id)}"><td><b>${esc(shortName(m.name || m.id))}</b>` +
    `<div class="help"><code>${esc(m.id)}</code>${m.description ? " · " + esc(m.description.replace(/^[^·]*· /, "")) : ""}` +
    `${m.listed === false ? " · not in the provider's list" : ""}</div>` +
    (m.cache ? `<div class="help">${esc(m.cache)}</div>` : "") + `</td>` +
    `<td class="pm"><button type=button class=small data-pmove="-1" ${i ? "" : "disabled"} aria-label="up">↑</button>` +
    `<button type=button class=small data-pmove="1" ${i < p.models.length - 1 ? "" : "disabled"} aria-label="down">↓</button>` +
    `<button type=button class="small" data-pdrop>Remove</button></td></tr>`).join("");
  const opts = (sel, none) => `<option value="">${esc(none)}</option>` + (p.models || []).map(m =>
    `<option value="${esc(m.id)}"${m.id === sel ? " selected" : ""}>${esc(shortName(m.name || m.id))}</option>`).join("") +
    (sel && !(p.models || []).some(m => m.id === sel) ? `<option value="${esc(sel)}" selected>${esc(sel)}</option>` : "");
  const key = p.key ? `key <code>${esc(p.key_masked || "")}</code>` : `<b>no key yet</b>`;
  const credit = p.credit ? " · " + esc(creditLine(p.credit)) : "";
  return `<div class="prov" data-prov="${esc(p.name)}">` +
    `<div class="provhd"><label><input type=checkbox data-pon ${p.enabled ? "checked" : ""}> <b>${esc(p.label)}</b></label> ` +
    `<span class="help">${key}${credit}${p.error ? ` · <span class="bad">${esc(p.error)}</span>` : ""}</span></div>` +
    `<div class="provrow"><input type=password data-pkey autocomplete=off spellcheck=false placeholder="${
      p.key ? "paste a new key to replace it" : p.openrouter ? "sk-or-… (openrouter.ai/keys)" : "API key"}">` +
    `<button type=button class=small data-psavekey>Save key</button>` +
    (p.key ? `<button type=button class="small danger" data-pforget>Forget key</button>` : "") + `</div>` +
    `<div class="provrow"><span class="help">Models offered (first is the default):</span></div>` +
    `<table class="provmodels">${rows || `<tr><td class="help">none - add one below</td></tr>`}</table>` +
    `<div class="provrow"><input type=search data-pfind placeholder="Add a model: search the ${p.catalog_count || ""} models ${esc(p.label)} lists" ` +
    `spellcheck=false><button type=button class=small data-prefresh>Refresh list</button></div><div class="provhits"></div>` +
    `<div class="provrow"><label>Default model <select data-pf="main">${opts(p.main, "the first above")}</select></label> ` +
    `<label>Background calls <select data-pf="haiku">${opts(p.haiku, "the default model")}</select></label> ` +
    `<label>Subagents <select data-pf="subagent">${opts(p.subagent, "the session's model")}</select></label></div>` +
    provCacheHtml(p) +
    `<div class="provrow"><label title="the mode a new session on it starts in; a session switched to it keeps its own mode">Starts in <select data-pf="permission_mode"><option value="">your own default mode</option>${
      (modes || []).map(m => `<option${m === p.permission_mode ? " selected" : ""}>${esc(m)}</option>`).join("")}</select></label>` +
    `<span class="help">unless New session picks a mode</span></div>` +
    (p.catalog_at ? `<div class="help">model list from ${esc(new Date(p.catalog_at * 1000).toLocaleString())}</div>` : "") +
    `</div>`;
}
// Pure: a profile's prompt-cache lifetimes (2026-12-23). Only a Claude
// model's can be set through a gateway, so the row is there when the
// profile offers one (or a lifetime is already set); other models say
// what their cache does on their own row (cache_note).
const PROV_TTL = [["", "Claude Code's default (5 minutes)"], ["1h", "1 hour"], ["5m", "5 minutes"]];
function provCacheHtml(p){
  if (!p.claude_models && !p.cache_conversation && !p.cache_subagents) return "";
  const sel = (f, v) => `<select data-pf="${f}">` + PROV_TTL.map(([k, l]) =>
    `<option value="${k}"${k === (v || "") ? " selected" : ""}>${esc(l)}</option>`).join("") + `</select>`;
  return `<div class="provrow"><label title="how long a Claude model keeps the conversation cached after each reply: ` +
    `1 hour costs 2x input per write instead of 1.25x, and saves re-sending the context after a pause">` +
    `Conversation cache ${sel("cache_conversation", p.cache_conversation)}</label> ` +
    `<label title="subagents, compaction and background calls">Subagent cache ${sel("cache_subagents", p.cache_subagents)}</label>` +
    `<span class="help">Claude models only; a session takes it when it starts or resumes</span></div>`;
}
// Pure: OpenRouter's "Vendor: Name" without the vendor.
function shortName(n){ const i = String(n).indexOf(": "); return i > 0 ? String(n).slice(i + 2) : String(n); }
async function drawProviders(){
  const box = document.getElementById("provs");
  if (!box) return;
  let d;
  try { d = await get("/api/providers"); } catch (e) { d = {ok: false, error: "dispatcher not answering"}; }
  if (!d.ok) { box.innerHTML = `<span class="help bad">${esc(d.error || "unavailable")}</span>`; return; }
  provData = d;
  box.innerHTML = (d.providers || []).map(p => providerHtml(p, d.permission_modes)).join("");
}
// The main window's pickers keep the providers' models for 10 minutes;
// this tells them to ask again (its "storage" listener, 2026-12-06).
function providersChanged(){
  try { localStorage.setItem("imperatorium.providers", String(Date.now())); } catch (e) {}
}
async function provSave(name, body){
  let d;
  try { d = await post("/api/providers/save", {name, ...body}); } catch (e) { d = {ok: false, error: "dispatcher not answering"}; }
  if (!d.ok) { say(d.error || "not saved", true); return; }
  providersChanged();
  say("Saved.");
  drawProviders();
}
function provOf(name){ return ((provData && provData.providers) || []).find(p => p.name === name); }
let provFindTimer = 0;
async function provFind(block, name, q){
  const hits = block.querySelector(".provhits");
  if (!q.trim()) { hits.innerHTML = ""; return; }
  let d;
  try { d = await get("/api/providers/catalog?name=" + encodeURIComponent(name) + "&q=" + encodeURIComponent(q)); }
  catch (e) { d = {ok: false}; }
  if (!d.ok) { hits.innerHTML = `<span class="help bad">${esc(d.error || "unavailable")}</span>`; return; }
  hits.innerHTML = (d.models || []).slice(0, 30).map(m => `<div class="provhit"><span><b>${esc(shortName(m.name))}</b> ` +
    `<code>${esc(m.id)}</code><span class="help"> ${esc(m.description || "")}</span></span>` +
    (m.listed ? `<span class="help">offered</span>` : `<button type=button class=small data-padd="${esc(m.id)}">Add</button>`) +
    `</div>`).join("") || (d.total ? `<span class="help">no match</span>`
      : `<span class="help">the provider's list is not loaded yet: save a key, or press Refresh list</span>`);
}
function wireProviders(){
  const sec = document.getElementById("sec-providers");
  if (!sec) return;
  sec.addEventListener("click", async e => {
    const block = e.target.closest("[data-prov]");
    if (!block) return;
    const name = block.dataset.prov, p = provOf(name);
    if (!p) return;
    const ids = (p.models || []).map(m => m.id);
    const t = e.target;
    if (t.closest("[data-psavekey]")) {
      const key = block.querySelector("[data-pkey]").value.trim();
      if (!key) { say("paste the key first", true); return; }
      say("checking the key with " + p.label + "…");
      let d;
      try { d = await post("/api/providers/key", {name, key}); } catch (x) { d = {ok: false, error: "dispatcher not answering"}; }
      if (!d.ok) { say(d.error || "not saved", true); return; }
      providersChanged();
      say("Key saved (" + d.key_masked + "). Its models are in New session and /model.");
      drawProviders();
    } else if (t.closest("[data-pforget]")) {
      confirmIn(t.closest("[data-pforget]"), `Forget the ${p.label} key? Sessions on it stop working until a key is saved again.`,
        "Forget", async () => {
          try { await post("/api/providers/key", {name, forget: true}); } catch (x) {}
          providersChanged();
          say("Key forgotten."); drawProviders();
        });
    } else if (t.closest("[data-pdrop]")) {
      const id = t.closest("tr").dataset.model;
      provSave(name, {models: ids.filter(x => x !== id)});
    } else if (t.closest("[data-pmove]")) {
      const id = t.closest("tr").dataset.model, by = +t.closest("[data-pmove]").dataset.pmove;
      const i = ids.indexOf(id), j = i + by;
      if (i < 0 || j < 0 || j >= ids.length) return;
      [ids[i], ids[j]] = [ids[j], ids[i]];
      provSave(name, {models: ids});
    } else if (t.closest("[data-padd]")) {
      const id = t.closest("[data-padd]").dataset.padd;
      if (!ids.includes(id)) provSave(name, {models: [...ids, id]});
    } else if (t.closest("[data-prefresh]")) {
      say("asking " + p.label + " for its models…");
      let d;
      try { d = await post("/api/providers/refresh", {name}); } catch (x) { d = {ok: false}; }
      if (d.ok) providersChanged();
      say(d.ok ? "Model list refreshed." : "Could not refresh: " + Object.values(d.errors || {}).join("; "), !d.ok);
      drawProviders();
    }
  });
  sec.addEventListener("change", e => {
    const block = e.target.closest("[data-prov]");
    if (!block) return;
    e.stopPropagation();
    const name = block.dataset.prov;
    if (e.target.matches("[data-pon]")) provSave(name, {enabled: e.target.checked});
    else if (e.target.matches("[data-pf]")) {
      const f = e.target.dataset.pf, v = e.target.value;
      provSave(name, {[f]: v || null});
    }
  });
  sec.addEventListener("input", e => {
    if (!e.target.closest("[data-prov]")) return;
    // Saved on their own, not with the form: no "unsaved" mark.
    e.stopPropagation();
    if (!e.target.matches("[data-pfind]")) return;
    const block = e.target.closest("[data-prov]");
    clearTimeout(provFindTimer);
    provFindTimer = setTimeout(() => provFind(block, block.dataset.prov, e.target.value), 250);
  });
}

// -- Dictation: the worker and the models ---------------------------------
// `voice status` (`GET /api/voice/status`, with what the worker would run on)
// and `voice fetch` as a job; the models are the saved settings' ones.
function voiceFilesHtml(){
  return `<div class="f" data-find="model files download worker whisper check"><label>Model files</label><div class="ctl">` +
    `<div id="vfst"><span class="help">Not checked yet.</span></div>` +
    `<label class="chk"><input type=checkbox id="vfcpu" checked> Also the CPU fallback model</label>` +
    `<span><button type=button class="small" id="vfcheck">Check</button> ` +
    `<button type=button class="small" id="vfget">Download what is missing</button></span>` +
    `<pre class="rlog" id="vflog" hidden></pre>` +
    `<span class="help">The worker comes from Imperatorium's release and each model from whisper.cpp's ` +
    `repository on Hugging Face, every file checked against its SHA-256. The models are the saved ones: ` +
    `save a change of model first.</span></div></div>`;
}
const mb = n => n ? Math.round(n / 1048576) + " MB" : "";
function voiceRows(d){
  if (!d || !d.ok) return `<span class="help">${esc((d && d.error) || "not answered")}</span>`;
  return `<ul class="rrows">` +
    `<li class="${d.worker_ok ? "ok" : "miss"}"><b>${d.worker_ok ? "ok" : "missing"}</b> worker: ${esc(d.worker)}${
      d.devices ? ` <span class="help">(${esc(d.devices)})</span>` : ""}</li>` +
    (d.vulkan_missing ? `<li class="miss"><b>missing</b> ${esc(d.vulkan_note)}</li>` : "") +
    (d.models || []).map(m => `<li class="${m.ok ? "ok" : "miss"}"><b>${m.ok ? "ok" : "missing"}</b> ${esc(m.file)}${
      m.ok ? "" : m.known ? ` <span class="help">${mb(m.bytes)}</span>` : ` <span class="help">not one this version can download</span>`}</li>`).join("") +
    `</ul><span class="help">in ${esc(d.models_dir)}</span>`;
}
async function drawVoiceFiles(devices){
  const box = document.getElementById("vfst");
  if (!box) return;
  let d;
  try { d = await get("/api/voice/status" + (devices ? "?devices=1" : "")); } catch (e) { d = {error: "dispatcher not answering"}; }
  box.innerHTML = voiceRows(d);
}
function wireVoiceFiles(){
  const check = document.getElementById("vfcheck"), getb = document.getElementById("vfget");
  if (!check) return;
  check.onclick = async () => { check.disabled = true; await drawVoiceFiles(true); check.disabled = false; };
  const after = j => {
    getb.disabled = false;
    say(j.code === 0 ? "Dictation's files are there." : "Some files could not be downloaded: the lines above say why.", j.code !== 0);
    drawVoiceFiles(false);
  };
  getb.onclick = async () => {
    getb.disabled = true;
    let d;
    try { d = await post("/api/voice/fetch", {cpu: document.getElementById("vfcpu").checked}); } catch (e) { d = {error: "dispatcher not answering"}; }
    if (!d.ok) { say(d.error || "not started", true); getb.disabled = false; return; }
    say("Downloading - a large model takes a few minutes.");
    followJob("voice-fetch", document.getElementById("vflog"), after);
  };
  // A download started before this page was drawn.
  get("/api/job?kind=voice-fetch").then(j => {
    if (j && j.running) { getb.disabled = true; followJob("voice-fetch", document.getElementById("vflog"), after); }
  }).catch(() => {});
}

// -- Event log ----------------------------------------------------------------
// The newest hundred events (`GET /api/events`, newest first), as
// `imperatorium events` prints them: when, what kind, and about what.
function eventsHtml(){
  return `<div class="f" data-find="event log events history"><label for="evq">Events</label><div class="ctl">` +
    `<span><input type=search id="evq" spellcheck=false placeholder="Filter by kind or text"> ` +
    `<button type=button class="small inl" id="evrefresh">Refresh</button></span>` +
    `<div id="evlist"><span class="help">…</span></div>` +
    `<span class="help">The newest hundred: prompts sent, sessions started and closed, worktrees made, ` +
    `and the rest of what the dispatcher did.</span></div></div>`;
}
// Pure: one event as a row's three cells.
function eventCells(e, now){
  const at = new Date((e.at || 0) * 1000), day = new Date(now);
  const sameDay = at.toDateString() === day.toDateString();
  const when = (sameDay ? "" : at.toLocaleDateString() + " ") + at.toLocaleTimeString();
  const text = e.summary || e.project || e.cwd || "";
  return [when, e.kind || "", String(text)];
}
let eventsGot = [];
function drawEventRows(){
  const box = document.getElementById("evlist");
  if (!box) return;
  const q = (document.getElementById("evq").value || "").trim().toLowerCase();
  const now = Date.now();
  const rows = eventsGot.map(e => [e, eventCells(e, now)])
    .filter(([e, c]) => !q || c.join(" ").toLowerCase().includes(q));
  box.innerHTML = !eventsGot.length ? `<span class="help">No events yet.</span>`
    : !rows.length ? `<span class="help">None matches.</span>`
    : `<table class="keys ev"><tr><th>When</th><th>Kind</th><th>About</th></tr>` + rows.map(([e, c]) =>
      `<tr title="${esc(JSON.stringify(e))}"><td>${esc(c[0])}</td><td>${esc(c[1])}</td><td>${esc(c[2])}</td></tr>`).join("") + `</table>`;
}
async function drawEvents(){
  try { eventsGot = (await get("/api/events")).events || []; } catch (e) { eventsGot = []; }
  drawEventRows();
}
function wireEvents(){
  const r = document.getElementById("evrefresh");
  if (!r) return;
  r.onclick = drawEvents;
  document.getElementById("evq").oninput = drawEventRows;
}
// Read when their category is first opened, not with the whole form.
const onShow = {service: drawService, events: drawEvents, voice: () => drawVoiceFiles(false), providers: drawProviders,
  remote: findContainers};
const shownOnce = new Set();
function changes(){
  const out = {};
  for (const f of form.fields) {
    if (f.locked) continue;
    const v = read(f);
    if ((f.type === "bool" ? v : String(v)) !== original[f.key]) out[f.key] = wire(f, v);
  }
  return out;
}
function mark(){
  const ch = changes();
  for (const el of document.querySelectorAll("#set .f[data-key]")) el.classList.toggle("dirty", el.dataset.key in ch);
  const n = Object.keys(ch).length;
  markCats();
  $("#save").disabled = $("#revert").disabled = !n;
  if (n) say(n + " unsaved change" + (n === 1 ? "" : "s"));
}
function say(text, bad){ $("#msg").textContent = text; $("#msg").classList.toggle("bad", !!bad); }

async function load(){
  try {
    const d = await get("/api/settings");
    if (!d.ok) { say(d.error || "settings unavailable", true); return; }
    draw(d); say("");
  } catch (e) { say("dispatcher not answering", true); }
}
// Pure: the fields whose value now differs from `sent` ({key: value} each):
// what was typed while a save was in flight.
const typedSince = (sent, now) => {
  const out = {};
  for (const k in now) if (String(now[k]) !== String(sent[k])) out[k] = now[k];
  return out;
};
const readAll = () => Object.fromEntries(form.fields.filter(f => !f.locked).map(f => [f.key, read(f)]));
let saving = false;
// One save at a time: Ctrl+S while one is in flight would send the same
// changes twice.
async function save(){
  if (saving) return;
  saving = true;
  try { await saveNow(); } finally { saving = false; }
}
async function saveNow(){
  const ch = changes();
  if (!Object.keys(ch).length) return;
  const sent = readAll();
  $("#save").disabled = true; say("saving…");
  let d;
  try {
    d = await post("/api/settings", {changes: ch});
  } catch (e) { say("dispatcher not answering", true); $("#save").disabled = false; return; }
  for (const el of document.querySelectorAll("#set .f")) {
    el.classList.remove("bad");
    const e = el.querySelector(".err"); if (e) { e.hidden = true; e.textContent = ""; }
  }
  if (!d.ok) {
    for (const [k, m] of Object.entries(d.errors || {})) {
      const el = document.querySelector(`#set .f[data-key="${CSS.escape(k)}"]`);
      if (el) { el.classList.add("bad"); const e = el.querySelector(".err"); e.hidden = false; e.textContent = m; }
    }
    markCats();
    // A refused value in another category: show that one.
    const first = document.querySelector("#pane .f.bad");
    const in_ = first && first.closest("section[data-cat]");
    if (in_ && in_.dataset.cat !== cat && !$("#find").value) showCat(in_.dataset.cat);
    say(d.error || "not saved", true); $("#save").disabled = false; return;
  }
  // What was typed while the save was away stays typed: the redraw below
  // shows the saved values, and those fields are put back after it.
  const late = typedSince(sent, readAll());
  draw(d);
  for (const f of form.fields) {
    if (!(f.key in late)) continue;
    const el = document.getElementById("f-" + f.key.replace(/\W/g, "_"));
    if (!el) continue;
    if (f.type === "bool") el.checked = late[f.key]; else el.value = late[f.key];
  }
  if (Object.keys(late).length) mark();
  say("Saved." + ((d.restart || []).length ? " Some changes need a restart (see the top)." : " Applied."));
}
// A new dispatcher holds a new window token, so saving from the old page
// would be refused. Reload when nothing is unsaved; otherwise say so.
const onNewDispatcher = () => {
  if (form && Object.keys(changes()).length) say("The dispatcher restarted - copy your changes, then reload this page.", true);
  else location.reload();
};
whileVisible(5000, () => checkBoot(onNewDispatcher));
$("#save").onclick = save;
$("#revert").onclick = () => { draw(form); say("changes discarded"); };
addEventListener("keydown", e => { if ((e.ctrlKey || e.metaKey) && e.key === "s") { e.preventDefault(); save(); } });
addEventListener("beforeunload", e => { if (form && Object.keys(changes()).length) { e.preventDefault(); e.returnValue = ""; } });
load();
