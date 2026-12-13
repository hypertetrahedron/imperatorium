// Uma: lets her sessions talk to each other, and decides how much (2026-12-08).
// A request from one session to another waits for her in Fleet; Settings >
// Helpers holds the trust levels and the chain limits; View > Accepts
// Requests lets one session take requests directly; a session stuck at a
// startup question says so on its starting tile.
import { makeProject } from "../lib/sandbox.mjs";

export default {
  id: "uma",
  name: "Uma, sessions that talk",
  set: 4,
  fleet: { workMs: [2500, 4000] },
  projects(sb) {
    this.ledger = makeProject(sb.projects, "ledger");
    this.atlas = makeProject(sb.projects, "atlas");
    this.stuck = makeProject(sb.projects, "stuckproj");
  },
  async setup({ fleet }) {
    // Requests the driver sends count as ledger-main's: it runs on this pid.
    this.me = await fleet.addInteractive(this.ledger, { history: 2, name: "ledger-main", driver: true, beat: false });
    this.reviewer = await fleet.addInteractive(this.atlas, { history: 1, name: "atlas-reviewer" });
    fleet.neverStart = cwd => String(cwd).includes("stuckproj");
  },

  async run({ d, page, sb }) {
    // From this (the driver's) process, not the page: the page is the window.
    const api = async (path, body) => (await fetch(sb.url + path, { method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body) })).json();

    await d.step("a request from another session waits in Fleet", "see ledger-main's request to atlas-reviewer and send it", async () => {
      const r = await api("/api/x/send", { to: "atlas-reviewer", text: "Please review the ledger export change." });
      d.observe("receipt", { state: r.state, caller: r.caller_name, verified: r.verified, error: r.error });
      if (r.state !== "proposed") d.note("the request was not proposed first: " + JSON.stringify(r));
      this.q1 = r.id;
      await d.click("#fleetrow");
      await d.waitFor("the proposal", "#flprop .flitem", { timeout: 10000 });
      const item = page.locator("#flprop .flitem").first();
      d.observe("proposal", (await item.innerText()).replace(/\s+/g, " "));
      d.observe("button", await item.locator("button").first().innerText());
      d.observe("tip", await item.locator(".flprompt").getAttribute("title"));
      await d.shot("fleet-request");
      await item.locator("button").first().click();
      const done = await d.waitFor("the reply", { fn: async () => true, arg: null }, { timeout: 1000 }).then(async () => {
        for (let i = 0; i < 40; i++) {
          const x = await (await fetch(`${sb.url}/api/x/inspect?id=${this.q1}`)).json();
          if (["completed", "completed_empty", "failed"].includes(x.state)) return x;
          await new Promise(r => setTimeout(r, 500));
        }
        return null;
      });
      d.observe("after", done && { state: done.state, reply: done.reply_page && done.reply_page.text });
      if (!done || done.state !== "completed") d.note("the confirmed request did not complete");
    });

    await d.step("Settings > Helpers has trust and the chain limits", "open Settings at Helpers", async () => {
      const set = await page.context().newPage();
      await set.goto(sb.url + "/settings#helpers");
      await set.waitForSelector("text=Send requests to other sessions", { timeout: 10000 });
      const labels = await set.evaluate(() => [...document.querySelectorAll("label, .lab, .fl, dt, th, b")]
        .map(e => e.textContent.trim()).filter(t => /requests|other sessions|Request chains|deadline/i.test(t)));
      d.observe("labels", [...new Set(labels)]);
      await set.locator("text=Request chains: most steps deep").first().scrollIntoViewIfNeeded();
      await set.screenshot({ path: d.outDir + "/uma-settings-helpers.png", fullPage: false });
      await set.close();
    });

    await d.step("Accepts Requests lets requests through directly", "mark atlas-reviewer as accepting requests", async () => {
      await d.selectSession(this.reviewer.sid);
      await d.click("#viewmenu > summary");
      await page.locator("#servebtn").waitFor({ timeout: 5000 });
      d.observe("before", await page.locator("#servebtn").innerText());
      await page.locator("#servebtn").click();
      await page.waitForTimeout(800);
      await d.click("#viewmenu > summary");
      d.observe("after", await page.locator("#servebtn").innerText());
      await d.shot("view-accepts-requests");
      await page.keyboard.press("Escape");
      const r = await api("/api/x/send", { to: "atlas-reviewer", text: "One more look, please." });
      d.observe("second", { state: r.state, error: r.error });
      if (r.state === "proposed") d.note("Accepts Requests did not let the request through");
    });

    await d.step("a session stuck at a startup question says so", "start a session in stuckproj and wait", async () => {
      const t0 = Date.now();
      await d.menu("#sidemenu", "#new");
      await d.waitFor("the dialog", "#newbox:not([hidden]) #find", { timeout: 5000 });
      await d.type("#find", "stuckproj");
      await d.waitFor("the project row", "#projects .p", { timeout: 5000 });
      await d.click("#nstart");
      const asked = await d.waitFor("a question, if any", "#spawnbox:not([hidden]) [data-sb]", { timeout: 6000 }).then(() => true).catch(() => false);
      if (asked) {
        d.observe("dialog", (await page.locator("#sbbody").innerText()).replace(/\s+/g, " ").slice(0, 240));
        await d.click('#sbbar [data-sb="start"], #sbbar [data-sb="tree"], #sbbar [data-sb="here"]', { decide: true });
      }
      await d.waitFor("the starting tile says it waits", { fn: () => [...document.querySelectorAll("#sessions .s")]
        .some(s => /waiting at its terminal/.test(s.innerText)), arg: null }, { timeout: 40000 });
      d.observe("afterMs", Date.now() - t0);
      const tile = page.locator("#sessions .s", { hasText: "waiting at its terminal" }).first();
      d.observe("tile", (await tile.innerText()).replace(/\s+/g, " "));
      await d.shot("starting-tile-waits");
    });
  },
};
