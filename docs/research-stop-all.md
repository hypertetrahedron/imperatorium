# Research: "Stop all" for a session

2026-12-05. This answers a ROADMAP item the user added on 2026-12-04. When a person presses Esc, they may expect everything their session has going to stop, not only the turn. That includes the Helpers it waits on, its background shells and subagents, and its teammates. What can Imperatorium reach, and what should "Stop all" do?

**Method:**
- Claude Code's docs, read 2026-12-04: interactive mode, tools reference, subagents, agent teams, workflows and MCP.
- The mod API's type definitions (`mod/imperatorium/.claude-plugin/types`).
- The dispatcher's own code.
- One live spike in a sandbox dispatcher (below).

## What Claude Code does today

| Running work | Esc | How it is stopped otherwise |
|---|---|---|
| The turn and its foreground tools, including a foreground subagent | Stops | n/a |
| Background shells, background subagents, monitors | Keep running; results arrive later | `/tasks` `x`; the `TaskStop` tool; Ctrl+X Ctrl+K (background subagents only) |
| Teammates (agent teams) | Keep running | `x` on the teammate; `TaskStop`; ask the lead |
| An MCP call moved to the background after 2 minutes | Not documented | `/tasks` `x` cancels the call |
| Workflows | Not documented | `/workflows` `x` |
| Session exit | Shells killed; background MCP calls lost; stdio MCP servers stopped | n/a |

**There is no single "stop everything" key.**

## What Imperatorium can reach

| What | Reachable today | How |
|---|---|---|
| The turn | Yes | The mod's `$.turn.abort` (the window's Stop), or Esc pressed in its console |
| The session's Helpers and Relays | Yes | `helper_stop` and `relay_stop`. They are the dispatcher's own children. |
| Background shells, subagents, monitors, teammates | **Yes, through the mod (new)** | `$.tool.call({tool: "TaskStop", task_id})`. It is the same call the model makes, run by the mod with no model turn. |
| Their task ids | Yes | The dispatcher already lists them per session from the transcript (`/api/awaited`, the tile's task list) |
| Processes a shell left behind | Yes | `procs::details` and kill, beneath the session's own process (the window's process view) |
| A background session as a whole | Yes | `claude stop` (ends the session) |
| A session without the mod | Partly | Esc and Ctrl+X Ctrl+K typed into its console (terminal sessions on this machine); else a queued request to the model |

### The spike (2026-12-05, sandbox dispatcher)

1. **Setup.** A `claude --bg` session (Haiku, Claude Code 2.1.336) loaded this repository's mod, with a new `task_stop` op that calls `$.tool.call({tool: "TaskStop", task_id})`. It started `sleep 900` as a background Bash task. The dispatcher listed it as task `bv9elia9e`.
2. **The stop.** `POST /api/session/op {op: "task_stop", args: {task_id: "bv9elia9e"}}` was sent from the sandbox's window origin.
3. **What the mod answered:** `{"message": "Successfully stopped task: bv9elia9e (sleep 900)", "task_type": "local_bash"}`.
4. **The process** `sleep.exe` was gone.
5. **No turn started.** The session stayed idle.
6. **The transcript did not record the stop.** The tile's task list, which reads the transcript, kept showing the shell as running. Stop all must therefore remember what it stopped and say so itself, until Claude Code writes something.
7. **Not run:** stopping a running background subagent, a teammate or a monitor. `TaskStop`'s own description says it takes background tasks, agent ids, teammate ids and names, so the same op should cover them. A running subagent was not available in the spike: the harness refused its foreground `sleep`.
8. **Permission check.** `$.tool.call` goes through it without a dialog. `TaskStop` passed it in `default` mode. An organisation's ask rule on `TaskStop` would make it fail, and the op then reports the refusal.

## Proposal

**One action, "Stop all", for a session.** In order:
1. **The turn**, as Stop does now: the mod's `$.turn.abort`, or Esc in the console.
2. **Its Helpers and Relays**, in this dispatcher. A Helper's own background tasks end with it.
3. **Every background task the session has**, each with the mod's `task_stop` op: shells, subagents, monitors, teammates and workflows, by the ids the task list already has. Each one stopped is remembered, so the task list shows it as "stopped (Stop all)" at once.
4. **What a shell left behind.** After a short grace period, any process still beneath the session's shells is ended, as the process view's End does. MCP servers are not touched: they hang under the claude process itself, not under a shell.
5. **Reporting:** a line in the window ("stopped the turn, 2 Helpers, 3 background tasks; 1 could not be stopped: …") and an event.

**Without the mod:**
- Steps 1 and 4.
- For a terminal session, Ctrl+X Ctrl+K typed twice into its console, which stops its background subagents.
- For the rest, an offer to end the session: `claude stop` for a background session, close for a terminal one.

**Where it lives:**
- **Window:** the Stop button gets a second action, Stop all (shift+click, or its menu), asked once.
- **Elsewhere:** Esc Esc in the prompt box is taken (rewind in Claude Code), so no key there. A Stream Deck key and `imperatorium stop SESSION --all`.
- **Not in `imperatorium mcp`:** one session must not stop another's work.

**What it must not do:**
- Stop another session's work, or teammates that belong to another lead.
- Treat a remote session as local: on a remote host, steps 1 and 3 go through that host's mod when it has one, and step 4 is skipped.

## Built (2026-12-05, overnight)

Stop All is a separate action. Stop itself is unchanged.

- **Where it is:** the View menu's **Stop All…**, or shift+click on Stop. It asks once.
- **What it does:** `POST /api/stop_all` (window only) stops the turn, then the session's Relays and Helpers, then every background task still running, each with the mod's `task_stop`. It answers with what it stopped and what it could not, and why.
- **The marks:** what it stopped is remembered and shows as `stopped` in the tile's task list.
- **One task:** the tile's per-task **Stop** (in the task view) now goes through the mod too (`POST /api/task_stop`). A session whose mod is older is asked to stop it instead, as before.
- **Live check in a sandbox:** a session had two background `sleep` shells and a running Helper.
  - Stop All stopped the turn, the Helper, and both shells (2 of 2).
  - The task list showed all three as stopped.
  - No `sleep` process was left.
- **Not built:** step 4 of the proposal (leftover processes beneath shells). `TaskStop` ended the shells' processes itself in both runs. Killing by process tree risks MCP servers started through a shell.

## Before that

- The mod's `task_stop` op (`mod/imperatorium/hooks/register.ts`, with a mod test) and its place in the dispatcher's op list (`/api/session/op`).
- That much is enough for the window's existing task view to stop one background task directly, in place of today's "Ask Claude to stop it", which costs a model turn.

**Not built:** the Stop all action itself, its window entry, the "stopped" marks, and the console fallback. It waits for the user's go-ahead on the design above, since it changes what Stop does for every session.

**Not deployed:** the mod change is not in the live install yet. A change to `register.ts` hot-reloads into every running session.
