# Agent teams from one file (research, 2026-12-20)

Status: agreed and built 2026-12-20 as **constellations** (README
"Constellations: a set of agents from one file"). The user's decisions:

1. The name is **constellation** (not team, which is Claude Code's).
2. A led constellation's lead is **a new session**.
3. The file is **YAML**.
4. **No confirmation card**: people answer for their own files, and writing
   agents will be common enough that a card would be clicked through.

### Phase 0: the design questions, answered from the code

The spike was meant to answer three questions by running a team by hand.
Each turned out to be answered by code that already exists, so no real
models were run:

- **How a Claude member gets its instructions.** Helpers already pass
  `--append-system-prompt` on every turn, resumed turns included
  (`helpers::print_command`). A member is told its role in the same place:
  Claude Code's own system prompt stays, and the instructions come back
  every turn rather than living in a first message that compaction could
  summarise away. `--agent` would replace Claude Code's prompt and was not
  used.
- **Two writers in one folder.** Requests to a Helper already queue (one turn
  at a time per Helper). The dispatcher's own queue was extended: a request
  to a writing member waits while another writing member of its
  constellation has a turn running (`constellations_pump`).
- **Trust between members.** It needed no new setting. A Helper's owner acts
  directly (a member's owner is the lead session), and a Helper started with
  `serve` takes messages directly. `can_ask` is enforced where a member's
  short name is resolved (`requests::x_send`).

### What differs from the plan below

- **A session cannot start a led constellation.** Its lead is a new
  session, and `/api/new` already keeps starting sessions to the person. A
  file's lead could also name `permission_mode: bypassPermissions`, which
  would let a session in a stricter mode open one that never asks. The
  person starts led ones from the window or a terminal; a session may start
  a flow (its steps are Helpers, as a Relay's are).
- **A flow's check command follows the Relay's rule.** It runs unprompted,
  so one a session starts must be `check: project` or a command config.json
  lists. The person's starts run any. (Decision 4 was about writing agents,
  not unprompted commands.)
- **The Relay was not moved onto the flow engine.** The `build-review`
  template does what a Relay does, and the flow reuses the Relay's briefs,
  verdict and check. But moving `relay start`, its plain-words planner, its
  Plan Card and its tests onto the new engine changes nothing a person can
  see, and it puts a working feature at risk. That is deferred.
- **No Plan Card for "with constellation NAME"**: it starts at once
  (decision 4).
- **Members start on their first request**, not all at once when the
  constellation starts. An idle member costs nothing.

The research and the recommendation as written before the decisions follow.

The ask: developers arrange several agents with separate instructions. A
common example is an orchestrator that hands work to a coding agent, which
passes it to a review agent, while a test-writing agent writes the tests.
They want to declare the whole arrangement once, then load one file or run
one command to start every agent with its own instructions.

## Short answer

- **No standard exists across tools.** Two conventions have become common,
  and most tools now use one or both.
  1. **One agent per file: Markdown with YAML front matter.** `name`,
     `description`, `model` and `tools` go in the front matter, and the body is
     the instructions. Claude Code, GitHub Copilot, Gemini CLI and Kiro all
     use this shape. Codex uses one TOML file per agent. This is now the usual
     way to write *one* agent's instructions.
  2. **One file for the arrangement.** It comes in two styles:
     - *A delegation graph*: who may hand work to whom, with a model as the
       orchestrator deciding when. Docker Agent (`sub_agents`, `handoffs`),
       Google ADK (`sub_agents`), Copilot (`handoffs`) and Claude Managed
       Agents (`multiagent.subagents`) work this way.
     - *A workflow*: fixed steps, run in sequence or in parallel, with a
       review loop capped at N rounds and each step's output passed to the
       next. Kiro workflows (`*.workflow.yaml`), Microsoft Agent Framework's
       declarative workflows, ADK's Sequential/Parallel/Loop agents, Claude
       Code Workflows (JavaScript) and Imperatorium's own Relay work this way.
- **Claude Code itself has no file that declares a team.** Its agent teams
  are described in plain words at spawn time; a pre-written
  `~/.claude/teams/` or `.claude/teams/teams.json` is explicitly not read.
  Subagents and Workflows run inside one session, on Claude models only.
- **Imperatorium already has every runtime piece**: Helpers (named, serving,
  any model, own worktree), requests between sessions, the Relay, recipes,
  trust settings, guards, Stop All and the Map. What is missing is the
  declaration: one file that names the members and how they connect, and
  one command that starts them all.

**Recommendation:** a team file. It is YAML, takes its per-agent shape
from the conventions above, and can point to Claude Code's own
`.claude/agents/*.md` instead of copying them. It has two modes, *led* (an
orchestrator session) and *flow* (the Relay engine, generalised).
`imperatorium team start <file> "task"` starts it, and so do the window and
an MCP tool. Every member is a real session, which is the one thing no
in-process framework can offer.

## The landscape

### Claude Code and the Claude platform

| Mechanism | How it is declared | Runs as | Notes |
|---|---|---|---|
| Subagents | `.claude/agents/*.md` (project), `~/.claude/agents/`, plugin `agents/`, or `--agents '{json}'` for one session | In-process, each with its own context | Front matter: `name`, `description`, `tools`, `disallowedTools`, `model`, `permissionMode`, `maxTurns`, `skills`, `mcpServers`, `hooks`, `memory`, `background`, `effort`, `isolation: worktree`, `initialPrompt`, more. Claude models only. Nesting up to 3 levels deep by default. |
| Main session as an agent | `claude --agent <name>`, or `"agent"` in settings.json | The session itself | The agent's body *replaces* the default system prompt. `initialPrompt` makes its first turn. |
| Agent teams (experimental) | Plain words: "spawn 3 teammates..." A spawn prompt can name a subagent type | Separate Claude Code instances, a shared task list, mailboxes | No team file. One team per session, no nesting, the lead is fixed, and teammates take the lead's permission mode. Not available in `-p` or the SDK. |
| Workflows | JavaScript in `.claude/workflows/` (`meta`, `agent()`, `pipeline()`, `parallel()`, `phase()`), run as `/<name>` | In-process subagents, in the background | Deterministic. A per-stage model is supported. Whether `agent()` can take a named subagent definition is not in the docs I could read. No mid-run user input. |
| Plugins | Ship `agents/`, `workflows/`, `skills/`, hooks and `.mcp.json` together | — | One install brings a set of specialists plus the workflows that drive them. Still no team file. |
| Agent SDK | `agents: {name: AgentDefinition}` in code | In-process | Same fields as subagents. |
| Managed Agents (API, beta) | The lead agent's `multiagent` block lists `predefined_agents` by id (at most 20) | Session threads that share one sandbox | One level deep, at most 25 child threads. The closest thing Anthropic has to a declared team, but server-side and API-only. |

### Other tools

| Tool | Team declaration | Shape | Started by |
|---|---|---|---|
| **Docker Agent** (formerly cagent) | One YAML file: `agents:` map. Each agent has `model`, `description`, `instruction` or `instruction_file`, `sub_agents` (a blocking child task), `handoffs` (a peer graph, cycles allowed) and `toolsets`. Shared `models:` are referenced by key. An agent's `harness:` can be `claude-code`, `codex` or `opencode`. | Delegation graph | `docker agent run team.yaml`. Shared through any OCI registry (`docker agent share push`). |
| **Kiro workflows** | `.kiro/workflows/*.workflow.yaml` (or JSON). Nodes are `step` (agent + prompt), `sequence`, `parallel` (`joinPolicy`), `repeat` (`maxIterations` required, stop on a file, text or signal), `watch` and `include`. Agents are defined in `.kiro/agents/`. | Workflow | `/workflow run <name> --task "..."`. Each step is a fresh session, and output passes as `{{previous.output}}`. Limits: 50 steps, nesting depth 8. |
| **Google ADK Agent Config** | YAML per agent. `sub_agents: [{config_path: ...}]`. `LlmAgent`, `SequentialAgent`, `ParallelAgent` and `LoopAgent` are all available from config. Experimental. | Both | `adk run` / `adk web` |
| **Microsoft Agent Framework** | Declarative agents (YAML) plus declarative workflows 1.0 (July 2026): `kind: Workflow`, a `trigger` and `actions` (`InvokeAzureAgent`, `If`, loops, human input). Expressions use Power Fx. | Workflow | `WorkflowFactory().create_workflow_from_yaml_path()` |
| **CrewAI** | `agents.yaml` (role, goal, backstory) plus `tasks.yaml`. `Process.sequential` or `hierarchical`, with a manager agent or `manager_llm` set in Python. | Both | `crewai run` |
| **GitHub Copilot** | `.github/agents/*.agent.md` (also `~/.copilot/agents/`). `handoffs:` in the front matter chains agents, and the person approves each hand-off. | Delegation, with the person in the loop | Pick the agent. Handoffs are ignored by the cloud agent. |
| **Codex CLI** | `[agents.<role>]` in `config.toml` (`description`, `config_file`) or `.codex/agents/*.toml`. `max_threads` defaults to 6. | Delegation | Behind the `multi_agent` feature flag |
| **Gemini CLI** | `.gemini/agents/*.md`, Markdown with front matter. Extensions can ship agents. | Delegation, chosen by description or `@name` | `/agents` |
| **Open Agent Spec** (Oracle) | A framework-neutral JSON/YAML for Agents and Flows (`AgentNode` in a graph), with importers and exporters | Both | Runtimes per framework. Not widely adopted. |
| **Community** (dev-team, oh-my-claudecode, agents-config) | Plugins or generators over `.claude/agents/*.md`. agents-config writes one team definition out for Claude Code, Codex and OpenCode, and starts it as `claude --agent orchestrator`. | Led by an orchestrator prompt | A plugin install or a build script |

### What the field has settled on

1. **Instructions live in Markdown, and settings go in front matter.**
   Everyone reads `name`, `description`, `model` and `tools`, with the body as
   the prompt. A team file should accept this shape and point to existing
   files rather than invent another.
2. **The orchestrator chooses by `description`.** Docker, Gemini, Claude Code
   and ADK all route on it, so a good description matters more than any
   topology syntax.
3. **The two styles both survive.** People want a model to orchestrate when
   the work is open-ended, and fixed steps when it must be repeatable (Kiro's
   reason for workflows: "a reviewer evaluates the work without inheriting
   the coder's reasoning"). Microsoft and ADK offer both, and so should this.
4. **Loops always have a cap.** Kiro requires `maxIterations`, and Relay has
   `rounds` (two by default, at most five).
5. **Fresh context per step is the point.** A reviewer should not see the
   coder's reasoning. Imperatorium's Relay already reviews this way (a
   `diff` plus the coder's account taken as a claim).
6. **What every in-process framework lacks:** each member as a separate,
   visible, stoppable process, with its own model provider, its own
   checkout, approvals that reach the person, and a spend counted per member.
   Imperatorium already has all of that.

## What Imperatorium has today

| Need | Already built |
|---|---|
| A member with its own model and instructions | A Helper: `model` (any provider, through the name resolver), `brief`, `access` (`none`/`read`/`write`), `where` (`here`/`worktree`/`host:NAME`) |
| A member others can address by name | `start {name, serve, keep, fresh}` makes a shared Helper, which anyone can reach with `send {to: name}` |
| Members talking to each other | Requests between sessions: exact replies, receipts, no retargeting, a check that refuses a wait cycle |
| Fixed steps with a review loop | Relay: plan → implement → check → review (up to three reviewers in parallel) → fix, capped rounds |
| A saved arrangement | Relay recipes in `config.json`, and role templates in `<config home>/roles/` |
| Guards | Request depth 4, `per_root` 8, `per_target` 10, Helper budgets, `max_running`, `nesting` |
| Seeing and stopping it | The Map (Helpers, Relays and requests as cards and lines), Stop All, Stop Relay |
| Confirming before it runs | The Relay's Plan Card |

So the user's example can be done by hand today. A session told "start a
coder (opus, write), a tester (sonnet, write) and a reviewer (gpt-6.2 sol,
read) as named Helpers, then coordinate them" will do it, through the
Helpers skill. That approach (one instructions file per agent, with the
orchestrator starting the rest) is the one the question proposes, and its
weaknesses are why a file is worth having:

- It depends on the orchestrator model remembering the arrangement and
  every brief.
- Each run can come out differently: a different model, brief or access.
- The arrangement has no name of its own, so it can't be stopped as one
  unit, given one budget, shown as one group on the Map, or shared.
- Member-to-member requests fall under `cross_session.message` (propose by
  default), so the person confirms each one in Fleet.

## Recommendation: team files

### The file

One YAML file. Instructions can be inline, in a file, or a reference to a
Claude Code agent. That covers both "load a single file" and "reuse what I
already wrote".

```yaml
# .imperatorium/teams/build-test-review.yaml
name: build-test-review
description: Build a feature, write its tests, review both
inputs: [task]                    # {{task}} comes from the command line
budget_usd: 8                     # the whole team; members can have their own
where: worktree                   # one worktree for the team, from the current branch

lead: orchestrator                # led mode: this member drives the rest

agents:
  orchestrator:
    model: opus
    access: read
    can_ask: [coder, tester, reviewer]
    instructions: |
      You coordinate. Split {{task}} into steps. Send the coder one step at
      a time; when a step is committed, ask the tester for tests and the
      reviewer for a review of the diff since the team started. Send the
      coder the findings you accept. Stop when the reviewer approves and
      the tests pass, or after 3 rounds; then report.

  coder:
    agent: implementer            # .claude/agents/implementer.md (body + model + tools)
    access: write

  tester:
    model: sonnet
    access: write
    instructions_file: roles/tester.md   # relative to this file

  reviewer:
    model: gpt-6.2 sol            # any model the resolver knows, any provider
    access: read
    instructions: |
      Review the diff you are given for correctness. End with
      VERDICT: APPROVE or VERDICT: CHANGES and the findings.
```

Flow mode replaces `lead` with `flow`. That is the Relay engine with a
general step list instead of its fixed one:

```yaml
flow:
  - step: coder
    prompt: "{{task}}"
  - parallel:
      - step: tester
        prompt: "Write tests for what the coder built: {{coder.output}}"
      - step: reviewer
        attach: [diff:start]
  - review_loop:                  # the Relay's fix → check → review, generalised
      fixer: coder
      reviewers: [reviewer]
      check: project              # relay.checks for this project
      rounds: 3
```

Keep the flow vocabulary small: `step`, `parallel` and `review_loop` (plus
`check`). Kiro and Microsoft show where a general language leads (stop
conditions, expressions, Power Fx). The Relay's fixed loop has been enough so
far. Add `repeat`/`until` only when a real team needs it.

**Field meanings come from what exists.** `model`, `access` and `where`
mean what they mean for a Helper, and so do `budget_usd`, `brief` and
`attach`. `agent:` reads Claude Code's own definition: the body becomes the
instructions, and `model`, `tools`, `disallowedTools` and `effort` carry
over. Its `permissionMode` does not: `access` governs, as for every Helper.
Agents are looked up in `.claude/agents/`, then `~/.claude/agents/`, then
plugin agents, as Claude Code itself does.

**Where team files live:** `.imperatorium/teams/` in a project, and
`<config home>/teams/` for the person. A path given on the command line
also works. Don't write into `.claude/`, which is Claude Code's.

### Starting one

- `imperatorium team start build-test-review "add CSV export"`, or with a
  path. `team list | show | stop`, as for `relay`.
- **From the prompt box:** "add CSV export with team build-test-review"
  brings up a Plan Card that lists the members, models, access and budget,
  as a Relay does today.
- **From a session:** a `team` tool in `imperatorium mcp`, and a paragraph in
  the Helpers skill.
- **In the window:** New Session > From team…, and the team as one group
  card on the Map, with Stop Team.
- `imperatorium team new` writes the built-in templates into
  `.imperatorium/teams/` to edit: `build-review` (today's Relay),
  `build-test-review`, `plan-build-review` and `council` (parallel reviewers
  plus an aggregator).

### How it runs

- **Members are Helpers.** Named and serving, with `keep` set for led mode. A
  writing member gets the team's worktree. The model resolver, provider
  profiles, budgets and approvals parked in the window all apply unchanged.
- **In led mode, the lead is a session of its own** (a tile the person can
  talk to), so the team keeps going when the window or terminal that
  started it is closed. Its brief has the instructions plus a generated
  roster: each member's name, description and how to `send` to it. That
  roster is what Docker and ADK give their orchestrators from `description`.
- **Team-scoped trust.** A member's `can_ask` list turns into `direct` for
  exactly those targets, for the team's lifetime. This follows the existing
  rule that a session's own Helpers are always direct. Everyone outside the
  team keeps the person's settings. `can_ask` is also the delegation graph,
  so the Map draws it before any request is made.
- **Guards** take the team into account: `per_root` counts the team's open
  requests, the team's `budget_usd` stops every member, and Stop Team is Stop
  All on each of them.
- **The outcome** comes back into the starting session (when there is one)
  as a folded block, as a Relay's does.

### What needs care

1. **A project's team file is untrusted input.** A cloned repo could ship a
   team that writes, or one with a `check` that runs commands. Use the rule
   the Relay already has: a session may start only checks that `config.json`
   lists. Then add this: a team started by a session (not the person) gets
   its Plan Card in Fleet when any member has `write` access or a gateway
   model, and the first run of a project file is always confirmed.
2. **Two writers in one worktree.** The coder and tester editing at the same
   time collide. Default: a writing member waits for the team's other
   writer to finish its turn (in flow mode the order already ensures this;
   in led mode the dispatcher queues the second writer's request). Or give a
   member `where: worktree` of its own, and the lead merges.
3. **How a Claude member gets its instructions.** `--agent` replaces Claude
   Code's system prompt (that suits a reviewer but not a coder).
   `--append-system-prompt` keeps the default prompt, and a brief as the
   first turn is what Helpers do now. The spike should compare them.
4. **Naming.** "Team" clashes with Claude Code's agent teams and teammates,
   which the Map already draws ("idle teammates"). Alternatives: *crew*
   (CrewAI and Kiro Crew use it), or *cohort*. The person decides.
5. **Parsing.** The crate has only `serde_json`. `serde_yaml` is no longer
   maintained, so pick a maintained YAML crate, or accept TOML (as Codex
   does) and JSON. YAML is what people will copy from the other tools.
6. **No compatibility promise yet.** Version the file (`version: 1`) from
   the start.

### What to leave out (for now)

- **Other agent CLIs as members** (Codex, Gemini CLI, OpenCode). Docker
  Agent's `harness:` shows it can be done, but the cross-session plan scoped
  Imperatorium to Claude Code sessions, and non-Claude *models* already come
  through providers.
- **A2A and remote agent cards.** A remote host member is `where:
  host:NAME`, which is enough.
- **Exporting to Claude Code** (`team export --claude`, writing
  `.claude/agents/*.md` plus a Workflow for an all-Claude in-process
  version). It might be worth doing later for teams that don't need
  separate sessions. It is cheap to add once the file exists.
- **A visual editor.** A text file plus the Plan Card are enough to start.

## Suggested phases

| Phase | Scope | Done when |
|---|---|---|
| 0. Spike | Run `build-test-review` by hand with today's Helpers: a lead session briefed with a roster, three named serving Helpers. Record each friction: trust prompts, two writers, the instruction mechanism (point 3), cost. | A list of what the file and runtime must solve, with numbers |
| 1. Led teams | The file (members, `agent:` import, `instructions_file`, `can_ask`, team budget), `team start/list/show/stop`, team-scoped trust, Plan Card, a Map group card, the `team` MCP tool and skill paragraph | The user's example runs from one command and stops as one unit |
| 2. Flow teams | `flow` with `step`, `parallel` and `review_loop` on the Relay engine. Relay and recipes become built-in team files, and `relay start` keeps working as a shorthand. | Today's Relay tests pass when the Relay is run as a team |
| 3. Window and templates | New Session > From team, `team new`, validation messages in the window | A person who has never written one can start a template team from the window |

## Questions for the person

1. The name: team, crew, cohort, or another?
2. Led mode: is the lead a new session (recommended), or the session or
   terminal that started it?
3. YAML (recommended), TOML, or both?
4. Should a project's team file with `write` members ever start without a
   Plan Card?

## Sources

Claude: [subagents](https://code.claude.com/docs/en/sub-agents) ·
[agent teams](https://code.claude.com/docs/en/agent-teams) ·
[workflows](https://code.claude.com/docs/en/workflows) ·
[plugin components](https://code.claude.com/docs/en/plugins/components) ·
[Agent SDK subagents](https://code.claude.com/docs/en/agent-sdk/subagents) ·
[Managed Agents multiagent](https://platform.claude.com/docs/en/managed-agents/multiagent-orchestration)

Others: [Docker Agent config](https://docs.docker.com/ai/docker-agent/reference/config/) ·
[Docker Agent agents](https://docs.docker.com/ai/docker-agent/configuration/agents/) ·
[Kiro workflows](https://kiro.dev/blog/introducing-workflows/) ·
[Kiro Crew (InfoQ)](https://infoq.com/news/2026/08/kiro-crew-coding-agents) ·
[ADK Agent Config](https://adk.dev/agents/config/) ·
[ADK multi-agent](https://adk.dev/agents/multi-agents) ·
[MS declarative workflows 1.0](https://devblogs.microsoft.com/agent-framework/move-agent-orchestration-workflows-out-of-code-with-agent-framework-declarative-workflows-1-0/) ·
[MS declarative agents](https://learn.microsoft.com/agent-framework/agents/declarative) ·
[CrewAI hierarchical process](https://docs.crewai.com/en/learn/hierarchical-process) ·
[Copilot custom agents](https://docs.github.com/en/copilot/concepts/agents/copilot-cli/about-custom-agents) ·
[VS Code custom agents](https://code.visualstudio.com/docs/copilot/customization/custom-agents) ·
[Codex subagents](https://developers.openai.com/codex/subagents) ·
[Gemini CLI subagents](https://geminicli.com/docs/core/subagents) ·
[OpenAI Agents SDK orchestration](https://developers.openai.com/api/docs/guides/agents/orchestration) ·
[Open Agent Spec](https://arxiv.org/abs/2510.04173) ·
[agents-config](https://github.com/jdgarita/agents-config) ·
[dev-team](https://github.com/TheTylerCampbell/dev-team) ·
[oh-my-claudecode](https://github.com/yeachan-heo/oh-my-claudecode)

Not verified: whether a Claude Code Workflow's `agent()` can run a named
subagent definition (only a third-party article says so), and whether
CrewAI can declare its manager in YAML.
