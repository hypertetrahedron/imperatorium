// Ivy: never looks at a terminal (2026-12-08 user requests). A session
// waiting at a startup dialog in its terminal says so on its tile; New
// session says beforehand what the terminal will ask; the status bar names a
// new or cleared session's model and mode at once; a ✕ that cannot close a
// tile leaves Remove anyway.
import { makeProject } from "../lib/sandbox.mjs";
import { newSession, tileShows } from "./common.mjs";

export default {
  id: "ivy",
  name: "Ivy, never at the terminal",
  set: 4,
  projects(sb) { this.ledger = makeProject(sb.projects, "ledger"); this.atlas = makeProject(sb.projects, "atlas"); },
  async setup({ fleet }) {
    this.main = await fleet.addInteractive(this.ledger, { history: 3, name: "ledger-main" });
    // Started a minute ago and still at its trust question: no SessionStart.
    this.stuck = await fleet.addInteractive(this.atlas, { history: 1, name: "atlas-stuck", startHook: false });
  },

  async run({ d, fleet, page }) {
    const folded = () => page.locator("#status .hd .sum").innerText();

    await d.step("a session at its terminal's question says so", "see the atlas tile without opening it", async () => {
      await d.waitFor("the waiting line", `${d.tile(this.stuck.sid)} .w.tw`, { timeout: 30000 });
      const line = page.locator(`${d.tile(this.stuck.sid)} .w.tw`);
      d.observe("line", (await line.innerText()).trim());
      d.observe("tip", await line.getAttribute("title"));
      d.observe("button", await line.locator("[data-termfocus]").count());
      d.observe("mainHasNone", await page.locator(`${d.tile(this.main.sid)} .w.tw`).count() === 0);
      await d.shot("waiting-at-terminal");
    });

    await d.step("New session says what the terminal will ask", "start a session in ledger from New session", async () => {
      const t0 = Date.now();
      await d.menu("#sidemenu", "#new");
      await d.waitFor("the dialog", "#newbox:not([hidden]) #find", { timeout: 5000 });
      await d.type("#find", "ledger");
      await d.waitFor("the project row", "#projects .p", { timeout: 5000 });
      await d.click("#nstart");
      await d.waitFor("the question", "#spawnbox:not([hidden]) [data-sb]", { timeout: 8000 });
      const body = await page.locator("#sbbody").innerText();
      d.observe("dialog", body.replace(/\s+/g, " ").slice(0, 400));
      d.observe("buttons", await page.locator("#sbbar [data-sb]").allInnerTexts());
      await d.shot("start-dialog");
      if (!/ask in its terminal first/.test(body)) d.note("New session did not say what its terminal will ask");
      await d.click('#sbbar [data-sb="start"], #sbbar [data-sb="tree"], #sbbar [data-sb="here"]', { decide: true });
      const sid = await newSession(d, "it starts", t0);
      d.observe("tileAfterMs", await tileShows(d, sid, t0));
      await d.selectSession(sid);
      await d.waitFor("a model and a mode on the status bar", { fn: () => {
        const t = (document.querySelector("#status .hd .sum") || {}).textContent || "";
        return /opus|sonnet|haiku|model …/.test(t) && /bypass|mode|edits|plan|ask/.test(t);
      }, arg: null }, { timeout: 8000 });
      const sum = await folded();
      d.observe("folded", sum);
      if (/model …/.test(sum)) d.note("the new session's model was not known before its first reply");
    });

    await d.step("/clear keeps the model and mode on the status bar", "type /clear in ledger-main", async () => {
      await d.selectSession(this.main.sid, { find: false });
      const before = await folded();
      d.observe("before", before);
      const t0 = Date.now();
      await d.type("#prompt", "/clear", { content: false });
      await d.press("Enter");
      const ev = await d.fleetEvent("cleared", e => e.kind === "cleared", { since: t0, timeout: 20000, sits: false });
      d.observe("newSid", ev.sid);
      await d.waitFor("the window follows the new session", { fn: sid => !!document.querySelector(`#sessions .s.on[data-k="${sid}"]`), arg: ev.sid }, { timeout: 20000 });
      // At once, not after its first beat: the dispatcher carries them over.
      d.observe("rowAtOnce", await page.evaluate(async sid => {
        const r = await (await fetch("/api/sessions")).json();
        const row = r.sessions.find(x => x.sessionId === sid) || {};
        return { permission_mode: row.permission_mode, start_model: row.start_model, model: (row.usage || {}).model };
      }, ev.sid));
      await d.pause(1500);
      const after = await folded();
      d.observe("after", after);
      if (/model …|mode …/.test(after)) d.note("after /clear the status bar lost its model or mode: " + after);
    });

    await d.step("a ✕ that could not close leaves Remove anyway", "remove the stuck atlas tile anyway", async () => {
      const k = this.stuck.sid;
      await d.selectSession(k, { find: false });
      // The close failing is simulated (the sandbox's processes always end):
      // what the window does after a refusal is what is checked.
      await page.evaluate(k => { closeFailed.set(k, "it would not exit (pid 4242)"); drawSessions(); }, k);
      const line = page.locator(`${d.tile(k)} .w.cf`);
      await line.waitFor({ timeout: 5000 });
      d.observe("line", (await line.innerText()).trim());
      await d.shot("close-failed");
      await d.click(`${d.tile(k)} [data-force]`);
      await d.waitFor("the question", "#spawnbox:not([hidden]) [data-sb]", { timeout: 5000 });
      await d.shot("remove-anyway-asks");
      await d.waitFor("the question", "#spawnbox:not([hidden]) [data-sb]", { timeout: 5000 });
      d.observe("asks", (await page.locator("#sbbody").innerText()).replace(/\s+/g, " "));
      await d.click('#sbbar [data-sb="yes"]', { decide: true });
      await d.waitFor("the tile goes", { fn: k => !document.querySelector(`#sessions .s[data-k="${k}"]`), arg: k }, { timeout: 8000 });
      await d.pause(20000);   // past the window's 15 s hold: the dispatcher keeps it off
      d.observe("stillGone", await page.locator(d.tile(k)).count() === 0);
      d.observe("processAlive", !this.stuck.gone);
      d.observe("said", await page.locator("#say").innerText());
    });
  },
};
