# Spike: Claude Code sessions on OpenRouter

2026-12-02, Claude Code 2.1.334, the user's OpenRouter key (limit $100). This is phase 0 of [research-openrouter.md](research-openrouter.md). The question: can a session started by Imperatorium send its model calls to OpenRouter while everything else on the machine stays on the Claude login, and does the rest of Imperatorium still work for it?

## Setup

- **Where it ran:** throwaway runs in the session scratchpad, against a fake dispatcher on port 8823 that logged every POST.
- **What was redirected:** `IMPERATORIUM_ENDPOINT`, `_PARK_ENDPOINT`, `_MOD_ENDPOINT` and `_ENDPOINT_BASE` pointed at the fake dispatcher, both in the environment and in the profile's settings `env`. That way a `--bg` session could not reach the live dispatcher either.
- **What was stripped:** every `CLAUDE_CODE_*` and `IMPERATORIUM_*` variable.
- **What was kept:** the user's own settings, which means the subscription login, hooks and mod were loaded.
- **How the profile was passed:** as one file, `claude --settings profile.settings.json`, holding:

```json
{"env": {"ANTHROPIC_BASE_URL": "https://openrouter.ai/api", "ANTHROPIC_API_KEY": "",
         "IMPERATORIUM_PROFILE": "openrouter", "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS": "1"},
 "apiKeyHelper": "\"python\" \"keyhelper.py\""}
```

- **The key:** it came only from the helper, which read the key file. It was never on a command line or in the settings file.
- **Spend:** $1.21 for everything below.

## Results

| # | Question | Answer |
|---|---|---|
| 1 | Does the key reach OpenRouter while the machine stays logged in, with no `/logout`? | **Yes.** `apiKeyHelper` in `--settings` takes precedence over the login for that one process. `modelUsage` names the OpenRouter model, and the key's usage rose on `GET /api/v1/key`, a minute or so behind. Claude Code warns once on stderr: "claude.ai connectors are disabled because … another auth source is set". Other sessions are unaffected. |
| 2 | Does the settings `env` reach a `--bg` session, a print-mode run and the hooks? | **Yes, all three.** A `--bg` session started with `--settings` wrote its file through the Write tool, and its SessionStart hook saw `IMPERATORIUM_PROFILE=openrouter` and the base URL. Its hooks, statusline and mod beats all went to the endpoints set in the settings `env`. A `--bg` start needs a trusted folder ("Workspace not trusted"), like any other. |
| 3 | What do the transcript and the reports say? | The transcript's `message.model` is the OpenRouter id, for example `moonshotai/kimi-k2.7-code`. The statusline's `model.id` is the same id, and `imperatorium_provider` is `gateway`. The mod's `usage.cost` has `hasUnknownPrice: true`, and the print result has `costBasis: "unknown"`. **Claude Code's cost figure is a guess:** it priced the runs at more than double what OpenRouter billed. `rateLimits` is empty. |
| 4 | Does a per-model context window work? | **Yes**, through `modelSettings.<OpenRouter id>.autoCompactWindow` in the same file. A `get_context_usage` control request, which needs no API call, shows the difference. Without the setting Claude Code assumes 1M (`autocompactSource: "unknown-model"`, threshold 967K). With `{"moonshotai/kimi-k2.7-code": {"autoCompactWindow": 230000}}` it reports a 230K window and a 197K threshold (`autocompactSource: "settings"`). `CLAUDE_CODE_MAX_CONTEXT_TOKENS` works too, but it applies to every model in the session. The setting's minimum is 100K. |
| 5 | Do OpenRouter models show up in the catalog the window uses? | **Yes.** The `initialize` probe run with the profile's `--settings` lists `modelPicker` rows, each with its `value`, `displayName` and `description`. With `replaceBuiltInOptions: true` it lists only the profile's models plus Default. |
| 6 | Can a conversation move between the subscription and OpenRouter? | **Yes, both ways.** A session started on the subscription (Haiku, "remember APPLE") was resumed by id on OpenRouter (Kimi, "remember BANANA"), then again on the subscription, which listed both words. `modelUsage` on the last turn names both models. No thinking-signature error came back. |
| 7 | Does a permission request park in the window? | **Yes.** In `default` mode a Bash call raised `PermissionRequest`, and the hook parked it at the fake `/permission/park` with the tool and command. The fake gave no verdict, so print mode denied it. That is the same behaviour as for a Claude-model session (print-mode-spike.md). |
| 8 | `model@preset/slug` | **Not tested.** It needs a preset created in the user's OpenRouter account. It is a later option for provider pinning and data policy. |

## Agentic task, per model

**The task:** a two-function Python module with a wrong divisor and a missing empty-list check. The prompt asked the model to:
1. Run the tests.
2. Fix the bug.
3. Launch one subagent to review the module.
4. Run the tests again.

**The settings:**
- `--permission-mode acceptEdits` and `--allowedTools "Bash(python:*)"`.
- The subagent ran on the same model.
- The Haiku slot was `deepseek/deepseek-v4.1-flash`.
- Every run started from a clean checkout.

**What "Claude Code's figure" means below:** Claude Code's own cost estimate, which, as finding 3 shows, is not what OpenRouter bills.

| Model | Tests pass | Turns | Subagent | Seconds | Claude Code's figure |
|---|---|---|---|---|---|
| `moonshotai/kimi-k2.7-code` | yes | 8 | done | 31 | $0.28 |
| `z-ai/glm-5.4` | yes | 7 | done | 23 | $0.26 |
| `deepseek/deepseek-v4-pro-0813` | yes | 8 | done | 34 | $0.21 |
| `openai/gpt-6.2-sol` | yes | 9 | done | 25 | $0.22 |
| `x-ai/grok-4.7` | yes | 11 | done | 37 | $0.25 |
| `google/gemini-4-neon` | yes | 10 | done | 54 | $0.30 |
| `qwen/qwen4-max` | yes | 12 | done | 64 | $0.40 |
| `deepseek/deepseek-v4.1-flash` | yes | 8 | done | 24 | $0.32 |
| `z-ai/glm-5.3-flash` | yes | 7 | done | 21 | $0.20 |
| `minimax/minimax-m3.1-flash` | yes | n/a | n/a | n/a | n/a |

The MiniMax transcript ends in a normal Stop. Its result line was lost because the runner kept only the last 6,000 characters of output.

**No run hit a 400, a malformed tool call or a failed tool.** Three models honoured the user's global CLAUDE.md, which asks for a ROADMAP.md in every project, so user-level instructions reach these models too.

This is one small task. It shows the plumbing works for each model, not how good each one is. Phase 3 is the repeatable measure.

## Later: switching a background session (2026-12-02)

| Finding | Detail |
|---|---|
| Flags start a copy | `claude --bg --resume ID` **with flags** (`--settings`, `--model`) on a background session starts a *copy* under a new id. Claude Code says: "keeps its own saved options, so the flags you passed started a copy". Without flags it continues the original, on its old options. So moving a background session to another provider always makes a copy; the original stays stopped. |
| Starting too soon fails | A copy started within a few seconds of `claude stop`, while the background service winds down, can settle as crashed. `/api/session/switch` waits for the process to exit, then 4 s, and retries once if the copy fails at once. |
| No conversation, no copy | A session that never had a turn has no transcript, so a copy of it crashes with `source session ... not found` (`~/.claude/daemon.log`). |
| Live check | A background session on the login (Haiku, one exchange) was switched to Kimi on OpenRouter through a sandbox dispatcher. The copy started, idle, holding the earlier exchange. |

## Live test on the real install (2026-12-02)

The built feature was run on the live dispatcher with the user's key, in a scratch repository, and on a real remote host (developmenthost1, x86_64, Claude Code 2.1.332). Every step went through the window's own endpoints with the window's token. Six things were found and fixed, each with a test, and redeployed:

| # | Found | Fix |
|---|---|---|
| 1 | **A conversation moved from Kimi to the Claude login failed on its next turn:** `400 messages.2.content.2.tool_use.id: String should match pattern '^[a-zA-Z0-9_-]+$'`. Some of OpenRouter's hosts (Inceptron) write tool-call ids like `functions.Read:0`; others (Moonshot AI) write `Bash_6_e1f26a44`. The spike's own round trip had no tool calls. Unsigned thinking blocks from Kimi were not a problem: Claude Code handles them. | Before a switch, and before any resume or fork of a session that is not running, the transcript's tool-call ids the API refuses are renamed, everywhere they appear (`providers::api_safe_transcript`). A running session's transcript is left alone. |
| 2 | **A provider's "Starts in" mode never applied.** New session always sends its own mode, and a background start passes `background.permission_mode`; a flag beats the settings' `defaultMode`. | New session puts the provider's mode in its list when one of its models is picked, and the person's own mode back for a Claude model; a start that names no mode takes the provider's over the background default. |
| 3 | **The tile showed a 1M window for Kimi** (262K): Claude Code's statusline reports 1M for a model it does not know, whatever `modelSettings` says. | The row shows the model's window from the catalog, and the share from the tokens in context. |
| 4 | **After a background switch the original was recorded on the new provider.** The switch makes a copy; the original stays stopped where it was. Resumed from History it went to the login with Kimi's model ("There's an issue with the selected model"). | The provider is recorded for the copy, found by `claude agents`; the original keeps its own. |
| 5 | **A resume or fork on a provider fell back to the provider's main model** (a Kimi conversation resumed on GLM), and a background copy's tile showed no provider: a `--fork-session` copy's SessionStart does not report in under the new id. | A resume or fork that names no model passes the model the transcript ends on, when the profile serves it; a background start's provider is recorded under its own id. |
| 6 | **Costs were under the bill by a third.** OpenRouter's hosts charge differently: Kimi K2.7 Code on Moonshot AI cost 1.5x or 3x the listed price (its standard and highspeed services); on Inceptron and GLM on Modal the estimate matched OpenRouter's per-request figure (`/api/v1/generation`) exactly. | Each request is priced at the host that served it (the transcript's `message.provider`), from `/api/v1/models/{id}/endpoints`, cached as `provider-NAME-endpoints.json`. A host serving a model more than one way is taken at its dearest, since the transcript does not say which. |

What worked first time: a background Kimi session (fix, test, commit); parked permission prompts; the window's cost figure at OpenRouter prices; switching background and terminal-tab sessions both ways; resuming the rewritten conversation on Haiku; and the remote host. On the host, the dispatcher pushed its current build, installed the profile and token (mode 600, no key in any file), and Kimi fixed and committed a bug there. Its permission prompts parked here, and its key came through the tunnel. A wrong token was refused and logged as `provider_key_refused`.

One limit stays: **a host where Claude Code's Bypass permissions disclaimer was never accepted refuses `--bg` in that mode** ("requires accepting the disclaimer first"). The window shows the error. Accept it there once, or pick another mode.

Spend: $0.52 on the key for the whole test.

## What it means for the design

- **One settings file per profile carries everything.** It holds the gateway, the key helper, the alias mapping, the picker rows and each model's window. Imperatorium only has to add `--settings FILE` after `claude` on each launch path.
- **No `/logout`, and no key on disk in the clear.** The helper is `imperatorium provider key NAME`, which reads a DPAPI-sealed file.
- **Costs come from OpenRouter's prices, not from Claude Code.** Claude Code's figure is flagged as unknown and was wrong by more than 2x. The transcript's model id is the OpenRouter id, so the cached `/v1/models` prices apply directly.
- **Switching a running session to another provider means resuming it.** It is resumed by id with the other profile's settings. The conversation carries over (finding 6).
- **The `[claude-code:unrecognized_model]` line on stderr is harmless.**
