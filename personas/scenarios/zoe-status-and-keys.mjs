// Zoe: reads the status bar, not the tile, and keeps her hands on the keys
// (2026-12-07 user requests). The folded status line says state, idle time,
// cost, model, a context bar, "MCP ×3" and the mode; the chip opens the MCP
// list. Times follow Settings > Chat > Times shown in. Up on the first quick
// phrase is the last; menus, /help, /model and History move with the arrows.
import { makeProject } from "../lib/sandbox.mjs";

export default {
  id: "zoe",
  name: "Zoe, status bar and keyboard",
  set: 4,
  config: { quick: { phrases: ["continue as recommended", "commit this", "run the tests", "open a PR for this"] } },
  projects(sb) { this.dir = makeProject(sb.projects, "ledger"); },
  async setup({ fleet }) { this.s = await fleet.addInteractive(this.dir, { history: 4, name: "ledger-main" }); },

  async run({ d, fleet, page, sb }) {
    const sid = this.s.sid;
    const active = () => page.evaluate(() => {
      const a = document.activeElement;
      return a ? (a.id ? "#" + a.id : a.tagName.toLowerCase() + (a.className ? "." + String(a.className).split(" ")[0] : "")) + " " + (a.textContent || a.value || "").trim().slice(0, 40) : "";
    });

    await d.step("the status bar has what the tile had", "glance at the status bar by the prompt box", async () => {
      await d.selectSession(sid);
      fleet.append(this.s, { type: "attachment", attachment: { type: "mcp_instructions_delta", addedNames: ["chrome", "docs", "sentry"] } });
      await d.waitFor("the MCP Chip", { fn: () => /MCP ×3/.test((document.querySelector("#status .mcpchip") || {}).textContent || ""), arg: null }, { timeout: 20000 });
      const sum = await page.locator("#status .hd .sum").innerText();
      d.observe("folded", sum);
      d.observe("bar", await page.locator("#status .cbar").count());
      d.observe("barTitle", await page.locator("#status .ctxb").getAttribute("title"));
      const tile = await page.locator("#sessions .s.on").innerText();
      d.observe("tile", tile.replace(/\s+/g, " ").slice(0, 200));
      if (/idle \d|<1m|ctx |≈\$/.test(await page.locator("#sessions .s.on .m").innerText())) d.note("the tile still says idle time, context or cost");
      if (await page.locator("#sessions .s.on .mcpl").count()) d.note("the tile still has the MCP Line");
      if (await page.locator("#sessions .s.on .badge.cache").count()) d.note("the open tile still has the cache countdown");
      d.observe("cacheInBar", await page.locator("#status .hd .badge.cache").count());
      const order = ["idle", "$", "ctx", "cache", "MCP ×3"].map(w => sum.indexOf(w));
      d.observe("order", order);
      if (order.some(i => i < 0) || order.some((v, i) => i && v < order[i - 1])) d.note("the folded line is out of order: " + sum);
    });

    await d.step("the MCP Chip opens the list", "click MCP ×3, then again to go back", async () => {
      await d.click("#status .mcpchip");
      await d.waitFor("the MCP list", { fn: () => !document.querySelector("#taskview").hidden && /chrome/.test(document.querySelector("#taskview").innerText), arg: null }, { timeout: 8000 });
      d.observe("view", (await page.locator("#taskview").innerText()).slice(0, 160));
      await d.click("#status .mcpchip");
      await d.waitFor("back to the chat", { fn: () => document.querySelector("#taskview").hidden, arg: null }, { timeout: 8000 });
    });

    await d.step("Display Times from the keyboard", "open View with the keys and tick Display Times", async () => {
      await page.locator("#viewmenu > summary").focus();
      await d.press("ArrowDown");
      d.observe("first", await active());
      await d.press("End");
      d.observe("last", await active());
      await d.press("Space");
      await d.waitFor("stamps in the chat", "#log .bt", { timeout: 8000 });
      d.observe("stamp", await page.locator("#log .bt").first().innerText());
      d.observe("focusAfter", await active());
      await d.press("Escape");
      d.observe("menuOpenAfterEsc", await page.locator("#viewmenu").evaluate(e => e.open));
      d.observe("focusAfterEsc", await active());
    });

    await d.step("a display shape changes with Left and Right", "in View, step to Thinking and make it compact", async () => {
      await page.locator("#viewmenu > summary").focus();
      await d.press("ArrowDown");
      let tries = 0;
      while (!(await active()).startsWith("select") && tries++ < 20) await d.press("ArrowDown");
      const before = await page.evaluate(() => document.activeElement.value);
      await d.press("ArrowRight");
      await d.pause(300);
      const after = await page.evaluate(() => [document.activeElement.tagName, document.activeElement.value, document.activeElement.dataset.shape]);
      d.observe("shape", { before, after });
      if (after[0] !== "SELECT" || after[1] === before) d.note("Right did not change the shape, or the focus was lost");
      await d.press("ArrowLeft");
      await d.press("Escape");
    });

    await d.step("Times shown in UTC", "set Settings > Chat > Times shown in to UTC; the window follows", async () => {
      const set = await page.context().newPage();
      await set.goto(sb.url + "/settings#chat");
      await set.locator("#timezone").waitFor({ timeout: 10000 });
      await set.selectOption("#timezone", "utc");
      await d.waitFor("UTC stamps", { fn: () => /UTC/.test((document.querySelector("#log .bt") || {}).textContent || ""), arg: null }, { timeout: 8000 });
      d.observe("utc", await page.locator("#log .bt").first().innerText());
      await set.selectOption("#timezone", "both");
      await d.waitFor("both", { fn: () => / · .*UTC/.test((document.querySelector("#log .bt") || {}).textContent || ""), arg: null }, { timeout: 8000 });
      d.observe("both", await page.locator("#log .bt").first().innerText());
      d.observe("settingsSays", await set.locator("#msg").innerText());
      await set.selectOption("#timezone", "local");
      await set.close();
    });

    await d.step("Up on the first quick phrase is the last", "ctrl+space, Up, Enter", async () => {
      await page.locator("#prompt").fill("");
      await page.locator("#prompt").focus();
      await d.press("Control+Space", { shortcut: true });
      await d.waitFor("the phrases", "#quickbox:not([hidden]) #qlist .ji", { timeout: 5000 });
      await d.press("ArrowUp");
      d.observe("chosen", await page.locator("#qlist .ji.on").innerText());
      await d.press("Enter");
      const v = await page.locator("#prompt").inputValue();
      d.observe("prompt", v);
      if (!v.includes("open a PR for this")) d.note("Up from the first did not reach the last phrase");
      await page.locator("#prompt").fill("");
    });

    await d.step("/help from the keyboard", "type /help, choose a command with the arrows, Enter", async () => {
      await d.type("#prompt", "/help", { content: true });
      await page.locator("#slashlist").evaluate(e => e.hidden = true);
      await d.click("#send");
      await d.waitFor("the command list", "#slashbox:not([hidden]) tr[data-slcmd]", { timeout: 10000 });
      await d.press("ArrowUp");
      const chosen = await page.locator("#slashpane tr.on").getAttribute("data-slcmd");
      d.observe("chosen", chosen);
      await d.press("Enter");
      await d.pause(300);
      d.observe("prompt", await page.locator("#prompt").inputValue());
      await page.locator("#prompt").fill("");
    });

    await d.step("/model from the keyboard", "open /model, step through with Up and Down", async () => {
      await d.type("#prompt", "/model", { content: true });
      await page.locator("#slashlist").evaluate(e => e.hidden = true);
      await d.click("#send");
      await d.waitFor("the model picker", "#slashbox:not([hidden]) #slashpane button", { timeout: 10000 });
      const seen = [await active()];
      for (const k of ["ArrowDown", "ArrowDown", "ArrowUp", "ArrowUp", "ArrowUp"]) { await d.press(k); seen.push(await active()); }
      d.observe("focus", seen);
      await d.press("Escape");
      await page.locator("#prompt").fill("");
    });

    await d.step("History from the keyboard", "open History from the menu with the keys, Down into the results", async () => {
      await page.locator("#sidemenu > summary").focus();
      await d.press("ArrowDown");
      await d.press("ArrowDown");
      d.observe("item", await active());
      await d.press("Enter");
      await d.waitFor("History", "#histbox:not([hidden]) #hits .hit", { timeout: 15000 });
      await d.press("ArrowDown");
      d.observe("down", await active());
      await d.press("ArrowRight");
      d.observe("right", await active());
      await d.press("ArrowUp");
      d.observe("up", await active());
      await d.press("Escape");
    });
  },
};
