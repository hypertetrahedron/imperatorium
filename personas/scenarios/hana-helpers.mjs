// Hana: works with other models from her session (2026-12-05, Helpers and
// the Relay, docs/research-multi-model.md). A Relay sentence in the prompt
// box brings up the Plan Card instead of being sent; Stop All is in the
// View menu and asks first; a Helper her session started is a row of its
// tile's task list.
import { makeProject } from "../lib/sandbox.mjs";

export default {
  id: "hana",
  name: "Hana, works with other models",
  set: 4,
  fleet: { workMs: [3000, 5000] },
  projects(sb) { this.dir = makeProject(sb.projects, "exporter"); },
  async setup({ fleet }) { this.s = await fleet.addInteractive(this.dir, { history: 3, name: "exporter-main" }); },

  async run({ d, page }) {
    const sid = this.s.sid;
    await d.step("a Relay sentence is offered as a Relay", "ask for one model to build and another to review", async () => {
      await d.selectSession(sid);
      const text = "Add a CSV export to the report page using opus and then review with haiku, up to 3 rounds";
      await d.type("#prompt", text, { content: true });
      const t0 = Date.now();
      await d.click("#send");
      await d.waitFor("the Plan Card", "#spawnbox:not([hidden])", { timeout: 10000 });
      d.observe("cardMs", Date.now() - t0);
      d.observe("title", await page.locator("#sbtitle").innerText());
      const body = await page.locator("#sbbody").innerText();
      d.observe("body", body.slice(0, 400));
      d.observe("buttons", await page.locator("#sbbar button").allInnerTexts());
      for (const want of ["Task: Add a CSV export to the report page", "Builds:", "Reviews:", "Rounds: up to 3"])
        if (!body.includes(want)) d.note("the Plan Card does not say: " + want);
      await d.click('#sbbar [data-sb="cancel"]');
      await d.waitFor("the card goes", { fn: () => document.querySelector("#spawnbox").hidden, arg: null }, { timeout: 5000 });
      d.observe("promptKept", (await page.locator("#prompt").inputValue()) === text);
    });

    await d.step("an ordinary message is sent as before", "a message with no models in it", async () => {
      await d.type("#prompt", "Tidy the imports in report.py", { content: true });
      await d.click("#send");
      await d.pause(1500);
      d.observe("cardShown", !(await page.locator("#spawnbox").isHidden()));
      if (!(await page.locator("#spawnbox").isHidden())) d.note("an ordinary message brought up a card");
    });

    await d.step("Stop All asks first", "find Stop All and back out of it", async () => {
      await d.menu("#viewmenu", "#stopallbtn");
      await d.waitFor("the Stop All question", "#spawnbox:not([hidden])", { timeout: 5000 });
      d.observe("title", await page.locator("#sbtitle").innerText());
      d.observe("buttons", await page.locator("#sbbar button").allInnerTexts());
      await d.click('#sbbar [data-sb="cancel"]');
      await d.waitFor("the question goes", { fn: () => document.querySelector("#spawnbox").hidden, arg: null }, { timeout: 5000 });
    });

    await d.step("a Helper shows in the tile", "her session starts a Helper; the tile lists it", async () => {
      const r = await fetch(d.sb.url + "/api/helper", { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ model: "haiku", brief: "Is the export plan sound?", access: "none", parent: sid, title: "plan check" }) });
      const j = await r.json();
      d.observe("started", j.ok ? j.id : j.error);
      await d.pause(3000);
      const aw = await (await fetch(d.sb.url + "/api/awaited?session=" + encodeURIComponent(sid))).json();
      d.observe("awaited", JSON.stringify((aw.tasks || []).map(x => [x.kind, x.label, x.done, x.status])).slice(0, 400) + " ok=" + aw.ok + " " + (aw.error || ""));
      const ss = await (await fetch(d.sb.url + "/api/sessions")).json();
      const row = (ss.sessions || ss).find(x => x.sessionId === sid || x.key === sid) || {};
      d.observe("row", JSON.stringify({pid: row.pid, status: row.status, alive: (row.work || {}).alive, key: row.key}));
      // Running or already over (the persona stub has no print mode, so it
      // fails at once): either way the tile's Task List has its row - folded
      // under "Recently completed" once it is over.
      await d.waitFor("the tile's Task List has the Helper", { fn: () => {
        const tk = document.querySelector("#sessions .s.on .tk");
        return !!tk && /plan check|Recently completed/.test(tk.textContent);
      }, arg: null }, { timeout: 30000 });
      if (!(await page.locator("#sessions .s.on .tk.open").count())) await d.click("#sessions .s.on [data-tasks-toggle]");
      if (await page.locator("#sessions .s.on [data-done-toggle]").count()) await d.click("#sessions .s.on [data-done-toggle]");
      await d.waitFor("its row, unfolded", { fn: () => /plan check/.test(document.querySelector("#sessions .s.on .tk").innerText), arg: null }, { timeout: 8000 });
      d.observe("tasks", (await page.locator("#sessions .s.on .tk").innerText()).slice(0, 300));
      d.observe("helperBlockInChat", await page.locator("#log .turn.helper-turn").count());
    });
  },
};
