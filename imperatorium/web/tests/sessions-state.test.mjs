// What a session's tile says about it: unread, reviewed, the fleet view and the PR badge.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  SHARED, SCRIPT, between, evalJson, cat, assertIn, CSS, ESC, assertNotIn, renderShell, evalJs, j,
  assertLess,
} from "./load.mjs";

const PR_BADGE = between(SCRIPT, "function prBadge(", "// Marks a session hosted");

const PR = { number: 1, url: "https://github.com/o/r/pull/1", title: "Interviews",
             state: "open", draft: false, review: "approved", checks: "passing" };

describe("Unread", () => {
  /** The helpers after "what changed since you last looked", with `expr` JSON-written. */
  const glanceJs = (expr) => {
    const body = between(SCRIPT, "// -- what changed since you last looked", "let ticks = 0;");

    return evalJson(cat(
      SHARED,
      " let selected = null;\n", body,
      "\nprocess.stdout.write(JSON.stringify(", expr, "));"));
  };

  /** A session that finished a turn while you looked elsewhere is "new". */
  it("first sight is seen and a later finish is new", () => {
    const got = glanceJs(cat(
      "(() => { const a = {id: 'a', status: 'idle', status_changed_at: 100},",
      " b = {id: 'b', status: 'busy', status_changed_at: 90};",
      " seenAt = updateSeen({}, [a, b], null, 200); const first = [isUnread(a), isUnread(b)];",
      " b.status = 'idle'; b.status_changed_at = 150; seenAt = updateSeen(seenAt, [a, b], null, 210);",
      " const later = [isUnread(a), isUnread(b)];",
      " selected = 'b'; const whileOpen = isUnread(b);",
      " seenAt = updateSeen(seenAt, [a, b], 'b', 220); selected = 'a';",
      " return [first, later, whileOpen, isUnread(b)]; })()"));
    assert.deepEqual(got, [[false, false], [false, true], false, false]);
  });

  it("a status change with no new turn is not new (idle compaction, 2026-11-23)", () => {
    // Read after its Stop at 100; at 300 Claude Code compacted it while idle:
    // busy and back, the status time moved, no Stop.
    const got = glanceJs(cat(
      "(() => { const a = {id: 'a', status: 'idle', status_changed_at: 101, last_stop_at: 100};",
      " seenAt = updateSeen({}, [a], 'a', 200); selected = null;",
      " a.status_changed_at = 300; const compacted = isUnread(a);",
      " a.last_stop_at = 400; a.status_changed_at = 401; const turned = isUnread(a);",
      " const b = {id: 'b', status: 'idle', status_changed_at: 500}; seenAt.b = 200;",
      " return [compacted, turned, isUnread(b)]; })()"));
    // A real turn is new; with no Stop heard the status time still counts.
    assert.deepEqual(got, [false, true, true]);
  });

  it("a retired job still waiting on you says resume to answer (2026-11-23)", () => {
    // ready-when-you-are: background, no process, Claude Code says blocked.
    const job = "{kind: 'background', state: 'blocked', resumable: true, attention: true," +
      " attention_kind: 'notification', attention_reason: 'waiting for you'}";
    const got = glanceJs(cat("[stateOf(", job, "),",
      " stateOf(Object.assign(", job, ", {resumable: false})),",
      " stateOf(Object.assign(", job, ", {attention_kind: 'failure', attention_reason: 'login required'})),",
      " stateOf(Object.assign(", job, ", {attention_kind: 'complete'}))]"));
    assert.deepEqual(got, [["d-attn", "resume to answer"], ["d-attn", "waiting for you"],
      ["d-fail", "login required"], ["d-comp", "complete"]]);
  });

  it("gone sessions drop out but an empty list changes nothing", () => {
    const got = glanceJs(cat(
      "[updateSeen({a: 5, b: 6}, [{id: 'a', status: 'busy'}], null, 9),",
      " updateSeen({a: 5}, [], null, 9)]"));
    assert.deepEqual(got, [{ a: 5 }, { a: 5 }]);
  });

  it("tiles and nodes show it", () => {
    for (const needle of ['class="badge new"', "isUnread(s)", "kids.filter(isUnread)"]) {
      assertIn(needle, SCRIPT);
    }
  });
});

describe("FleetView", () => {
  const FLEET = between(SCRIPT, "function sessionByKey(", "async function loadFleet(");

  const STUBS = cat(ESC, "\nconst attr = s => esc(s).replace(/\"/g, \"&quot;\");\n",
    "const pkey = s => s.key || s.sessionId, key = s => s.sessionId, nameOf = s => s.display_name || s.name;\n",
    "const age = t => t ? '3m' : '';\n",
    "const SPEAKER = {you: 'you'};\n",
    "let sessions = [{key: 'k1', sessionId: 'k1', name: 'gem-trip-4', project: 'gem-trip'}];\n",
    "let fleetBook = null, fleetFired = null, deskNotify = false, view = 'fleet';\n",
    "const WATCH_NUM = {waiting: ['minutes', '10'], spend: ['dollars', '5']};\n");

  it("is the first row of the session list, not a pop-up in the menu", () => {
    const html = renderShell();
    assertIn("<div id=fleetrow role=button tabindex=0 ", html);
    assert.ok(html.indexOf("id=fleetrow") < html.indexOf("<div id=sessions>"), "above the sessions");
    assertNotIn("data-view=fleet", html);
    assertNotIn("id=fleetbox", html);
    assertNotIn('fleet: "#fleetbox"', SCRIPT);
    assertIn('$("#fleetrow").onclick = openFleetView;', SCRIPT);
    assertIn("#fleetrow.on,.conrow.on{", CSS);
  });

  it("shows where the chat goes: watches folded at the top, then what waits, then Ask", () => {
    const html = renderShell();
    const v = html.slice(html.indexOf("<div id=fleetview hidden>"));
    for (const id of ["flwfold", "flwatch", "wtarget", "wkind", "wnum", "wadd", "flprop", "flfired", "flchat"])
      assertIn("id=" + id, v);
    assert.ok(v.indexOf("<details id=flwfold>") < v.indexOf("id=flprop"), "watches first, collapsible");
    assert.ok(v.indexOf("id=flprop") < v.indexOf("id=flchat"));
    assert.ok(html.indexOf("<div id=sessionpane>") < html.indexOf("<div id=fleetview hidden>"));
    assertNotIn("id=askq", html);
  });

  it("asks with the normal prompt box", () => {
    assertIn('if (view === "fleet"){ if (mode !== "background") askFleet(); return; }', SCRIPT);
    assertIn('const q = $("#prompt").value.trim();\n  if (!q || fleetAsking) return;', SCRIPT);
    assertIn('post("/api/ask", {question: q}, undefined, 200000)', SCRIPT);
    assertIn('const k = view === "fleet" ? "fleet" : view === "constellation" ? (conReading ? null : "con:" + conPick) : selected;', SCRIPT,
      "Fleet keeps its own draft, and each constellation its own");
    assertIn("#app.fleet #queue,", CSS, "Queue and Background do not apply");
  });

  it("leaves Fleet for a session through select()", () => {
    assertIn("  closeTask();\n  select(s.dataset.k);\n});", SCRIPT);
    assertIn('if (v === "fleet") openFleetView(); else leaveFleet();', SCRIPT);
  });

  it("says on its row what waits for you and how many watches are on", () => {
    const got = evalJson(cat(STUBS, FLEET, "\nprocess.stdout.write(JSON.stringify([fleetRowText(null),",
      "fleetRowText({proposed: 2, watches: [{status: 'active'}, {status: 'paused'}, {status: 'proposed'}]}),",
      "fleetRowText({proposed: 0, watches: [{status: 'active'}, {status: 'active'}]})]));"));
    assert.deepEqual(got[0], {sum: "", sub: "ask about every session", attn: false});
    assert.deepEqual(got[1], {sum: "2 to confirm", sub: "1 watch on", attn: true});
    assert.deepEqual(got[2], {sum: "", sub: "2 watches on", attn: false});
  });

  it("shows an Ask exchange as two chat turns", () => {
    const got = evalJson(cat(STUBS, FLEET, "\nprocess.stdout.write(JSON.stringify([askTurnHtml({q: '<who>?', html: ''}), askTurnHtml({q: 'x', html: '<b>ok</b>'})]));"));
    assertIn('<div class="turn you-turn"><div class="who you">you</div><div class=txt>&lt;who&gt;?</div></div>', got[0]);
    assertIn("asking - a model reads a snapshot", got[0]);
    assertIn('<div class="who claude">Ask</div><b>ok</b>', got[1]);
  });

  it("turns Ask's [[session:KEY]] into links that open the session", () => {
    const got = evalJson(cat(STUBS, FLEET,
      "\nprocess.stdout.write(JSON.stringify([citeHtml('see [[session:k1]] and [[session:zzzzzzzzzz]]'), citeHtml('[[session:gem-trip-4]]')]));"));
    assert.equal(got[0], 'see <a href="#" class=cite data-cite="k1">gem-trip-4</a> and zzzzzzzzzz', "an unknown one is plain text, whole");
    assert.equal(got[1], '<a href="#" class=cite data-cite="k1">gem-trip-4</a>', "cited by name, it still opens the session");
  });

  it("shows a proposal with its prompt, its source, and Confirm / Decline", () => {
    const got = evalJson(cat(STUBS, FLEET,
      "\nprocess.stdout.write(JSON.stringify([",
      "proposalHtml({id: 'a1', text: 'queue a prompt for gem-trip-4', prompt: '<b>commit</b>', source: 'session 1234 (MCP)', reason: 'tests pass'}, 'action'),",
      "proposalHtml({id: 'w1', text: 'when gem-trip-4 finishes its work', source: 'ask'}, 'watch')]));"));
    assertIn('data-fl="action:confirm:a1">Run it', got[0]);
    assertIn('data-fl="action:decline:a1">Decline', got[0]);
    assertIn("&lt;b&gt;commit&lt;/b&gt;", got[0], "the prompt is shown, escaped");
    assertIn("proposed by session 1234 (MCP)", got[0]);
    assertIn("tests pass", got[0]);
    assertIn('data-fl="watch:confirm:w1">Watch', got[1]);
    assertIn('data-fl="watch:remove:w1">Decline', got[1], "declining a proposed watch removes it");
  });

  it("offers every session, every project, or one of each as a watch's target", () => {
    const got = evalJson(cat(STUBS, FLEET, "\nprocess.stdout.write(JSON.stringify(fleetTargets()));"));
    assertIn('<option value="">every session</option>', got);
    assertIn('<option value="p:gem-trip">project gem-trip</option>', got);
    assertIn('<option value="s:k1">gem-trip-4</option>', got);
  });

  it("is polled with the tick", () => {
    assertIn("if (ticks % 2 === 1) loadFleet();", SCRIPT);
  });
});

describe("EndedPrBadge", () => {
  const badge = (pr) => evalJs(cat(ESC, "\n", PR_BADGE,
    "\nprocess.stdout.write(prBadge(", j(pr), "));"));

  it("an open PR keeps its checks mark and review in the tip", () => {
    const html = badge(PR);
    assertIn("#1 ✓</span>", html);
    assertIn("review: approved · checks: passing", html);
    assertNotIn("ended", html);
  });

  it("a merged PR is dimmed, without a checks mark, and says later commits are in no PR", () => {
    const html = badge({ ...PR, state: "merged" });
    assertIn('class="badge pr merged ended"', html);
    assertIn(">#1 merged</span>", html);
    assertIn("merged - anything committed to this branch since is in no PR", html);
    assertNotIn("checks:", html);
    assertIn(".badge.pr.ended{opacity:.6}", CSS);
  });

  it("a closed PR likewise", () => {
    const html = badge({ ...PR, state: "closed", checks: "failing" });
    assertIn('class="badge pr ended"', html);
    assertIn(">#1 closed</span>", html);
    assertNotIn("✗", html);
  });
});

describe("PrBadgeInHeader", () => {
  const sub = (s, branch) => evalJs(cat(ESC, "\n", PR_BADGE, "\n",
    between(SCRIPT, "const WT_ICON", "\n"), "\n",
    between(SCRIPT, "function headSub(", "function drawHead("),
    "\nprocess.stdout.write(headSub(", j(s), ", ", j(branch), "));"));

  it("follows the branch in the Session Subtitle, ahead of the worktree tag", () => {
    const html = sub({ cwd: "C:\\w\\proj", pr: PR }, "userloop-interviewing");
    assertIn('class="badge pr passing" data-url="https://github.com/o/r/pull/1"', html);
    assertLess(html.indexOf("hbr"), html.indexOf("badge pr"));
    assertLess(html.indexOf("badge pr"), html.indexOf("main checkout"));
  });

  it("no PR, no badge", () => {
    assertNotIn("badge pr", sub({ cwd: "C:\\w\\proj" }, "main"));
  });

  it("is gone from the open tile's Meta Line; a failing one still flags a closed tile", () => {
    const tile = between(SCRIPT, "function tile(", "\n}\n");
    assertNotIn("prBadge", tile);
    assertIn('if (!open && s.pr && s.pr.checks === "failing" && s.pr.state === "open") out.push(prBadge(s.pr));', SCRIPT);
  });

  it("opens the PR from the header", () => {
    assertIn('$("#sub").addEventListener("click"', SCRIPT);
    assertIn(".badge.pr[data-url]{cursor:pointer}", CSS);
  });
});

describe("ReviewedTests", () => {
  /** The window's reviewed logic, with the page around it stubbed: `steps` is
   * run against it, `wait(ms)` moves the clock and fires the timers due; the
   * session ids posted to /api/reviewed, and "-id" for /api/unreviewed. */
  const reviewedRun = (steps) => {
    const sec = between(SCRIPT, "// -- reviewed --", "function showNewest");
    return evalJson(cat(`
let posted = [], now = 1e6, timers = [];
Date.now = () => now;
globalThis.setTimeout = (f, ms) => { timers.push({f, at: now + (ms || 0)}); return timers.length; };
globalThis.clearTimeout = () => {};
const wait = ms => {
  const end = now + ms;
  for (;;) {
    const due = timers.filter(t => t.at <= end).sort((a, b) => a.at - b.at)[0];
    if (!due) break;
    timers = timers.filter(t => t !== due);
    now = Math.max(now, due.at); due.f();
  }
  now = end;
};
let focused = true;
const document = {hidden: false, hasFocus: () => focused};
let view = "session", tab = "log", atEnd = true, pendingNow = [];
let row = {sessionId: "a", attention: true, attention_since: 1, status: "idle"};
const other = {sessionId: "b", attention: false, status: "idle"};
let sel = row;
const sessions = [row, other];
const current = () => sel, key = s => s.sessionId, $ = () => ({});
const logAtEnd = () => atEnd, drawSessions = () => {}, say = () => {}, titleFor = () => "", drawFavicon = () => {};
const post = (u, b) => { posted.push(u === "/api/unreviewed" ? "-" + b.session_id : b.session_id); return Promise.resolve({ok: false}); };
`, sec, "\nlogFresh = 'a';\n", steps, "\nprocess.stdout.write(JSON.stringify(posted));"));
  };

  /** Looking is enough (2026-11-30): a finished session's chat on screen,
   * read to the end, in the focused window, for REVIEW_MS. */
  it("shown to the end for a moment reviews, with no click or key", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1600);"), ["a"]);
    assertNotIn("touched", between(SCRIPT, "// -- reviewed --", "function showNewest"));
    assertNotIn("addEventListener(t, touched", SCRIPT);
  });

  it("not before the moment is up", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1000);"), []);
  });

  it("a quick pass over it does not review", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(500); sel = other; maybeReviewed(); wait(3000);"), []);
  });

  it("away from the end, a hidden window or one without the focus does not", () => {
    for (const c of ["atEnd = false", "document.hidden = true", "focused = false", "tab = 'changes'", "logFresh = null"]) {
      assert.deepEqual(reviewedRun(c + "; maybeReviewed(); wait(5000);"), [], c);
    }
  });

  it("leaving the end starts the moment again", () => {
    const steps = "maybeReviewed(); wait(1000); atEnd = false; maybeReviewed(); wait(1000); " +
                  "atEnd = true; maybeReviewed(); wait(1000);";
    assert.deepEqual(reviewedRun(steps), []);
    assert.deepEqual(reviewedRun(steps + " wait(600);"), ["a"]);
  });

  it("once per wait", () => {
    assert.deepEqual(reviewedRun("maybeReviewed(); wait(1600); maybeReviewed(); wait(1600);"), ["a"]);
  });

  it("work in progress is not reviewed", () => {
    // The dispatcher says (registry.in_progress, sent as `in_progress`);
    // the window adds only the permission card it is showing.
    for (const busy of ["row.in_progress = true", 'pendingNow = [{session_id: "a"}]']) {
      assert.deepEqual(reviewedRun(busy + "; maybeReviewed(); wait(5000);"), [], busy);
    }
    assertNotIn('["busy", "shell", "waiting"].includes', SCRIPT);
  });

  /** Not reviewed (2026-11-30): the session goes back, and stays back while
   * you are still on it; opening another lets it go. */
  it("marked not reviewed, it is held until another session is opened", () => {
    assert.deepEqual(reviewedRun("unreview('a'); maybeReviewed(); wait(5000);"), ["-a"]);
    assert.deepEqual(reviewedRun("unreview('a'); wait(5000); sel = other; maybeReviewed(); " +
                                 "sel = row; maybeReviewed(); wait(1600);"), ["-a", "a"]);
  });
});

describe("NotReviewed", () => {
  it("a reviewed tile has ↺, wired to /api/unreviewed", () => {
    assertIn('const unrev = s.reviewed ? `<span data-unreview="${esc(key(s))}"', SCRIPT);
    assertIn('if ((el = t.closest("[data-unreview]"))) return unreview(el.dataset.unreview);', SCRIPT);
    assertIn('post("/api/unreviewed", {session_id: k})', SCRIPT);
  });
});
