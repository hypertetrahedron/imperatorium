// 2026-12-14 (user report): a Helper's reply to a request showed in the chat
// as the person's own prompt. A turn another session, a Helper or
// Imperatorium sent in (the dispatcher's speaker `peer`, with `from`) is drawn
// in a colour of its own and named; so are a Helper's own prompts, which
// come from the session that started it.
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { SCRIPT, CSS, between, evalJson, j, cat, assertIn, assertNotIn } from "./load.mjs";

const PEER = cat(
  "const teammateParts = () => null;\n",
  between(SCRIPT, "const SPEAKER =", "\n"), "\n",
  between(SCRIPT, "function mateTurn(it){", "\n}\n"), "\n}\n",
  between(SCRIPT, "function peerFrom(it, helperOf){", "\n}\n"), "\n}\n");

describe("PeerTurns", () => {
  const from = (it, helperOf) => evalJson(cat(PEER, "process.stdout.write(JSON.stringify(peerFrom(", j(it), ", ", j(helperOf || ""), ")));"));

  it("a delivered turn is named by who sent it; the person's are not", () => {
    assert.equal(from({ speaker: "peer", from: "reply from Helper h-7fd359 to request q_54d87ff1 (completed)", blocks: [] }),
      "reply from Helper h-7fd359 to request q_54d87ff1 (completed)");
    assert.equal(from({ speaker: "peer", blocks: [] }), "another session");
    assert.equal(from({ speaker: "you", blocks: [{ kind: "text", text: "hi" }] }), "");
    assert.equal(from({ speaker: "system", note: "task finished", blocks: [] }), "");
  });

  it("in a Helper's own conversation its prompts are the starting session's", () => {
    assert.equal(from({ speaker: "you", blocks: [{ kind: "text", text: "review this" }] }, "ledger"), "from ledger");
    assert.equal(from({ speaker: "claude", blocks: [] }, "ledger"), "");
  });

  it("drawn as its own kind of turn, in its own colour, never as yours", () => {
    const draw = between(SCRIPT, "function drawLog(force){", "\n}\n");
    assertIn('const from = peerFrom(it, helperOf);', draw);
    assertIn('from ? " peer-turn" : it.speaker === "you" ? " you-turn"', draw);
    assertIn('const helperOf = helperStarter(current());', draw);
    assertIn(".turn.peer-turn{background:color-mix(in srgb,var(--peer) 9%,transparent);box-shadow:inset 3px 0 var(--peer);", CSS);
    assertIn(".who.peer{color:var(--peer)", CSS);
    assert.equal((CSS.match(/--peer:#/g) || []).length, 2, "light and dark");
  });

  it("everything that looks for your prompts or Claude's reply tells them apart", () => {
    // A Helper Block may come as either; /copy's last reply is Claude's; the
    // Markdown export names the sender; the copy button says what it copies.
    assertIn('if (!it || (it.speaker !== "you" && it.speaker !== "peer")) return null;', SCRIPT);
    assertIn('find(x => x.speaker === "claude" && !x.note &&', SCRIPT);
    assertIn('it.speaker === "peer" ? (it.from || SPEAKER.peer)', SCRIPT);
    assertIn('if (it.speaker === "peer") return "the message";', SCRIPT);
    assertNotIn('x.speaker !== "you" && !x.note', SCRIPT);
  });
});
