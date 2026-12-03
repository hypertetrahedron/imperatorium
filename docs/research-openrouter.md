# Research: OpenRouter models in Imperatorium

> **Status 2026-12-02:** Track A is built and was tested on the live install, a real remote host included. That covers profiles, the window's pickers, switching, costs and credit, overflow alerts, remote hosts and `provider qualify`. Per-run sub-keys are deferred. Track B is not needed: all 15 models qualified inside Claude Code. See [openrouter-spike.md](openrouter-spike.md), README "Models from OpenRouter" and ROADMAP.md.

2026-12-02. This answers a request: Imperatorium should be able to use the models OpenRouter offers, especially the ones that are good for software development. Should Claude Code be the harness, or should other harnesses be added? What should be built, and in what order?

Method: one pass over the Imperatorium codebase and three web-research passes:
- Claude Code behind a gateway.
- Other agent harnesses and ACP.
- OpenRouter's models and APIs, including the live `/api/v1/models` catalog, fetched today.

Nothing has been run against OpenRouter yet. Claims that come from a single secondary source are marked *(unverified)*. Model names and prices come from the live catalog and will change.

## Verdict

**Two tracks, run in order.**

**Track A: keep Claude Code as the harness and point it at OpenRouter through per-session provider profiles.**
- Every part of Imperatorium is client-side Claude Code: hooks, the mod, the inbox socket, approvals, transcripts, resume and fork, `--bg`, and Fleet. All of it keeps working, because only the HTTP endpoint behind the session changes.
- That makes this most of the value for a small fraction of the work.

**Track B: add a second harness through ACP, OpenCode first, only if Track A falls short.**
- This applies only if the non-Claude models you care about prove unreliable inside Claude Code.

**Do not build:**
- Our own agent loop over `/chat/completions`.
- A translating proxy such as claude-code-router, unless one specific model needs tool-call normalisation and is worth keeping.

**The main risk is model fidelity, not plumbing.**
- Anthropic's gateway docs say Claude Code does not support routing to non-Claude models through any gateway. "Unsupported" here does not mean prohibited.
- OpenRouter's guide says Claude Code is "only guaranteed to work with the Anthropic first-party provider".
- Non-Claude models do work for many people, but which ones work is model by model and provider by provider. The plan therefore includes a qualification step, and the picker should mark which models passed it.

## What Imperatorium assumes today

| Place | Assumption | What OpenRouter changes |
|---|---|---|
| `launch.rs` `new_session`, `resume`; `background.rs` `build_command` (`claude --bg`); `server/spawn.rs` `print_fork`; `remote.rs` `start_background` | A session inherits the dispatcher's environment, which is the subscription login. | Each launch path needs a provider choice. A resume or fork must reuse the profile the session started with. |
| `launch::add_model` | Model is an alias or an id. `/ : @ .` are already allowed. | `moonshotai/kimi-k3.1-pro` and `x@preset/y` pass as they are. No change is needed. |
| `claude_catalog.rs` | The model list comes from a `claude -p` `initialize` probe. | That probe lists Claude models only. OpenRouter models need their own list. |
| `costs.rs` `PRICES` | A hard-coded table of Claude prices. | Every OpenRouter model's tokens land in "not in the price table". |
| `usage.rs`, `account_spend.rs` | The 5-hour and weekly windows and the OAuth spend come from the subscription. | Behind a base URL these are absent. `hooks::provider` already reports `gateway`, labelled "API gateway". Spend has to come from OpenRouter (`/api/v1/key`). |
| `hooks::provider` | `ANTHROPIC_BASE_URL` set means `gateway`. | This can say which gateway and which profile. |
| Statusline and mod `$.session.usage()` cost | Computed by Claude Code at Claude list prices. | Zero or wrong for non-Claude models *(unverified)*. Imperatorium's own figure has to replace it. |
| Fleet Ask (`server/fleet.rs`) | `claude -p` on the login. | Leave it there. Its snapshot carries transcript text, which should not go to a third-party provider by default. |

## Track A design: provider profiles

A **profile** is a named way to reach a model:
- `subscription`, the default, which is today's behaviour.
- `openrouter`.
- Later, any Anthropic-compatible endpoint: Z.ai `https://api.z.ai/api/anthropic`, DeepSeek `https://api.deepseek.com/anthropic`, MiniMax `https://api.minimax.io/anthropic`, Alibaba's Coding Plan endpoint, or a LiteLLM instance.

The vendors' own Anthropic endpoints may handle Claude Code's request format more faithfully than OpenRouter's general one. A profile mechanism covers them at no extra cost, which is why this is "profiles" and not an "OpenRouter feature".

### config.json

```json
"providers": {
  "openrouter": {
    "label": "OpenRouter",
    "base_url": "https://openrouter.ai/api",
    "key": "credential:imperatorium/openrouter",
    "models": {
      "opus":     "z-ai/glm-5.4",
      "sonnet":   "moonshotai/kimi-k3.1-pro",
      "haiku":    "deepseek/deepseek-v4.1-flash",
      "subagent": "deepseek/deepseek-v4.1-flash"
    },
    "context_tokens": 1000000,
    "permission_mode": "acceptEdits",
    "env": { "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS": "1" }
  }
}
```

The model ids above are placeholders until Phase 3 qualifies them.

### How a session gets it: `--settings`, not the environment

The dispatcher writes `profiles/<name>.settings.json` into the state folder and adds `--settings <that file>` to every launch path. The file holds:
- an `env` block:
  - `ANTHROPIC_BASE_URL`, and `ANTHROPIC_API_KEY=""`.
  - `ANTHROPIC_DEFAULT_{OPUS,SONNET,HAIKU}_MODEL` and `CLAUDE_CODE_SUBAGENT_MODEL`.
  - `CLAUDE_CODE_MAX_CONTEXT_TOKENS`.
  - `IMPERATORIUM_PROFILE=<name>`.
  - The profile's extra `env`.
- the credential (see below).

Why a settings file rather than the process environment:
- Shell-exported variables are reported not to reach `claude --bg` sessions reliably *(unverified)*. `--bg` hands off to Claude Code's own background machinery.
- `wt` tabs inherit the environment unreliably.
- Settings-file `env` beats a shell export, and `--settings` sits above user and project settings.
- The user's own `"model": "opus"` then resolves through `ANTHROPIC_DEFAULT_OPUS_MODEL`. Aliases keep working, and so do subagents and background title calls, which go to the Haiku slot.

**The key never goes on a command line, in `config.json`, or in the repository.** There are two candidates, and Phase 0 decides between them:
1. `apiKeyHelper: "<imperatorium.exe> secret openrouter"`. It reads the key from Windows Credential Manager or DPAPI, and from a mode-600 file on Linux. Claude Code sends the helper's output in both `Authorization: Bearer` and `x-api-key`. Preferred, if it takes precedence over the logged-in subscription without `/logout`.
2. `ANTHROPIC_AUTH_TOKEN` in the profile's settings file, with the file ACL'd to the user. This is the fallback.

**Hard requirement:** a profile session must not need `/logout`. The other ~19 sessions stay on the subscription. OpenRouter's guide tells you to log out, but that advice is for a whole-machine switch.

### Remembering it

- The `SessionStart` hook already forwards fields from the environment. It also reports `IMPERATORIUM_PROFILE` and the base URL's host.
- The store keeps the profile per session.
- Resume, fork, Resume in bg and the print-mode fork re-apply the session's profile automatically.
- A fork or resume that **changes** provider is warned about. A transcript with Anthropic thinking signatures may be rejected by another upstream. Claude Code is reported to strip the old thinking blocks and retry *(unverified)*.

### Window

- **New session:** a Provider choice (Subscription · OpenRouter · ...). On a gateway profile, the model list comes from OpenRouter, not from the `claude -p` catalog:
  - `GET /api/v1/models?supported_parameters=tools`, cached daily.
  - Qualified models first, the rest under "untested".
- **Tile and header:** a provider badge. The status panel's link row names the profile and model.
- **Settings > Providers:** add or remove a profile, set or test the key, map the slots, and show the credit balance.
- **`/model` in a profile session:** the window's picker lists the profile's models. Claude Code's own `/model` only knows aliases, unless the profile also writes a `modelPicker`.

### Cost and spend

- **Live estimate.**
  - `costs.rs` gains a second price source: OpenRouter's `/api/v1/models` pricing, which is per token as strings. It is converted to $/Mtok and keyed by the model id the transcript records.
  - Phase 0 checks what that id is.
  - This is an estimate, marked as one, and it replaces Claude Code's figure for profile sessions.
- **Truth.**
  - Poll `GET /api/v1/key` (any key) every few minutes: `usage`, `usage_daily/weekly/monthly`, `limit`, `limit_remaining`, `limit_reset`.
  - It feeds the existing usage view as an "OpenRouter credit" window beside the 5-hour and weekly ones, so the budget thresholds (80/95%) and alerts work unchanged against the key's limit.
- **Later, opt-in.** A management key can create a sub-key per background run with its own `limit` (`POST /api/v1/keys`), to cap what one runaway session can spend. A management key can create keys, so it is stored only if you choose to.

### Safety defaults

- **Permission mode.** Your `defaultMode` is `bypassPermissions`. A weaker or less-tested model in bypass is a real risk. A profile carries its own default, `acceptEdits`, and the New Session dialog starts there. Auto-approval policy applies unchanged.
- **Data.** Claude Code sends no OpenRouter `provider` object, so per-request privacy flags can't be set from the client. Use both of these:
  - Account-level privacy settings: deny providers that train on prompts, and prefer ZDR-only.
  - An OpenRouter **preset**, referenced in the model id (`moonshotai/kimi-k3.1-pro@preset/imperatorium`), carrying `data_collection: "deny"`, `require_parameters: true` and a provider order. Whether `@preset` works on the Messages endpoint is a Phase 0 question.
  - Leave OpenRouter's "use of inputs/outputs" discount off. Avoid `:free` models, which usually train on prompts.
- **Fleet Ask** stays on the subscription unless a profile is chosen for it explicitly.

### A use case that falls out: overflow

Imperatorium already knows when the 5-hour or weekly window is near its limit. A profile makes "continue this session on OpenRouter" possible as a one-click offer when the subscription is about to run out:
- An OpenRouter-hosted Claude model keeps behaviour identical (`provider.order: ["anthropic"]` via a preset).
- A cheaper model is the other option.

On a subscription, OpenRouter's Claude models are more expensive per token than the plan, so overflow, not default, is where they pay off.

## Models to qualify first

Candidates as of today, from the live catalog (USD per 1M tokens, input/output). Public benchmarks for these could not be verified, so the ranking comes from your own qualification runs, not from this table.

| Slot | Candidates | Why |
|---|---|---|
| Main loop, open-weight | `z-ai/glm-5.4` (1.4/4.4), `moonshotai/kimi-k3.1-pro` (0.25/8.8), `moonshotai/kimi-k2.7-code` (0.63/3.5), `deepseek/deepseek-v4-pro-0813` (0.28/4.3), `qwen/qwen4-max` (1.43/4.28) | All have tool calling, reasoning and caching. Z.ai and DeepSeek ship their own Anthropic-format endpoints for Claude Code, a sign of fidelity to its request format. Kimi and GLM are top-10 by OpenRouter volume. |
| Main loop, closed | `openai/gpt-6.2-sol` (2/10), `google/gemini-4-neon` (3/15), `x-ai/grok-4.7` (2/6) | These go through OpenRouter's Anthropic-to-native translation. GPT is better served by Codex in Track B. |
| Haiku slot (background calls) and subagents | `deepseek/deepseek-v4.1-flash` (0.05/0.48), `z-ai/glm-5.3-flash` (0.075/0.25), `openai/gpt-6-luna` (0.05/0.25) | Cheap, and the most-used on OpenRouter. They must accept requests with thinking disabled. "Reasoning is mandatory" models fail in this slot. |
| Overflow | `anthropic/claude-sonnet-5.5` / `claude-opus-5.5` via a preset pinned to Anthropic | Identical behaviour to the subscription, billed per token. |

Known breakages to plan around:

| Symptom | Fix |
|---|---|
| 400s on Claude-only fields (`context_management`, adaptive thinking, betas) | `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS=1`. `CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING=1` where needed. |
| Compaction too late or too early on an unknown model | Set `CLAUDE_CODE_MAX_CONTEXT_TOKENS` from the catalog's `context_length`. |
| OpenAI-format or empty tool calls from some providers | Exclude that model or provider. Auto Exacto, on by default for tool requests, deranks providers whose tool calls fail. |
| Cold cache and cost jumps on provider failover | Pin the provider in a preset. |
| WebSearch is Anthropic-side | Expect it to fail, or to work only on Anthropic routes. Disable it in the profile if it errors. |

## Track B: a second harness, if needed

Go here only if Phase 3 shows the models you want don't work well enough inside Claude Code.

| Harness | Fit | Notes |
|---|---|---|
| **OpenCode** | Best | Native OpenRouter (any model, OpenAI-format tool calls, so no translation). `opencode serve` HTTP API with prompt, interrupt, fork, pending-permission list and reply, and an event stream. Also speaks ACP. Kilo CLI is built on it. |
| **Codex CLI** | Good for GPT models | Hooks almost match ours (`SessionStart`, `Stop`, `PermissionRequest`), so the hook-to-park design carries over. `app-server` JSON-RPC handles resume and fork. OpenRouter works only through the Responses API (`wire_api = "responses"`), so not every model works. |
| Goose, Cline CLI 2.0, Qwen Code, Gemini CLI, Droid | Via ACP | Goose and Cline support OpenRouter. Gemini CLI is Google-only. |
| Crush, Aider, Amp | Poor | No server, no ACP, or closed. |

**How:** write one ACP client in Rust (`agent-client-protocol` crate, 5.6.1, client and `process` features) and treat each harness as an ACP agent.
- ACP covers prompt, streaming updates, tool calls, `session/request_permission` (maps onto parking), cancel and modes.
- Resume, fork, model lists and cost are unstable or agent-specific. Add OpenCode's native HTTP API where ACP falls short.

**Why it is the bigger job:** ACP has one client per agent process. Imperatorium would have to **own** those sessions:
- There is no attaching to a terminal you started yourself, which is how Claude Code sessions work today.
- The registry, conversation view, Changes, costs and approvals would all need an adapter layer beside the Claude Code one.
- Keep Claude Code on its native integration. Putting it behind `claude-agent-acp` would lose the hooks, mod and transcripts.

## Plan

**Phase 0: spike (about a day, a few cents of credit).**
- **Setup:** throwaway runs in a scratch folder, like `print-mode-spike.md`:
  - `IMPERATORIUM_PARK_ENDPOINT` set to a fake.
  - `CLAUDE*` and `IMPERATORIUM*` variables stripped.
  - Never against the live dispatcher.
- **Questions:**
  1. Auth: does a session with `--settings` (apiKeyHelper, then `ANTHROPIC_AUTH_TOKEN`) reach OpenRouter while the machine stays logged in to the subscription, with no `/logout`, and do other sessions stay on the subscription?
  2. Does the settings `env` reach `claude --bg`, a `wt` tab, `claude -p`, and the hooks (`IMPERATORIUM_PROFILE` visible to `imperatorium hook`)?
  3. What does the transcript record as `model`, and what does the mod's `$.session.usage()` report as cost?
  4. Does `model@preset/slug` work on `/api/v1/messages`?
  5. On two or three candidates, a ten-turn task with edits, Bash, a subagent, a compaction and a resume: does it complete? Which 400s appear, and which `env` switches fix them?
  6. Resume an Anthropic-model session on an OpenRouter model, and the reverse.
  7. Do the inbox socket, mod beat, permission park and Stop all behave unchanged? They should, since they are client-side.
- **Output:** `docs/openrouter-spike.md`.

**Phase 1: profiles (local sessions).**
- `providers` in config, profile settings files, the `secret` subcommand and key storage, and `--settings` on all five launch paths.
- Profile recorded per session and reused on resume and fork. The profile's permission-mode default.
- Tests:
  - Unit tests for command construction on each path.
  - A golden test for the settings file.
  - `fakecli` asserting `--settings` arrives.

**Phase 2: window and spend.**
- New Session provider and model choice, from a cached `/api/v1/models`.
- Tile badge, and Settings > Providers.
- OpenRouter prices in `costs.rs`.
- `/api/v1/key` poll into the usage view and budget alerts.

**Phase 3: qualification.**
- A repeatable set of agentic tasks per model on a scratch repository, run one at a time.
- Each run records completion, tool-call errors, 400s, turns, cost and wall time.
- Results go into `model-qualification.json`, which orders the picker and marks models as qualified or untested.
- Re-run whenever a model or Claude Code version changes.

**Phase 4: overflow and polish.**
- "Continue on OpenRouter" when a window passes its threshold.
- Remote hosts: push the profile file. The key is fetched from the dispatcher over the existing tunnel, not copied to the host.
- Optional per-run sub-keys.

**Phase 5 (conditional): Track B.**
- ACP client with OpenCode first, in owned sessions (background-style).
- Only if Phase 3 leaves a model you want without a working route.

## Sources

**OpenRouter:**
- [Claude Code integration](https://openrouter.ai/docs/guides/guides/claude-code-integration) · [tutorial](https://openrouter.ai/blog/tutorials/claude-code-openrouter/) · [Anthropic Messages API](https://openrouter.ai/docs/api/api-reference/anthropic-messages/create-a-message)
- [Models API](https://openrouter.ai/docs/api-reference/list-available-models) · [Key/limits](https://openrouter.ai/docs/api-reference/limits) · [Generation](https://openrouter.ai/docs/api-reference/get-a-generation) · [Management keys](https://openrouter.ai/docs/guides/overview/auth/management-api-keys)
- [Provider routing](https://openrouter.ai/docs/guides/routing/provider-selection) · [Exacto](https://openrouter.ai/docs/guides/routing/model-variants/exacto) · [Auto Exacto](https://openrouter.ai/docs/guides/routing/auto-exacto) · [Presets](https://openrouter.ai/docs/guides/features/presets) · [Prompt caching](https://openrouter.ai/docs/guides/best-practices/prompt-caching)
- [Data collection](https://openrouter.ai/docs/guides/privacy/data-collection) · [Rankings](https://openrouter.ai/rankings) · [Apps](https://openrouter.ai/apps)

**Claude Code:**
- [LLM gateway](https://code.claude.com/docs/en/llm-gateway) · [gateway connect](https://code.claude.com/docs/en/llm-gateway-connect.md) · [gateway protocol](https://code.claude.com/docs/en/llm-gateway-protocol.md)
- [Model config](https://code.claude.com/docs/en/model-config) · [Statusline](https://code.claude.com/docs/en/statusline.md) · [Costs](https://code.claude.com/docs/en/costs.md) · [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance)
- [Issue #5577](https://github.com/anthropics/claude-code/issues/5577)

**Vendor Anthropic endpoints:**
- [Z.ai](https://docs.z.ai/devpack/tool/claude) · [DeepSeek](https://api-docs.deepseek.com/guides/anthropic_api) · [MiniMax](https://platform.minimax.io/docs/m-plan/claude-code.md) · [Alibaba](https://www.alibabacloud.com/help/en/model-studio/claude-code)

**Reports:**
- [WorkOS on gateway model switching](https://workos.com/blog/claude-code-model-switching-gateway-wrapper) · [DEV: what broke](https://dev.to/sbt112321321/claude-code-with-non-anthropic-models-a-working-setup-what-broke-3g5b) · [claude-code-router #1238](https://github.com/musistudio/claude-code-router)

**Harnesses:**
- [ACP overview](https://agentclientprotocol.com/protocol/overview) · [ACP agents](https://agentclientprotocol.com/get-started/agents.md) · [agent-client-protocol crate](https://docs.rs/crate/agent-client-protocol/latest)
- [OpenCode server](https://opencode.ai/docs/server/) · [OpenCode ACP](https://opencode.ai/docs/cli/acp/)
- [Codex app-server](https://github.com/openai/codex/blob/main/codex-rs/app-server/README.md) · [OpenRouter for Codex](https://openrouter.ai/docs/guides/coding-agents/codex-cli)
- [Goose ACP](https://block.github.io/goose/docs/guides/acp-clients) · [Cline CLI 2.0](https://cline.bot/blog/announcing-cline-cli-2-0) · [Gemini CLI ACP](https://geminicli.com/docs/cli/acp-mode/) · [Droid exec](https://docs.factory.ai/cli/droid-exec/overview)
