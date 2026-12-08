// The PR Badge moved from the open tile's Meta Line to the Session Subtitle,
// beside the branch it belongs to; a merged or closed PR is dimmed and its
// tip says later commits are in no PR (user request, 2026-12-07).
import { describe, it } from "node:test";
import {
  SCRIPT, CSS, ESC, between, evalJs, j, cat, assertIn, assertNotIn, assertLess,
} from "./load.mjs";

const PR_BADGE = between(SCRIPT, "function prBadge(", "// Marks a session hosted");

const badge = (pr) => evalJs(cat(ESC, "\n", PR_BADGE,
  "\nprocess.stdout.write(prBadge(", j(pr), "));"));

const sub = (s, branch) => evalJs(cat(ESC, "\n", PR_BADGE, "\n",
  between(SCRIPT, "const WT_ICON", "\n"), "\n",
  between(SCRIPT, "function headSub(", "function drawHead("),
  "\nprocess.stdout.write(headSub(", j(s), ", ", j(branch), "));"));

const PR = { number: 1, url: "https://github.com/o/r/pull/1", title: "Interviews",
             state: "open", draft: false, review: "approved", checks: "passing" };

describe("PrBadgeInHeader", () => {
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

describe("EndedPrBadge", () => {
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
