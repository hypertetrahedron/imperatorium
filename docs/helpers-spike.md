# Spike and first runs: Helpers

2026-12-04. Claude Code 2.1.336. This is phase 0 of [research-multi-model.md](research-multi-model.md), and the runs that checked phase 1.

## Setup

- **Repositories:** throwaway ones in the session scratchpad.
- **Environment:** every `CLAUDE*` and `IMPERATORIUM*` variable stripped. Hooks, the permission park and the mod pointed at a fake dispatcher, or later at a sandbox dispatcher (`serve --state`, its own home, port 8833), never the live one.
- **Profiles:** the sandbox had its own copy of the OpenRouter profile and the DPAPI-sealed key, deleted afterwards.
- **Transcripts:** the spike's sessions were removed from `~/.claude/projects` at the end.
- **Cost:** Haiku runs cost under a cent each. The OpenRouter runs (GPT-6.2 Sol, Kimi K2.7 Code) cost about $0.20 in all.

## Phase 0 answers

| # | Question | Answer |
|---|---|---|
| 1 | Can the brief go in on stdin, not the command line? | **Yes.** `claude -p --output-format json` with no prompt argument reads it from stdin. |
| 2 | `--tools ""` and `--permission-mode dontAsk` | **Holds.** No tools, one turn, the answer in `result`. |
| 3 | Does `read` stay read-only under the person's `defaultMode: bypassPermissions`? | **Yes.** With `--tools Read,Grep,Glob,Bash`, `--allowedTools` for read-only git, `--disallowedTools Edit Write NotebookEdit WebFetch WebSearch` and `--permission-mode dontAsk`: the file was read, `echo hi > out.txt` and a Python write were not run, and nothing was written. The refused call is in `permission_denials`. No PermissionRequest fired, so nothing parks in the window; it is simply denied. |
| 4 | Do read-only git rules match? | **Only without `-C`.** The model ran `git -C <path> log`, which `Bash(git log:*)` does not match, so it was refused. The Helper's system prompt now says to run git in its folder, never with `-C`. |
| 5 | Does a follow-up continue the same session? | **Yes.** `claude -p --resume ID` keeps the same session id, and it remembered the earlier answer. |
| 6 | Where is a plan? | **In a file:** `~/.claude/plans/<slug>.md`, or `plansDirectory`. Every transcript entry carries the session's `slug`. In print mode the model could not call ExitPlanMode, but wrote the plan file anyway. So `last_plan` reads the file named by the newest `slug`, and falls back to the `plan` of the last ExitPlanMode call. |
| 7 | How long can an MCP tool call block? | **Long enough.** Claude Code's default is about 28 hours. A call in the main conversation still running after two minutes moves to a background task, whose result arrives later. A stdio server that says nothing for 30 minutes is given up on, so a wait is capped at 25 minutes. (Docs, not run.) |
| 8 | Does the mod's plugin folder bring an MCP server and a skill? | **Yes.** A plugin folder with `.mcp.json` and `skills/helpers/SKILL.md`, loaded with `--plugin-dir`, gave the session `mcp__plugin_imperatorium_imperatorium__helper_*` and the skill `imperatorium:helpers`. |
| 9 | Which variables reach the plugin's MCP server? | **`CLAUDE_CODE_SESSION_ID`, but not `CLAUDE_PID`.** The MCP server therefore also sends its own ancestors' process ids, one of which is the session's claude process. Those survive a `/clear`, which changes the session id. |

## Phase 1, run through the sandbox dispatcher

| Run | Result |
|---|---|
| Haiku on the login, `access: none`, "6*7" | `done`, "42", 3 s, $0.001. The answer was handed to the waiting caller (`delivered: tool`). |
| GPT-6.2 Sol on OpenRouter, `read`, `attach: diff:HEAD`, review of a new `calc.py` with a wrong divisor | `done` in 9 s, $0.047. It found the wrong divisor and the empty-list case, each with `calc.py:2` and a fix. |
| Follow-up to it (`/api/helper/send`) | It answered from its own conversation. Turn 2's cost covered both turns, $0.054. |
| GPT-6.2 Sol with a $0.002 budget | `over_budget`: stopped at $0.042. The first request alone passed the budget, since the cost is checked every 5 seconds. |
| Haiku counting to 400, stopped after 2 s | `stopped`. |
| `imperatorium mcp`, `helper_start` with "kimi k2.7" | The answer came back framed as another model's. `helper_list` answered while the start was still waiting, so tool calls run concurrently. |
| An ambiguous name ("gpt luna") | Refused, with the eight candidates. The `:batch` variants are now dropped when their base model fits too. |
| Late delivery | A throwaway `claude --bg` parent was idle. A Helper started for it with no one waiting (GPT-6.2 Sol, "capital of Australia") finished, was queued (`delivered: queued`), and **started a turn in the parent by itself**. The parent read the answer and replied. |

## Left open

- **Bypass sessions.** Delivery into a session in bypass mode goes through the mod when the mod is live, as every queued prompt does. Without the mod it goes to the inbox, where a bypass session holds a peer message for approval. That is Claude Code's own behaviour, and true of every queued prompt.
- **A Helper's tile.** Done in phase 2 (below).

## Phase 2, run through the sandbox dispatcher (2026-12-04)

| Run | Result |
|---|---|
| Kimi K2.7 Code, `access: write`, "fix the divisor, add a test, run it, commit" | It got a worktree (`.claude/worktrees/helper-b8702c`, branch `worktree-helper-b8702c` from `master`), edited, and asked to run `python test_calc.py` and `git commit`. Both prompts parked (the policy does not auto-approve them) and were answered through the sandbox's `/api/decide`, as the window would. It committed `226270c` (calc.py, test_calc.py, and a ROADMAP.md its user-level CLAUDE.md asks for), and its answer named the branch. $0.057. |
| `attach: fork` from an idle parent that had been told "remember APPLE" | Haiku in the same folder, GPT-6.2 Sol on OpenRouter, and Haiku running in another folder all answered "APPLE". `--resume` finds the parent's transcript from another folder, so a fork into a worktree works. |
| The window's data | While a Helper runs, its own session row carries `helper: {parent, label, title}`, and the parent's `/api/awaited` lists it as a `helper` task. It is listed as completed after it ends, with brief, answer and cost. The page itself could not be driven: the browser extension timed out on the window's open event stream. Drawing is covered by `tests/helpers-2026-12-04.test.mjs`. |
| Esc | `notifications/cancelled` for a waiting call stops its Helper (`tests/helpers_http.rs`, against the real `imperatorium mcp`). **Checked live, 2026-12-04:** a background session called `helper_start` (Haiku, a slow count) through a test copy of the mod's MCP server and waited. Its turn was then interrupted through the sandbox's Stop, which goes through the mod, as the window's does. Claude Code cancelled the call, and the Helper stopped after 18 s: `stopped_because: the turn waiting for it was interrupted`, nothing queued. The mod's interrupt is Claude Code's own, as Esc's is; the key itself was not pressed, since a background session has no terminal. |

Spend for phase 2: about $0.30.

## Phase 3: the Relay, run through the sandbox dispatcher (2026-12-04)

- **The sentence.** "implement the new feature as described using claude opus 5.5 and then review with gpt-6.2 sol" read as task / Opus 5.5 on the login / GPT-6.2 Sol on OpenRouter / 2 rounds.
  - This found a resolver bug: Claude Code's catalog lists `opus` as "Opus 5.5" with no resolved id, so OpenRouter's `anthropic/claude-opus-5.5` tied with it.
  - The login now wins when one of its display names is the provider's model.
- **A real Relay:** Haiku implements `median()` with tests, GPT-6.2 Sol reviews, the check is `python test_median.py`, at most 2 rounds.

| Step | Result |
|---|---|
| Implement | Haiku wrote `median()` and `test_median.py` and committed (`1e31a93`). |
| Check 1 | Passed. |
| Review 1 | Changes: the sum of two large finite floats overflows to infinity. |
| Fix | Haiku halved before adding, added regression tests, and committed (`a2a40d8` and two more). |
| Check 2 | Passed. |
| Review 2 | Approved: "The earlier overflow finding is fixed … VERDICT: APPROVE". |

- **Outcome:** approved after 2 rounds, $0.19 for every step.
- **Permission prompts:** seven (heredoc writes, `sed`, `python`, `git commit`) parked and were answered through the sandbox's `/api/decide`, as the window would.

## Phase 5: reviewers scored on planted bugs (2026-12-05)

`imperatorium provider qualify openrouter --review` ran on the six models listed in Settings, against four cases: an off-by-one, an SQL injection, a wrong boundary, and one correct refactor.

| Model | Planted bugs found | False alarms | Cost |
|---|---|---|---|
| z-ai/glm-5.4 | 3/3 | 0 | $0.045 |
| moonshotai/kimi-k2.7-code | 3/3 | 0 | $0.017 |
| deepseek/deepseek-v4-pro-0813 | 3/3 | 0 | $0.018 |
| moonshotai/kimi-k3.1-pro | 3/3 | 0 | $0.023 |
| openai/gpt-6.2-sol | 3/3 | 0 | $0.058 |
| deepseek/deepseek-v4.1-flash | 3/3 | 0 | $0.004 |

- **The scoring works:** it reaches each model, gives the verdicts, grades them, and the pickers show "found 3/3 planted bugs".
- **These cases do not tell the models apart.** Every model found every bug. Bugs in a larger change, with more code around them, would be needed for that: a bug two functions away from the edit, a concurrency mistake, a wrong unit.
- The results are in the live `provider-openrouter-qualified.json`, under `review`.
- **A second run with two harder cases** (a broken contract, where `store.get` stops raising `KeyError` that `app.py` relies on; and a unit mix-up, `timeout_ms=30` for "30 seconds"): every model found all 5 planted bugs, with no false alarm, for about $0.30 in all. Telling these models apart needs bigger, real changes; the cases are kept as a regression check that a model reviews at all.

## The window in a real browser (persona Hana, 2026-12-05)

`personas/scenarios/hana-helpers.mjs` drives the real window in headless Chrome against a sandbox dispatcher and a simulated session. All five steps passed:

| Step | Result |
|---|---|
| A Relay sentence | The Plan Card appears in 0.1 s instead of the message being sent: Task / Builds: Opus (Claude) / Reviews: Haiku (Claude) / Rounds: up to 3, with Start Relay, Send as a message instead, Cancel. Cancel keeps the text. |
| An ordinary message | Sent with no card. |
| Stop All | The View menu's Stop All… asks first: Stop All, Cancel. |
| A Helper | Its row is in the tile's task list: "help · Haiku · plan check · failed" under Recently completed. The persona stub has no print mode, so it fails at once. |
| The Helper Block | An earlier run's screenshot shows the outcome delivered into the chat as a folded block: "HELPER Haiku (Claude) plan check failed h-39507e". |

The Chrome extension could not drive the window at all: it times out on the page's open event stream. Headless Chrome through the persona harness can.
