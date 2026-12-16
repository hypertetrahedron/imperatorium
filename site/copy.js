// A Copy button on each code block marked <pre data-copy>: one command, or
// one step, that is safe to paste and run as it stands (2026-12-15). A list
// of commands for reference is a table or an unmarked block, so a paste
// never runs a whole list.
const status = document.createElement("div");
status.className = "copystatus";
status.setAttribute("role", "status");
status.setAttribute("aria-live", "polite");
document.body.appendChild(status);

for (const pre of document.querySelectorAll("pre[data-copy]")) {
  const box = document.createElement("div");
  box.className = "codeblock";
  pre.replaceWith(box);
  box.appendChild(pre);
  const b = document.createElement("button");
  b.type = "button";
  b.className = "copy";
  b.textContent = "Copy";
  let timer = 0;
  const show = (word, said) => {
    b.textContent = word;
    status.textContent = said;
    clearTimeout(timer);
    timer = setTimeout(() => { b.textContent = "Copy"; status.textContent = ""; }, 1600);
  };
  b.addEventListener("click", async () => {
    const code = pre.querySelector("code") || pre;
    const text = code.textContent.replace(/\n+$/, "");
    try {
      await navigator.clipboard.writeText(text);
      show("Copied", "Copied to the clipboard.");
    } catch (e) {
      // No clipboard here (or refused): select it, for ctrl+C.
      const r = document.createRange();
      r.selectNodeContents(code);
      const sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(r);
      show("Selected", "Selected: press Ctrl+C to copy.");
    }
  });
  box.appendChild(b);
}
