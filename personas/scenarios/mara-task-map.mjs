// Mara: has several agents on one task and wants to see how they are
// arranged (2026-12-11, the Task Map). Her session starts Helpers; another
// session asks it something; the Map Button (beside the Matrix Button,
// 2026-12-12) shows the task as a tree, the card she clicks in detail, and a
// timeline; Focus fades all but what needs her; picking a session's tile
// leaves the Map; Pop out moves it to its own window, and closing that
// window and clicking the Map Button brings it back.
import { makeProject } from "../lib/sandbox.mjs";

export default {
  id: "mara",
  name: "Mara, many agents on one task",
  set: 4,
  fleet: { workMs: [3000, 5000] },
  projects(sb) { this.dir = makeProject(sb.projects, "ledger"); this.dir2 = makeProject(sb.projects, "billing"); },
  async setup({ fleet }) {
    this.s = await fleet.addInteractive(this.dir, { history: 3, name: "ledger-main" });
    this.b = await fleet.addInteractive(this.dir2, { history: 2, name: "billing-fix" });
  },

  async run({ d, page }) {
    const sid = this.s.sid;
    const post = async (p, body) => (await fetch(d.sb.url + p, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) })).json();

    await d.step("her session starts two Helpers", "ledger asks for a plan review and for tests", async () => {
      for (const [title, access] of [["plan review", "none"], ["write the tests", "read"]]){
        // From the window, which names whom it starts for (an outside
        // caller's parent is read off its connection).
        const j = await page.evaluate(b => post("/api/helper", b), { model: "haiku", brief: "Help with the CSV export: " + title, access, parent: sid, cwd: this.dir, title });
        d.observe("started " + title, j.ok ? j.id : j.error);
      }
      const m = await (await fetch(d.sb.url + "/api/map")).json();
      d.observe("nodes", JSON.stringify((m.nodes || []).map(n => [n.id.slice(0, 10), n.kind, n.state, (n.parent || "").slice(0, 8)])));
      d.observe("requests", (m.requests || []).length);
    });

    await d.step("the Map shows the task as a tree", "press the Map Button", async () => {
      await d.click("#mapbtn");
      d.observe("viewAfterClick", await page.evaluate(() => [view, document.querySelector("#mapview").hidden, document.querySelector("#mapcanvas").innerHTML.slice(0, 300)]));
      await d.waitFor("the map's cards", "#mapcanvas .mcard", { timeout: 20000 });
      await d.pause(4000);
      d.observe("stillOnMap", await page.evaluate(() => view));
      if (await page.evaluate(() => view) !== "map") d.note("a Helper's session starting took the window off the Map");
      d.observe("title", await page.locator("#title").innerText());
      d.observe("button", [await page.locator("#mapbtn").getAttribute("title"), await page.locator("#mapbtn.on").count()]);
      d.observe("popOutShown", await page.locator("#popbtn").isVisible());
      d.observe("cards", await page.locator("#mapcanvas .mcard").allInnerTexts());
      d.observe("bands", await page.locator("#mapcanvas .mbandlab").allInnerTexts());
      d.observe("startedLines", await page.locator("#mapcanvas path.start").count());
      d.observe("promptHidden", await page.locator("#ask").isHidden());
      if (!(await page.locator("#ask").isHidden())) d.note("the prompt box shows on the Map");
      await d.shot("map");
    });

    await d.step("a card in detail", "click the session's card, then a Helper's", async () => {
      await d.click(`#mapcanvas [data-mapnode="${sid}"]`);
      await d.waitFor("its details", { fn: () => /SESSION/.test(document.querySelector("#mapside").innerText), arg: null }, { timeout: 8000 });
      d.observe("details", (await page.locator("#mapside").innerText()).slice(0, 500));
      d.observe("buttons", await page.locator("#mapside [data-mapact]").allInnerTexts());
      const end = await page.locator('#mapside [data-mapact="end"]').evaluate(b => { const s = getComputedStyle(b); return [s.color, s.backgroundColor]; });
      d.observe("endColors", end);
      if (end[0] === end[1]) d.note("End's words are the colour of its background");
      await d.shot("session");
      const helper = page.locator('#mapcanvas .mcard[data-mapnode^="h-"]').first();
      if (await helper.count()){
        await helper.click();
        await d.waitFor("the Helper's details", { fn: () => /HELPER/.test(document.querySelector("#mapside").innerText), arg: null }, { timeout: 8000 });
        d.observe("helperDetails", (await page.locator("#mapside").innerText()).slice(0, 400));
      } else d.note("no Helper card on the map");
      await d.waitFor("the timeline", "#maptime .tlname", { timeout: 15000 }).catch(() => d.note("no timeline"));
      const m = await (await fetch(d.sb.url + "/api/map")).json();
      d.observe("history", JSON.stringify(m.history).slice(0, 300));
      d.observe("timelineRows", await page.locator("#maptime .tlname").allInnerTexts());
      await d.shot("details");
    });

    await d.step("the toggles", "All sessions, then Focus: needs you", async () => {
      await d.click('[data-mapopt="all"]');
      await d.pause(300);
      d.observe("withAll", await page.locator("#mapcanvas .mcard").count());
      d.observe("bandsWithAll", await page.locator("#mapcanvas .mbandlab").allInnerTexts());
      await d.click('[data-mapopt="all"]');
      await d.click('[data-mapopt="focus"]');
      await d.pause(300);
      d.observe("dimmed", await page.locator("#mapcanvas .mcard.dim").count());
      await d.click('[data-mapopt="focus"]');
    });

    await d.step("a tile leaves the Map", "double-click the session's card to open its conversation", async () => {
      await page.locator(`#mapcanvas [data-mapnode="${sid}"]`).dblclick();
      await d.waitFor("the chat back", { fn: () => !document.querySelector("#sessionpane").hidden && document.querySelector("#mapview").hidden, arg: null }, { timeout: 8000 });
      d.observe("title", await page.locator("#title").innerText());
      d.observe("mapButtonOn", await page.locator("#mapbtn.on").count());
    });

    await d.step("the Map in its own window", "show the Map, Pop out, open a card from there, then back to the main window", async () => {
      await d.click("#mapbtn");
      await d.waitFor("the map", "#mapcanvas .mcard", { timeout: 15000 });
      const popup = page.context().waitForEvent("page", { timeout: 8000 });
      await d.click("#popbtn", { decide: true });
      const p2 = await popup;
      await p2.locator("#mapcanvas .mcard").first().waitFor({ timeout: 20000 });
      d.observe("popTitle", await p2.title());
      d.observe("popCards", await p2.locator("#mapcanvas .mcard").count());
      await p2.screenshot({ path: d.outDir + "/mara-map-window.png" }).catch(() => {});
      d.observe("mainAfterPop", await page.evaluate(() => [view, document.querySelector("#mapview").hidden]));
      await d.waitFor("the button lit for the popped-out Map", "#mapbtn.on", { timeout: 5000 });
      await d.shot("popped");
      // A double click there opens the conversation here.
      await p2.locator(`#mapcanvas [data-mapnode="${sid}"]`).dblclick();
      await d.waitFor("the chat here", { fn: k => view === "session" && selected === k, arg: sid }, { timeout: 8000 });
      d.observe("selectedFromPop", await page.evaluate(() => selected));
      // The button brings the popped-out window forward rather than a second map here.
      await d.click("#mapbtn");
      d.observe("viewAfterButton", await page.evaluate(() => view));
      // No Back to main window since 2026-12-15: closing the window is the way back.
      await p2.close();
      await d.waitFor("the button unlit once the window closed", { fn: () => !document.querySelector("#mapbtn").classList.contains("on"), arg: null }, { timeout: 8000 });
      await d.click("#mapbtn");
      await d.waitFor("the Map back here", { fn: () => view === "map" && !document.querySelector("#mapview").hidden, arg: null }, { timeout: 8000 });
      d.observe("backHere", await page.evaluate(() => [view, document.querySelector("#mapcanvas .mcard") !== null]));
      await d.click("#mapbtn");
      d.observe("viewAfterSecondClick", await page.evaluate(() => view));
    });
  },
};
