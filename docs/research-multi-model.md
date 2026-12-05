# Research: one task, several models

> **Status 2026-12-05:** phases 0-5 are built (Helpers, the Relay, parallel reviewers and Helpers, recipes, the planner, reviewer scores) on branch `helpers` and checked through a sandbox dispatcher: read-only and writing Helpers, `fork`, the window and Settings; see [helpers-spike.md](helpers-spike.md). Remote hosts are deferred (ROADMAP.md). Limits are off unless set, and Esc stops a Helper the turn waits on (user decisions). Not deployed yet.

2026-12-04. This answers a request from users of the OpenRouter feature: a task should be able to use more than one model. Two example requests:

> implement the new feature as described using claude opus 5.5 and then review with gpt-6.2 sol

> have this plan reviewed by gpt-6.2 sol

Users expect what herdr can do. Neither herdr nor any of its components is to be used. This note covers:
- how herdr and similar tools do it;
- what Claude Code itself offers;
- what Imperatorium already has;
- a plan.

**Revision 2026-12-04 (same day).** The first draft centred on a review pipeline that hands off through git. The user pointed out that herdr covers more than that: a plan that exists only in the conversation can be reviewed too. That is right. The core of this plan is now the general primitive, a **Helper**: any session can start another model, give it what it needs, and get the answer back into its own conversation. The pipeline, the **Relay**, is now a second layer built on top of Helpers.

**Method:**
- One pass over the codebase: the launch paths, providers, the Fleet watches, worktrees, `imperatorium mcp`, `provider qualify`.
- Our own herdr gap analysis and hc spike (the `herdr` branch: `docs/herdr-gap-analysis.md`, `docs/hc-spike.md`).
- herdr's docs: [agent skill](https://herdr.dev/tui/docs/agent-skill/), [agent automation](https://herdr.dev/tui/docs/agent-automation/), [socket API](https://herdr.dev/tui/docs/socket-api/), [landing page](https://herdr.dev).
- Claude Code's docs, read 2026-12-04.
- Web research on comparable tools.

Nothing was run for this note; Phase 0 is the spike. Claims marked *(unverified)* come from a single secondary source.

## What herdr does, and what its users expect

**herdr is a set of building blocks, not a pipeline.** An agent running in a herdr pane can:
- **Start another agent of any kind**, with model flags passed straight through:
  - `herdr agent start reviewer --kind codex --pane P -- -m gpt-5.4`
  - or `hc run --bg codex "…"`
- **Prompt it, and wait until it settles:** `agent prompt --wait`, `agent wait --until idle|blocked`.
- **Read its answer back:** `agent read --source recent-unwrapped`. Alternatively, the child is told to write the answer to a file and reply with the path.
- **Get the report delivered into its own input:** "When the helper finishes, its report shows up in your agent's input" (herdr.dev, as `<hc from="t3 reviewer">`; landing page only, not in the reference docs).
- **Steer the child, stop it, or run it on another machine** (`hc send`, `--on`).

Every agent learns this from herdr's agent skill.

**How the conversation reaches the other model.** herdr itself copies nothing from the parent's transcript:
- `agent prompt` types text into the child's terminal.
- The child gets only what the **parent agent writes** into that prompt, or the files it points to.

So with "have this plan reviewed by gpt-6.2 sol", it is the parent model that copies or summarises the plan into the child's prompt. It then waits and reads the review. The user's understanding is right about the effect: the part of the conversation that matters does reach the other model. herdr's role is only transport. The calling agent chooses what to pass, writes it, and handles the reply.

**Why that matters for Imperatorium.** herdr is general because the *agent* composes the work. Any sentence that a model can turn into "start X with this brief, wait, read the answer" works. herdr doesn't parse sentences at all. Users of herdr will expect at least the following:

| Use | Example | What it needs |
|---|---|---|
| Review a plan or an idea that is only in the conversation | "have this plan reviewed by gpt-6.2 sol" | Pass text from the conversation. The reply comes back into it. |
| Review code changes | "then review with gpt-6.2 sol" | Pass a diff, or the repository and a base. Read-only. |
| Second opinion on a diagnosis | "ask gemini why this test is flaky" | A brief, read access, the answer back. |
| Delegate a subtask to another (cheaper) model | "have kimi write the tests for this" | A helper that **writes**, preferably in its own worktree. |
| Consensus | "ask gpt and gemini, compare" | Several helpers in parallel, joined. |
| Competing attempts | "try it with opus and with glm, keep the better one" | Writing helpers in separate worktrees. |
| Pipelines | "implement with opus, review with gpt, fix, re-review" | The above in a loop with a verdict. |
| On another machine | `hc run --on host` | Imperatorium's remote hosts. |

My first draft covered only the code-review row and the pipeline row. The rest need the primitive.

## Verdict

**Build Helpers first: child sessions on any model, started by a session through `imperatorium mcp` and taught by a skill.** That is the herdr model, on Imperatorium's existing parts:
- Each Helper is its own Claude Code process on its own provider profile. Claude Code picks the provider once per process, so a subscription Opus session can't call GPT any other way.
- The calling agent writes the brief, as in herdr.
- Imperatorium can also **attach exact material**, so the brief doesn't have to be a paraphrase. Examples: the last plan, the last reply, files, a diff, or the whole conversation.
- The answer comes back as the tool's result. If the Helper takes longer, the answer is delivered into the parent session's input when it is done, which matches herdr's report in your agent's input.
- Every Helper is a visible tile under its parent. Its permission prompts park in the window, and its cost is counted.

**Then build the Relay on Helpers.** A Relay is a deterministic pipeline (implement → check → review → fix, a bounded number of rounds), started from the window or the CLI. It is for runs that should not depend on a model remembering the next step, and for unattended work.

**What not to build:**
- **A single all-OpenRouter session with GPT subagents.** It bills Opus per token instead of the subscription, and OpenRouter ids are not documented as a subagent `model`.
- **A chat-completions "second opinion" call in the PAL/Zen style.** The other model couldn't read the repository or run anything.
- **Parsing sentences in the window as the main mechanism.** The calling model is the parser, as in herdr. The window's own parsing is limited to the Relay's plan card.

## Helpers

### The tools (in `imperatorium mcp`, available to every session)

| Tool | What it does |
|---|---|
| `helper_start {model, brief, attach?, access?, where?, name?, budget?, wait?}` | Starts a Helper and returns its handle. With `wait` (seconds) it also blocks up to that long and returns the answer if it finished. |
| `helper_wait {id, seconds}` | Blocks until the Helper settles (done, failed, or waiting for the person) or the time runs out. |
| `helper_result {id}` | The final answer, the cost, and the session id. Long answers come back as a file path plus the first part. |
| `helper_send {id, text}` | A follow-up to a Helper that is still open ("what about the migration?"). |
| `helper_stop {id}` | Stops it. |
| `helper_list` | Lists the caller's Helpers. |

- **`model`** goes through the resolver (below).
- **The answer comes back marked as data**, as `conversation_tail` already is: it came from a model that read things.

**`attach`: exact material the dispatcher adds, so the parent doesn't paraphrase it.**

| Value | What the Helper gets |
|---|---|
| `last_plan` | The parent's most recent plan, from its transcript (the ExitPlanMode input; where Claude Code keeps plans is a Phase 0 question). |
| `last_reply` | The parent's last assistant reply. |
| `turns:N` | The last N turns, rendered as text by `conversation.rs`, with tool output cut down. |
| `files:[…]` | Paths. The Helper reads them itself if it has access; otherwise their text is included. |
| `diff:BASE` | `git diff BASE` of the parent's folder, uncommitted changes included. |
| `fork` | **The whole conversation:** the parent's session forked onto the Helper's model (`--resume … --fork-session`, through `providers::api_safe_transcript` when it crosses providers). |

`fork` costs the full context at that model's price, and the Helper sees the parent's reasoning. It suits "continue this thinking on another model". It is a poor fit for independent review, and the skill says so.

Attachments are written to `<state>/helpers/<id>/` and named in the brief, so they don't swell the command line.

**`access`: what the Helper may do.**

| Value | Meaning |
|---|---|
| `none` | Answer from the brief alone. No tools. The cheapest. |
| `read` | **The default.** Read, Grep, Glob, and read-only git plus the project's check command. Edit, Write, NotebookEdit and web tools are disallowed. |
| `write` | Ordinary tools in an explicit mode (`acceptEdits`, never an inherited bypass). |

**`where`: which folder the Helper runs in.**
- `here`, the parent's folder, is the default for `none` and `read`.
- `worktree`, a new worktree from the parent's branch, is the default for `write`, so two models never edit the same checkout at once. `write` in `here` must be asked for explicitly, and the tool says why it's risky.
- `host:NAME` runs it on a remote host, as background dispatch does today.

**How a Helper runs:**
- `none` and `read`, unless `wait` is 0, run in print mode (`claude -p --output-format json`) with the profile's `--settings`.
  - The session is kept, so `helper_send` resumes it, and it can be opened from History or its tile.
- `write` runs as `claude --bg`, an ordinary tile. Its permission prompts park in the window as today.

### Where the answer goes

- **If it finishes within `wait`:** it is the tool's result. The parent reads it and goes on in the same turn ("GPT says the plan misses the rollback step…").
- **If it doesn't:** the parent gets the handle and can end its turn. When the Helper settles, the dispatcher queues a note into the **parent's** input through the existing queue and inbox delivery. That is the same path Fleet's `queue_prompt` uses, framed as coming from a Helper, never as the person.
  - The note looks like: `[Helper r-3f gpt-6.2-sol finished: review of the plan, $0.12] <answer, or the file it is in>`.
  - It arrives at the end of the current turn, or at once if the session is idle, and **starts a turn by itself** (user decision, 2026-12-04: work should go on without the person).
- **If the Helper waits for the person** (a parked permission, or a question it asked), the parent is told so. It is never asked to answer for the person.
- **In the window,** the Helper's tile sits under its parent's tile. The parent's conversation shows the Helper's start and its answer as one folded block, with the model, cost and a link to the Helper's own conversation.

### The skill

A `/helpers` skill, shipped with the MCP server, teaches any session:
- **When to use which `attach`.** For example, `last_plan` for "review this plan", `diff` for code review, and `fork` only when asked to continue the thinking.
- **To use `read` access unless asked to change code.**
- **To treat the answer as an opinion to weigh, not orders.**
- **Not to pick the same model as itself for a review.**
- **How to name models.**

With the skill in place, both example sentences work as typed, in the terminal or in Imperatorium's window:
- **"have this plan reviewed by gpt-6.2 sol":** `helper_start {model: "gpt-6.2 sol", attach: ["last_plan"], access: "read", brief: "Review this plan for …", wait: 300}`.
- **"implement … using opus and then review with gpt-6.2 sol":** said to an Opus session, it implements, then calls `helper_start {attach: ["diff:<base>"], access: "read"}`, then fixes what it accepts. If the session is not on Opus, the skill tells it to say so rather than pretend. Starting the right model first is what the Relay and the window are for.

### Naming the models

The resolver turns words into a profile and a model id:
- **It normalises the name:** lowercase, vendor prefix dropped, punctuation and spaces folded. "claude opus 5.5" becomes `claude-opus-5-5`, and "gpt-6.2 sol" becomes `openai/gpt-6.2-sol`.
- **It searches the Claude catalog and every enabled profile's whole cached list,** not just the models picked in Settings. `providers::owner_of` searches only the picked ones; the resolver widens that and leaves `owner_of` as it is.
- **Claude models go to the subscription** unless a provider is named.
- **Unqualified models are allowed and marked "untested".**
- **Ambiguous or unknown names are refused with the candidates**, so the calling model or the person can choose. Nothing is guessed.

### Guards

- **On by default** (user decision, 2026-12-04). `helpers.enabled: false` in config.json turns it off; a Settings switch comes with the window work.
- **Limits:** per Helper (dollars), per parent session per day, and how many at once. All are **off unless the person sets them** (user decision, 2026-12-04: someone working with an agent does not expect a spend limit they never set).
- **Budgets are enforced by the dispatcher from its own pricing.** Claude Code's cost figure is unknown for gateway models, and in the spike it was more than 2x off. The dispatcher stops a Helper at its cap. `--max-budget-usd` is a second fence on Claude-model Helpers only.
- **Every step passes `--permission-mode` explicitly,** so the person's `defaultMode: bypassPermissions` never reaches a Helper.
- **Data:**
  - A gateway Helper sends what it reads to that provider.
  - The per-project setting `helpers.allow_gateway` can forbid it.
  - `attach` content is written to the Helper's own folder only.
- **Nesting:** a Helper can't start Helpers (depth 1), unless that is set.
- **Lifetime:** Helpers stop when their parent closes, unless started with `outlive`. herdr does the same.
- **Why a writing Helper is acceptable here.** The super-agent research kept the fleet overseer to proposals because it would act on *other* sessions. A Helper is the parent's own child, like a subagent: visible, budgeted, with its approvals parked for the person. A session in bypass could already run `claude` from Bash. Helpers make that visible and counted.

## Relay (the pipeline layer)

A Relay is one task run as steps, each step being a Helper with a role:

```
implement → check? → review → (fix → check? → review) × N
```

It is started from the window or the CLI, and nothing depends on a model remembering the next step.

- **Roles** are Markdown templates with front matter. The defaults are embedded in the binary, and a person can override one in `<config home>/roles/`.

| Role | Access and where | Output |
|---|---|---|
| implement | `write` | The final reply, with a "For the reviewer" section. |
| check | A command, no model | The exit code and the tail of the log. |
| review | `read`, with `diff` attached | `--json-schema` verdict: `approve\|changes` plus findings (severity, file, line). |
| fix | Resumes the implement step's session | The final reply. |
| plan | `read` | The plan text. |

- **Hand-off:** snapshot trees made with a temporary index (`git add -A && git write-tree`), so uncommitted work is included without touching the person's branch. Round 1 gets `diff-1.patch`, later rounds get `revise-N.patch`, and each review is kept as `review-N.json`.
- **The fixer** gets the findings framed as a reviewer's claims to verify. Rejections, with reasons, go to the next review.
- **Outcomes:** `approved`, `unresolved` (the round cap reached, findings shown, the person decides), `failed`, `over_budget` and `stopped`.
- **Starting one:**
  - From the prompt box: routing phrases ("using X", "then review with Y", "up to N rounds") bring up a **Plan Card** to confirm. Text without them dispatches as today.
  - From an existing session: step 1 runs in that session, so "as described" keeps its context, after a model switch if needed.
  - `imperatorium relay start --implement opus --review gpt-6.2-sol "task"`.
- **In the window:**
  - a **Relay Card** in the sidebar, grouping its step tiles;
  - a **Relay Pane** with the findings, the accepted and rejected lists, check logs, the cost per step and provider, and "One more round";
  - notifications through the existing paths;
  - the worktree in the Worktrees tab for merge or PR.

New names go into `docs/ui-names.md` in the same change.

## What Imperatorium already has

| Need | Already there |
|---|---|
| Run on any model | Provider profiles, `--settings` on every launch path, resume, fork and switch carrying a profile. |
| Writing child, visible | `background::start`, tiles, parked permissions. |
| Read-only child with an answer | Print mode, as in `print_fork` and `qualify.rs`. Claude Code also has `--json-schema`, `--tools`, `--disallowedTools`, `--max-turns`, `--append-system-prompt-file`. |
| The whole conversation on another model | `print_fork` (`--fork-session`), `providers::api_safe_transcript`. |
| Exact pieces of a conversation | `conversation.rs` (items, turns, tool calls), the transcript readers. |
| Deliver an answer into a session | The queue and inbox delivery, Fleet's `queue_prompt` framing. |
| Knowing a child finished | `fleet::evaluate` "finishes", `claude agents --json` `state`, the Stop hook's `last_assistant_message`. |
| Worktrees | `changes::make_worktree`, `worktree_diff`, merge, PR and discard. |
| Agent-facing tools | `imperatorium mcp`. |
| Cost per child | `costs.rs` at the real host's price. |
| Remote | Remote hosts with profiles and key through the tunnel. |
| Measuring models | `provider qualify`. |

## Plan

**Phase 0: spike (about a day, a dollar or two).**
- **Setup:** scratch trusted repositories, endpoints pointed at a fake dispatcher, `CLAUDE*` and `IMPERATORIUM*` stripped, one run at a time.
- **Questions:**
  1. Where does Claude Code keep a plan (the ExitPlanMode input in the transcript, or a plans folder), so `last_plan` is exact?
  2. Does `--json-schema` return `structured_output` on OpenRouter models (GPT-6.2 Sol, Kimi, GLM)? Fallback: a `VERDICT:` line.
  3. Do `--tools` and `--disallowedTools` with an explicit mode keep a `read` Helper read-only under the person's bypass default?
  4. How long can an MCP tool call block before Claude Code gives up (`MCP_TOOL_TIMEOUT`, its default)? This sets `wait`'s ceiling.
  5. A note queued into a parent that is mid-turn or idle: does it arrive once, framed right, and start a turn when idle?
  6. Does resuming a print-mode Helper for `helper_send` continue the same session?
  7. Does a `--bg` session's Stop hook carry `last_assistant_message`? Do snapshot trees with a temporary index work with Windows git?
  8. The two example sentences end to end, by hand, with the skill text as a prompt: is the result worth it?
- **Output:** `docs/helpers-spike.md`, and changes to this note.

**Phase 1: Helpers, read-only.**
- **Pure (`helpers.rs`):** the resolver, `attach` rendering (`last_plan`, `last_reply`, `turns`, `files`, `diff`), the brief layout, and caps and budget arithmetic.
- **Dispatcher (`server/helpers.rs`):** print-mode runner shared with `print_fork` and `qualify.rs`, parent and child links in the store, stopping at the budget, delivery into the parent, and helper events.
- **API and CLI:**
  - `POST /api/helper`, `GET /api/helpers`, `POST /api/helper/{send,stop}`.
  - `imperatorium helper start|wait|result|list|stop`, so scripts and other harnesses can use it too.
- **MCP and skill:** the MCP tools, the `/helpers` skill, and the Settings switch and caps.
- **Tests:**
  - Unit tests: the resolver with both example phrasings, ambiguity and same-model warnings; `attach` from recorded transcripts in the corpus; caps.
  - `fakecli`: the flags (`--settings`, explicit mode, read-only tools).
  - A twin run: a stand-in claude as the Helper, and a parent receiving the delivered note.
  - The MCP round trip against a sandbox dispatcher.

**Phase 2: Helpers that write, fork and run elsewhere.**
- `access: write` as `--bg` in a new worktree.
- `attach: fork`.
- `where: host:NAME`.
- Child tiles nested under the parent, and the folded Helper block in the parent's conversation.
- Lifetime with the parent.
- **Tests:** node tests for the nesting; a persona scenario with a simulated parent and Helper.

**Phase 3: Relay.**
- Roles, the step machine, snapshots, verdicts and rounds, built on Helpers.
- The Plan Card in the prompt box, the Relay Card and Relay Pane, and `imperatorium relay`.
- **Tests:** a state-machine unit test for every outcome; a twin run of implement → changes → fix → approve; the persona scenario.

**Phase 4: more.**
- Parallel Helpers with a join (`helper_wait` on several), for consensus and competing attempts.
- Two reviewers from different vendors in a Relay, findings merged.
- Named recipes.
- A Haiku planner behind the Plan Card for wording the routing phrases miss.

**Phase 5: qualify reviewers.**
- `provider qualify --review`: repositories with planted bugs, each model's recall and false alarms as a reviewer.
- Pickers show "found 4/5 planted bugs".
- This gives people their own numbers for choosing a reviewer.

**Roadmap:** agreed 2026-12-04; rows "Helpers: sessions start other models" and "Relay: multi-model pipelines".

## Decisions (2026-12-04, the user)

1. Helpers are **on by default**, within the caps.
2. A late answer **starts a turn in the parent by itself**, as herdr does.
3. The feature is wanted whatever the evidence on cross-vendor review; users have been consulted.
4. Work is on branch `helpers`.

## Sources

**herdr:**
- [Agent skill](https://herdr.dev/tui/docs/agent-skill/) · [Agent automation](https://herdr.dev/tui/docs/agent-automation/) ("`agent prompt` submits text plus encoded Enter"; `--kind`; arguments after `--` passed unchanged; `agent read`; "write it as Markdown in a temporary directory and reply only with the file path") · [Socket API](https://herdr.dev/tui/docs/socket-api/) · [herdr.dev](https://herdr.dev) (helper report "shows up in your agent's input").
- Our own: `docs/herdr-gap-analysis.md` rows C1–C8 and `docs/hc-spike.md` on the `herdr` branch.
- Add-ons: [herdr-workflow](https://github.com/henrywang/herdr-workflow) · [herdr-flow](https://github.com/mohaphez/herdr-flow) · [herdr-dagr](https://github.com/aemrebarut/herdr-dagr/blob/main/CONTRACT.md).

**Claude Code (read 2026-12-04):**
- [Subagents](https://code.claude.com/docs/en/sub-agents) · [Agent teams](https://code.claude.com/docs/en/agent-teams) · [Headless](https://code.claude.com/docs/en/headless) · [CLI reference](https://code.claude.com/docs/en/cli-reference).
- [Hooks](https://code.claude.com/docs/en/hooks) · [Cross-session messaging](https://code.claude.com/docs/en/cross-session-messaging) · [Agent view](https://code.claude.com/docs/en/agent-view).
- [Plugins](https://code.claude.com/docs/en/plugins/components) · [Workflows](https://code.claude.com/docs/en/workflows) · [Model config](https://code.claude.com/docs/en/model-config) · [LLM gateway](https://code.claude.com/docs/en/llm-gateway).

**Comparable tools:** [PAL MCP](https://github.com/BeehiveInnovations/pal-mcp-server) (`clink`, `consensus`) · [Codex plugin for Claude Code](https://github.com/openai/codex-plugin-cc) · [Amp oracle](https://ampcode.com/news/oracle) · [Aider architect mode](https://aider.chat/docs/usage/modes.html).

**Evidence:** [Greptile](https://www.greptile.com/blog/model-inversion) (vendor data) · [Zenodo 20519585](https://zenodo.org/records/20519585) · [arXiv 2610.01471](https://arxiv.org/pdf/2610.01471).

**Earlier notes:** [research-openrouter.md](research-openrouter.md) · [openrouter-spike.md](openrouter-spike.md) · [print-mode-spike.md](print-mode-spike.md) · [research-super-agent.md](research-super-agent.md).
