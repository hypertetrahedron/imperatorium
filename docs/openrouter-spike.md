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

## What it means for the design

- **One settings file per profile carries everything.** It holds the gateway, the key helper, the alias mapping, the picker rows and each model's window. Imperatorium only has to add `--settings FILE` after `claude` on each launch path.
- **No `/logout`, and no key on disk in the clear.** The helper is `imperatorium provider key NAME`, which reads a DPAPI-sealed file.
- **Costs come from OpenRouter's prices, not from Claude Code.** Claude Code's figure is flagged as unknown and was wrong by more than 2x. The transcript's model id is the OpenRouter id, so the cached `/v1/models` prices apply directly.
- **Switching a running session to another provider means resuming it.** It is resumed by id with the other profile's settings. The conversation carries over (finding 6).
- **The `[claude-code:unrecognized_model]` line on stderr is harmless.**
