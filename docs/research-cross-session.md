# Cross-session and cross-model work: one API (plan, 2026-12-08)

Status: built 2026-12-08 (branch `terminal-waits-status-close`; README
"Requests between sessions"). Revised before building after a review by
GPT-6.2 Astra (Helper h-4d9b0f, $1.43; its points are marked [A] where
adopted). What differs from this plan, as built:

- Handles are the ids that already exist, typed by their shape: a
  session's key, a Helper's `h-`, a request's `q_`, a Relay's `r-`.
- The mod finds a request's turn by a marker in its text at `turn.start`
  (`⟦imperatorium request q_...⟧`) rather than by the offer it
  submitted: `$.prompt.submit` resolves before or after the turn starts, the
  marker is in the turn's own text either way.
- A request handed to the mod but not yet started cannot be cancelled (the
  mod has it): cancel again once it runs, which stops only its turn.
- Caller identity: Windows reads the connection's owner; elsewhere the
  caller's claim is used and marked `verified: false`.
- Measured (Haiku, 2026-12-08): a fresh fork read ~20,900 cached tokens and
  wrote ~5,400; a fresh session with brief and request read ~20,400. No
  saving at this size - Claude Code's system prompt dominates the cache -
  so `fresh` is for isolation and parallelism.

Scope: Claude Code sessions only - other agent CLIs (Codex, Gemini CLI,
OpenCode) are out of scope for now. No backwards compatibility is required
for the Helper, Relay or proposal tools.

Audience: expert developers who know what letting one session drive another
risks. The person grants trust; the dispatcher enforces it and logs.

## Why change the interface

Today `imperatorium mcp` has 17 tools (rust/imperatorium/src/mcp.rs) in
three families with three ideas of a target: Helpers (a Helper id, owned by
its starter; a send to a busy Helper is refused; answers go only to the
owner), Relays (a relay id), and proposals (`propose_action` on any fleet
session, confirmed by the person each time, nothing comes back). Reading is
split too (`fleet_status`, `session_detail`, `conversation_tail`,
`helper_list`, `helper_result`, `relay_result`).

Against herdr (whose socket API lets any pane prompt, wait on and read any
agent by name) the gaps were: messaging an existing session and getting its
reply, a shared evaluator, waiting on another session's state, steering
without a confirmation per act, and loose model names. A tool per gap would
pass 20 tools with four kinds of id. Instead: one way to observe, separate
ways to create, message and control.

## The model

- **Handles are typed**: `s_` a session (the person's or a Helper), `q_` a
  request, `r_` a relay [A]. `to` also takes a name, key or id prefix; it is
  resolved once and the answer pins the handle, including the session's
  incarnation (a /clear or restart is a new incarnation) [A].
- **A request** is one message to one session. Its states:
  `proposed` (waiting for the person) -> `queued` -> `running` ->
  `blocked` (the turn waits on a permission or question; not terminal) ->
  one of `completed`, `completed_empty` (no text), `interrupted`, `failed`,
  `rejected`, `expired`, `cancelled`, `outcome_unknown` [A].
- **Its reply is the final top-level assistant message of the turn it
  started**, correlated exactly [A]: the mod reports, for each offer it
  submits, the turn id that `$.prompt.submit` started (it knows `turnId` at
  `turn.start`); the dispatcher records request -> incarnation -> input
  uuid -> turn id -> final message uuid. Subagent stops are ignored;
  background work the turn left running is returned beside the reply. A
  person's prompt interleaved in the queue never lends its reply. If the
  chain cannot be proven, the request ends `outcome_unknown`, never with
  someone else's text. Helpers (print mode) keep using their structured
  result.
- **Requests never retarget**: a queued request whose target /clears or
  restarts ends `expired` with the reason, unless the caller asked to follow
  the new incarnation. Compaction mid-turn is neither a reply nor a failure.
- **Every call returns a receipt** - handle, caller, pinned target, queue
  position, state, timestamps, deadline - also for proposals and for
  synchronous success [A]. `send` takes an optional idempotency `key`, so a
  retried call does not start a second turn [A].
- **Results belong to the request**, not to a Helper's latest-answer slot
  [A]. Replies come back as a bounded preview plus length; `inspect` pages
  the rest [A].
- **Only sessions that can take a request are offered**: `sessions` lists
  capabilities; a target without the mod, or a session on a remote host
  (requests to those are not supported yet), is refused before anything is queued - never typed into a
  terminal [A].

## The tools (17 today -> 13)

Observe:

| Tool | Replaces | What |
|---|---|---|
| `sessions` | fleet_status, helper_list | Every session - the person's and Helpers - with handle, owner, state, model, cost, capabilities (`requests`, `fresh`), queued requests; filters `mine`, `helpers`, `project`. Permission requests waiting, watches and proposals as today. |
| `inspect` | session_detail, conversation_tail, helper_result, relay_result | One handle: a session's state, status panel and last `turns`; a request's receipt and reply (paged by `cursor`); a relay's round and steps. |
| `models` | (new) | What `start` and `send` can use: id, label, provider, listed in Settings, price, context, release date, qualification, user aliases. |
| `recent_events`, `spend`, `project_changes`, `list_watches`, `propose_watch` | - | Unchanged. The event log records who did what to whom, not message text; text is read through `inspect`, under read trust [A]. |

Act:

| Tool | Replaces | What |
|---|---|---|
| `start` | helper_start | Creates a Helper session (never implied by a send to a misspelled name [A]): `model`, `brief`, `attach`, `access`, `where`, `budget`, `wait`, `fork` (a creation option, not an attachment [A]), and `name`, `keep` (outlives its parent), `serve` (others may send to it), `fresh` (see Shared evaluators). Returns the session handle and, with `wait`, the brief's reply. |
| `send` | helper_send, propose_action queue_prompt | Plain text to a session: `to`, `text`, `attach`, `wait`, `key`, `follow` (allow a new incarnation). Never changes the target's model [A]. Returns the receipt, with the reply when it finished within `wait`. |
| `control` | helper_stop, propose_action stop and compact | `target` (session) or `request`, `action`: `stop_turn`, `stop_all`, `end`, `compact`, `cancel` (a queued request, or the running turn only if it is that request's [A]). Optional `expected_turn` so a stop cannot hit a newer turn [A]. Goes through the existing command checks. |
| `wait` | helper_wait, (new) session and event waits | `conditions`: a list of `{request}`, `{relay}` or `{session, state, after_revision}`; `mode` any/all; `seconds`. Returns every condition's state, also on timeout [A]. Cancelling a wait only detaches the waiter - it no longer stops a Helper someone else is using [A]. |
| `relay` | relay_start | Arguments as today; observed with `inspect` and `wait`. A relay is a job, not something you can message [A]. |

Dropped: `propose_action` `open` (raising a terminal is the person's act).

## Trust

Settings > Helpers > **Cross-session**: per action class a level, with
per-project and per-target overrides; explicit grants name the target and
the action [A].

| Level | Effect |
|---|---|
| `off` | Refused, with the reason. |
| `propose` | A proposal in the Fleet pop-up, bound to its exact target, action and attachments, rechecked when the person confirms [A]. Today's behaviour. |
| `direct` | Runs at once; the target's chat marks the request "from <session>". |

Classes [A]: `discover` (list sessions), `read` (another session's
transcript, replies and results), `message` (send), `command` (compact),
`stop_turn`, `stop_all`, `end`. A caller has `direct` over its own private
Helpers, except where hard limits apply; on a shared Helper it may cancel
only its own requests [A].

Never, at any level [A]: a session granting itself trust, a request framed
as the person (requests always arrive as from another session, so a target
in auto mode does not take them as consent), or approving a parked
permission request (that stays with the person and policy.json).

**Caller identity is bound at the dispatcher** [A]: today `mcp.rs`
`source()` is only a label read from the environment. The MCP server
authenticates as its session (the per-session token the hooks already
register), and trust is enforced on the dispatcher's endpoints, not only in
the MCP layer.

## Guards

Each request carries its root and parent request ids [A], so the dispatcher
can bound, per root: chain depth (default 4), fan-out, outstanding requests
and spend; per target: queue length and lifetime. A synchronous wait that
would close a cycle (A waits on B, which waits on A) is refused at once [A].
Budget and concurrency are reserved atomically at admission [A]. Late
replies go to the asker's inbox (delivered as today's Helper Blocks, once),
never as a new request back to it [A].

## Shared evaluators

`start {name: "evaluator", serve: true, keep: true, fresh: true, access:
"none", brief: "You review diffs for ... Answer with VERDICT: ..."}` once;
any session with `message` trust then `send {to: "evaluator", text,
attach: ["diff:main"]}`.

- With `fresh`, the brief's completed turn is the primed state, pinned by
  message uuid, model, provider, tool configuration and checkout revision
  [A]. Each request runs as a print-mode fork from it under a new id
  (`--resume <primed> --resume-session-at <uuid> --fork-session`, as
  mid-turn forks already do): isolated, parallel, sharing the primed
  prefix's prompt cache when the provider caches. Forks isolate history,
  not files or tools, so `fresh` evaluators default to `access: none` with
  attachments, or a pinned read-only checkout [A]. Each fork's transcript
  and reply are the asker's alone [A]. Limits and cost must hold with no
  cache hits; measure real cache reads per provider before claiming savings
  [A].
- Without `fresh`, requests queue and the evaluator keeps one conversation.
- A session the person started can serve too (mark it "accepts requests" on
  its tile); it cannot be `fresh`.

## Attachments and models

- Attachments are resolved in the **sender's** workspace when the request
  is made, with the revision and content hashes recorded and omissions
  flagged [A]. `diff:` must carry new untracked files' contents, not only
  their names (today server/helpers.rs lists them by name, which a reviewer
  in another checkout cannot read) [A]. The answer names the provider the
  attachments went to [A].
- Names are resolved once, server-side; the receipt says the actual model
  and provider [A]. The resolver learns `latest`/`newest` (version order
  within the matched family, else release date) and user aliases
  (`helpers.aliases`), and an unknown name lists the nearest matches.

## Not in scope

Non-Claude agent CLIs. Helpers for sessions on remote hosts were built
2026-12-08; requests to sessions there and forks into their Helpers
2026-12-09: see below.

## Helpers on remote hosts (as built, 2026-12-08)

- **Reaching the dispatcher.** The host's `imperatorium mcp` runs with
  `IMPERATORIUM_TUNNEL_PORT` and sends `X-Imperatorium-Host-Token` on every
  call. The hook listener for that host answers a whitelist of tool paths
  (`tunnel_tool`) only with that host's token, marks the call as from the
  host (`peer::set_tunnel`) and hands it to the normal handlers, with their
  own counter (16 at once) so tool waits cannot starve hooks.
- **Who is calling.** `x_tunnel_caller`: the claimed session id must be a
  row of that host; failing that, a host row whose pid is among the MCP
  server's ancestors (`caller_pids`); failing that, a stored record made by
  that host's SessionStart (the host is polled every 20 s, and a session
  can call in its first seconds). Found live: a `claude --bg` session's MCP
  server had the id, but the session was not listed yet.
- **Setup.** `ensure_host_tools` runs 5 s after a tunnel starts:
  `imperatorium host-tools` on the host writes the token and (re)registers
  the MCP server at user scope; it is a no-op when nothing changed.
- **Running.** `remote_run_command`: `cd` to the caller's folder, pid file
  at `~/.claude/imperatorium/helpers/<id>.pid` (removed when the run ends),
  `exec` the host's `claude -p` with the same flags as a local Helper, the
  provider profile installed on the host first. Stop kills by that pid;
  cost is read from the host's transcript every 30 s and at the end.
- **Verified.** tests/remote_helpers.rs (token checks, unknown callers,
  caller by pid and by SessionStart, the run's command, attachments,
  pid-file cleanup, refused paths) and live on developmenthost1: a `--bg`
  Haiku session there started a DeepSeek V4.1 Flash Helper through the
  tunnel, which ran on the host and answered ($0.0013); a second Helper
  started and ended from the host stopped its process there.

## Requests to remote sessions; remote forks (as built, 2026-12-09)

- **The mod on the host.** `host-tools` installs the mod's files from the
  binary, adds them to the host's `CLAUDE_CODE_PLUGIN_DIRS`, and writes the
  host token as the mod's token and `http://127.0.0.1:<port>` as its
  endpoint (`install::install_host_mod`; skipped for an old Claude Code or a
  host with its own dispatcher).
- **Beats through the tunnel.** The hook listener takes `/api/mod/beat`
  with the host token in `X-Imperatorium-Mod` and renames its `session_id`
  to `host/sid` (`tunnel_mod_call`); every mod lookup goes by the row's key
  (`dispatch::mod_key`, the id itself for a local session), so delivery,
  turn reports, ops and stop work for remote rows unchanged. `/api/mod/check`
  answers "ask" through the tunnel.
- **Forks.** No copy: the Helper runs on the same host, in the session's
  folder, so `claude -p --resume <sid> --fork-session` finds the
  conversation. `remote_transcript` reads it over ssh (newest
  `~/.claude/projects/*/<sid>.jsonl`, last 16 MB) for the mid-turn cut and
  the provider check; `last_plan` reads the host's plan file by slug, else
  the plan in the conversation.
- **Verified.** tests/remote_requests.rs (token and id checks, refusal
  without a mod, offer in a beat's reply with the marker, start/end turn
  reports, another session's end ignored, stop through the mod, the check's
  "ask"; fork with its cut, plan from the host's file).

## Build order

1. The request record and correlation (mod 0.6: report the turn id each
   offer started; dispatcher: request store, states, receipts) - the
   release gate [A]: tests for two queued requests interleaved with a
   person's prompt, late transcript writes and reordered acks.
2. Caller identity and trust classes on the dispatcher's endpoints.
3. `sessions`/`inspect`/`models`, `send`/`control`/`wait`, `start` with
   `name`/`keep`/`serve`; the old tools removed; skill
   (mod/imperatorium/skills/helpers) and README rewritten.
4. Guards (roots, depth, fan-out, cycles, atomic budgets).
5. `fresh` evaluators, measured.
6. Attachments: sender-side resolution, hashes, untracked contents.
