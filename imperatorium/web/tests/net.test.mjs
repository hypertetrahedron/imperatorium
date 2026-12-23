// The window and the network: request timeouts, the stream watchdog, polling and remote machines.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SHARED, SCRIPT, between, evalJson, evalJsLater, cat, assertIn, CSS, runFns as run, j, assertNotIn,
  renderShell, SETTINGS_SCRIPT, ESC,
} from "./load.mjs";

describe("RequestTimeouts", () => {
  const TIMED = between(SHARED, "const GET_MS =", "\n\n// Which dispatcher served this page.");

  // A fetch that answers only by being aborted, and a minimal AbortController.
  const STUB = cat(
    "class AbortController { constructor(){ const s = this.signal = {aborted: false, fns: []};",
    " s.addEventListener = (k, f) => s.fns.push(f); } abort(){ this.signal.aborted = true; this.signal.fns.forEach(f => f()); } }\n",
    "let calls = [];\n",
    // Every timeout fires at once, so nothing waits in real time.
    "const setTimeout = f => { Promise.resolve().then(f); return 1; }; const clearTimeout = () => {};\n",
    "const fetch = (url, opts) => { calls.push([url, !!opts.signal]); return new Promise((res, rej) => opts.signal.addEventListener('abort', () => rej(new Error('aborted')))); };\n");

  it("a GET that never answers gives up, marked as the dispatcher not answering", async () => {
    const got = await evalJsLater(cat(STUB, TIMED, "\nconst document = {querySelector: () => null};\n",
      "get('/api/sessions', 30).then(() => process.stdout.write('answered'),",
      " e => process.stdout.write(JSON.stringify({msg: e.message, down: !!e.down, calls})));"));
    assert.deepEqual(JSON.parse(got), {msg: "the dispatcher did not answer", down: true, calls: [["/api/sessions", true]]});
  });

  it("so does a POST, and Ask waits longer than the rest", async () => {
    const got = await evalJsLater(cat(STUB, TIMED, "\nconst document = {querySelector: () => null};\n",
      "post('/api/dispatch', {}, undefined, 30).catch(e => process.stdout.write(String(e.down)));"));
    assert.equal(got, "true");
    assertIn("const GET_MS = 15000, POST_MS = 60000;", SHARED);
    assertIn('post("/api/ask", {question: q}, undefined, 200000)', SCRIPT, "Ask may take up to 180 s");
  });

  it("a send that fails frees Send, and says so", () => {
    assertIn("} catch (e) { r = {ok: false, error: \"the dispatcher did not answer\"}; }\n  busy = false;", SCRIPT);
  });
});

describe("StreamWatchdog", () => {
  it("gives up on a stream not heard from for three pings", () => {
    const got = evalJson(cat(between(SCRIPT, "const STREAM_QUIET =", "\nfunction openStream("),
      between(SCRIPT, "// Pure: whether a stream last heard from", "\nfunction watchStream("),
      "\nprocess.stdout.write(JSON.stringify([streamStale(true, 0, 44000), streamStale(true, 0, 46000), streamStale(false, 0, 99999)]));"));
    assert.deepEqual(got, [false, true, false]);
  });

  it("hears the dispatcher's ping, and is checked every tick", () => {
    assertIn('es.addEventListener("ping", heard);', SCRIPT);
    assertIn("async function tick(){\n  watchStream();", SCRIPT);
    assertIn("if (e && e.down) noteDown(true);", SCRIPT, "says when the dispatcher is not answering");
  });
});

describe("Polling", () => {
  it("the task list is asked for every tick only while something runs", () => {
    const due = (s, same, shown, tick) => run(["procsDue"], `procsDue(${j(s)}, ${j(same)}, ${j(shown)}, ${j(tick)})`);
    assert.equal(due({tasks: {}}, false, 0, 1), true);          // a session just opened
    assert.equal(due({tasks: {}}, true, 0, 1), false);          // nothing running: skipped
    assert.equal(due({tasks: {}}, true, 0, 4), true);           // but every 4th tick
    assert.equal(due({tasks: {shells: 1}}, true, 0, 1), true);  // a shell running
    assert.equal(due({status: "busy"}, true, 0, 1), true);
    assert.equal(due({tasks: {}}, true, 2, 1), true);           // tasks still shown
  });
});

describe("RemotesAndContainers", () => {
  // Settings > Remotes and Containers (Remote machines until 2026-12-18).
  const body = () => between(SETTINGS_SCRIPT, "// Pure: how an entry is reached", "function hostState(");
  const runSettings = (code) => evalJson(cat(ESC, "\n", body(), "\n", code));

  it("lists each host with a Test button, and the add form even with none", () => {
    const [some, none] = runSettings(cat(
      "process.stdout.write(JSON.stringify([",
      " hostsHtml([{name: 'me@pi', label: 'pi', tunnel: true}]),",
      " hostsHtml([])]));"));
    assertIn('data-test="me@pi"', some);
    assertIn('data-res="me@pi"', some);
    assertIn('id="rrefresh"', some);
    assertIn('id="radd-host"', some);
    assertIn("Nothing added yet", none);
    assertIn('id="rctr-list"', none);
    assertIn('id="rctr-find"', none);
    assertIn('id="radd-go"', none);
    assertIn('id="radd-test"', none);
    assertNotIn('id="rrefresh"', none);
  });

  it("a test says what is there and what is missing, escaped", () => {
    const [good, missing, down] = runSettings(cat(
      "process.stdout.write(JSON.stringify([",
      " testHtml({ok: true, reachable: true, rows: [{mark: 'ok', what: 'ssh', detail: 'key login works'}]}),",
      " testHtml({ok: false, reachable: true, configured: false, rows: [",
      "   {mark: '--', what: 'binary', detail: 'not there yet'},",
      "   {mark: 'MISSING', what: 'hooks', detail: '<b>not installed</b>'}]}),",
      " testHtml({ok: false, reachable: false, hint: 'set up key login', rows: [",
      "   {mark: 'MISSING', what: 'ssh', detail: 'Permission denied (publickey)'}]})]));"));
    assertIn("Everything it needs is there", good);
    assertIn('<li class="ok"><b>ok</b> ssh: key login works</li>', good);
    assertIn("something is missing", missing);
    assertIn('<li class="na"><b>not yet</b> binary', missing);
    assertIn("&lt;b&gt;not installed&lt;/b&gt;", missing);
    assertIn("Add sets up what it can", missing);
    assertIn("Cannot log in", down);
    assertIn("set up key login", down);
    assertNotIn("Add sets up", down);
  });

  it("a refused login offers key setup, and the command to run comes escaped", () => {
    const [locked, down, made, had, failed] = runSettings(cat(
      "process.stdout.write(JSON.stringify([",
      " testHtml({ok: false, reachable: false, auth: true, host: 'me@pi', rows: [{mark: 'MISSING', what: 'ssh', detail: 'Permission denied'}]}),",
      " testHtml({ok: false, reachable: false, auth: false, host: 'me@pi', rows: [{mark: 'MISSING', what: 'ssh', detail: 'timed out'}]}),",
      " keyHtml({ok: true, made: true, key: 'C:/u/.ssh/id_ed25519.pub', command: 'type \"k\" | ssh me@pi \"cat >> x\"'}, 'me@pi'),",
      " keyHtml({ok: true, made: false, key: 'k', command: 'c'}, 'me@pi'),",
      " keyHtml({ok: false, error: 'ssh-keygen failed'}, 'me@pi')]));"));
    assertIn('data-keyfor="me@pi"', locked);
    assertNotIn("data-keyfor", down);
    assertIn("Made a key for this computer", made);
    assertIn("me@pi&#39;s password", made.replace(/'/g, "&#39;"));
    assertIn('<pre class="rcmd">type &quot;k&quot; | ssh me@pi &quot;cat &gt;&gt; x&quot;</pre>', made);
    assertIn("data-copy", made);
    assertNotIn("Made a key", had);
    assertIn("ssh-keygen failed", failed);
  });

  it("each entry says how it is reached: SSH, or a container and where it runs", () => {
    const got = runSettings(cat(
      "process.stdout.write(JSON.stringify([",
      " routeText({name: 'pi', ssh: 'pi'}), routeText({name: 'pi', ssh: 'me@pi'}),",
      " routeText({name: 'app', ssh: 'devbox', container: 'focused_hopper', user: 'vscode'}),",
      " routeText({name: 'db', ssh: null, container: 'redis'}),",
      " hostsHtml([{name: 'app', label: null, ssh: 'devbox', container: 'c<1>', user: null, tunnel: true}])]));"));
    assert.deepEqual(got.slice(0, 4), ["SSH", "SSH me@pi", "container focused_hopper on devbox as vscode", "container redis on this computer"]);
    assertIn("app · container c&lt;1&gt; on devbox · tunnel", got[4]);
  });

  it("lists the containers found per place, set up or with a form to set them up", () => {
    const d = {ok: true, places: [
      {ssh: null, label: "this computer", ok: false, error: "docker is not installed on this computer, or not on PATH"},
      {ssh: "devbox", label: "Dev box", ok: true, containers: [
        {name: "focused_hopper", image: "mcr/base", folder: "/src/app", networks: "bridge", remote_user: "vscode", suggest: "app"},
        {name: "redis", image: "redis", folder: "", networks: "host", remote_user: null, configured: "cache"},
        {name: "x\"><b>", image: "i", folder: "", networks: "bridge", remote_user: null, suggest: "x"}]},
      {ssh: "pi", label: "pi", ok: true, containers: []}]};
    const html = runSettings(`process.stdout.write(JSON.stringify(containersHtml(${JSON.stringify(d)})));`);
    assertIn("<b>this computer</b> <span class=\"help\">docker is not installed", html);
    assertIn("<b>Dev box</b>", html);
    assertIn('data-container="focused_hopper" data-ssh="devbox"', html);
    assertIn('class="c-name" spellcheck=false autocomplete=off value="app"', html);
    assertIn('class="c-user" spellcheck=false autocomplete=off value="vscode"', html);
    assertIn("runs this dev container&#39;s terminals".replace("&#39;", "'"), html.replace(/&#39;/g, "'"));
    assertIn("set up as cache", html);
    assertIn("host networking", html);
    assertNotIn('data-csetup="1"', html.split("set up as cache")[0].split("redis")[1] || "");
    assertNotIn('"><b>', html.replace(/<b>(this computer|Dev box|pi)<\/b>/g, ""));
    assertIn("<b>pi</b> <span class=\"help\">no containers running", html);
    assertIn('data-ctest="0"', html);
    assertIn('data-cadd="2"', html);
    assertNotIn('data-csetup="1"', html);
    const failed = runSettings("process.stdout.write(JSON.stringify(containersHtml({error: 'dispatcher not answering'})));");
    assertIn("dispatcher not answering", failed);
  });

  it("a container test shows its warnings, and an unreachable one says so", () => {
    const [warned, down] = runSettings(cat(
      "process.stdout.write(JSON.stringify([",
      " testHtml({ok: true, warn: true, reachable: true, rows: [{mark: 'ok', what: 'container', detail: 'c is running'},",
      "   {mark: 'WARN', what: 'user', detail: 'set the user to vscode'}]}),",
      " testHtml({ok: false, reachable: false, container: {name: 'c'}, rows: [{mark: 'MISSING', what: 'container', detail: 'c is exited'}],",
      "   hint: 'start it'})]));"));
    assertIn("look at the rows marked check", warned);
    assertIn('<li class="warn"><b>check</b> user: set the user to vscode</li>', warned);
    assertIn('rhead miss', warned);
    assertIn("Cannot reach the container", down);
    assertIn("start it", down);
    assertNotIn("data-keyfor", down);
  });

  it("the add form offers to install Claude Code, off by default", () => {
    const html = runSettings("process.stdout.write(JSON.stringify(hostsHtml([])));");
    assertIn('<input type=checkbox id="radd-claude">', html);
  });

  // And in the window: a machine that does not answer.
  it("a session whose machine stops answering says so, with Retry now", () => {
    const [state, html] = run(["unreachableHtml"], cat(
      "[stateOf({unreachable: true, status: 'idle'}),",
      " unreachableHtml({host: 'gpu1', unreachable_error: 'ssh: connect refused', next_try: 1090}, 1000)]"));
    assert.deepEqual(state, ["d-done", "not answering"]);
    assertIn("gpu1 is not answering", html);
    assertIn("next try in", html);
    assertIn("data-retry", html);
    assertIn('title="ssh: connect refused"', html);
  });

  it("the Host Line names each machine that is not answering", () => {
    const status = {gpu1: {fails: 2, error: "refused", polled_at: 900, next_attempt: 1020}, pi: {fails: 0}};
    const html = run(["age", "hostLineHtml"], `hostLineHtml({status: ${j(status)}}, 1000)`);
    assertIn("<b>gpu1</b> is not answering", html);
    assertNotIn("<b>pi</b>", html);
    assertIn("data-retry", html);
    assert.equal(run(["age", "hostLineHtml"], `hostLineHtml({status: {pi: {fails: 0}}}, 1000)`), "");
    assertIn("id=hostline", renderShell());
  });

  it("the Host Line names a host whose tunnel does not reach here (2026-12-09)", () => {
    const d = {status: {pi: {fails: 0}}, hosts: [
      {name: "pi", label: "raspberrypi", tunnel_status: {up: false, error: "127.0.0.1:8792 on pi takes connections but never answers"}},
      {name: "gpu1", tunnel_status: {up: true, error: null}}]};
    const html = run(["age", "hostLineHtml"], `hostLineHtml(${j(d)}, 1000)`);
    assertIn("<b>raspberrypi</b>: its sessions cannot reach this machine", html);
    assertIn("never answers", html);
    assertNotIn("gpu1", html);
    // Still checking (no error yet): nothing said.
    d.hosts[0].tunnel_status = {up: false, error: null, checking: true};
    assert.equal(run(["age", "hostLineHtml"], `hostLineHtml(${j(d)}, 1000)`), "");
  });

  it("every remote tile names its machine, and the list groups by machine", () => {
    assertIn('s.host && prefs.group !== "host" ? hb("", "on " + s.host, s.host) : ""', SCRIPT);
    // 2026-12-13: beside the name, not inside its ellipsis; only a long
    // badge may shorten.
    assertIn('const hb = (cls, tip, text) => `<span class="hb${cls}${text.length > 5 ? " cut" : ""}" title="${esc(tip)}">${esc(text)}</span>`;', SCRIPT);
    assertIn(".s .hb.cut{flex:0 4 auto;min-width:4em}", CSS);
    assertNotIn(".s .n .hb", CSS);
    assertIn('if (prefs.group === "host") return s.host || HERE_GROUP;', SCRIPT);
    assertIn("<option value=host>by machine</option>", renderShell());
  });
});
