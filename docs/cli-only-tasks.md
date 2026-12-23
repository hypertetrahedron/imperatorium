# What the command line can do that the window cannot

Last checked: 2026-11-30 (and the Settings controls added the same day,
listed at the end), against `cli/mod.rs` `COMMANDS` and the window's
scripts (`imperatorium/web/tiles.js` ... `boot.js` (what `app.js` was), `settings.js`, `matrix.js`,
`shared.js`). Something counts as "in the window" only when a control there
reaches it; an `/api/...` endpoint with no control does not.

Update this page in the same change that adds a command, or a control that
closes one of the gaps.

## For everyone using Imperatorium

These are the gaps a person running Imperatorium day to day could meet.

| Task | Command | Notes |
|---|---|---|
| Check every remote machine at once | `remote check` | Settings tests one machine at a time (its Test button). |
| Poll the remote machines once and print what runs there | `remote-probe [HOST...]` | The window polls them by itself; there is no one-off poll and print. |
| Update from a mirror or a local release folder | `update --from URL` | |
| See whether the service is installed and running, and whether the dispatcher answers | `status`, `service status` | Works while the dispatcher is down, which the window cannot. Settings > Service shows each part's state while it is up. |
| Start the dispatcher again after stopping it | `start` | The window has no dispatcher to ask once it is stopped. |
| Download one model by name, or from another release folder | `voice fetch --model M`, `voice fetch --from URL` | Settings downloads the saved settings' models from the usual places. |
| See more than the newest hundred events | `events -n 0` | Settings > Event log shows the newest hundred. |
| Register or remove the start-at-logon service | `service install\|uninstall [--streamdeck] [--no-hotkey]` | |
| Type a prompt into a session's terminal, or always start a new one, rather than letting the dispatcher choose | `send ... --mode inject\|launch` | The prompt box sends `auto` (or `background` for a background job). |
| Try a send without sending (`--dry-run`) | `send ... --dry-run` | The API takes it (`/api/dispatch`), but there is no control for it. |
| Bring a project's terminal to the front by project name | `focus -p PROJECT` | The window focuses a session, which is the usual need. |
| A session's transcript as raw JSON (chain, info, titles, items, stats) | `sessions chain\|info\|titles\|items\|list\|stats ID` | The window shows the same conversation, drawn; there is no raw export. |
| Give an agent the fleet as MCP tools | `mcp` (register with `claude mcp add --scope user imperatorium -- imperatorium mcp`) | For agents, not people. |
| Run the global hotkey in a terminal, or raise the window once | `hotkey [--once] [--hotkey KEYS]` | Settings > Palette sets the hotkey itself. |
| Stream Deck: preview the keys as PNGs, set the brightness, draw once | `streamdeck [--preview DIR] [--brightness N] [--once]` | Settings only chooses which projects are pinned to keys. |
| Open or raise the window | `open` | This is how you get to the window. |

## Setting up and taking down

These run before there is a dispatcher to serve the window, or they remove
it, so they can only be commands.

| Task | Command |
|---|---|
| Install: binary, config, Claude Code hooks, mod, service | `install [--yes] [--dry-run] [--root DIR]... [--no-service] [--no-copy] ...` |
| Uninstall (and with `--purge`, remove config and state too) | `uninstall [--yes] [--dry-run] [--purge]` |
| Check prerequisites and what is installed | `check` |
| Only the Claude Code settings.json edit | `install-hooks --settings F --native BIN [...]` |
| Run the dispatcher in a terminal for debugging, or as a separate copy | `run`, `serve [--state FILE] [--port N]` |

## For people working on Imperatorium

| Task | Command |
|---|---|
| Run the test suite from a checkout | `test [FILTER...]` |
| Lay out and sign a release folder | `release-package --version V --out DIR [...]` |
| Make a release signing key pair | `release-keygen` |

## Partly in the window

| Command | The window has | It lacks |
|---|---|---|
| `update [--check] [--channel preview] [--version V] [--rollback]` | Settings > Updates: Check now, Update, Check for a preview, Install preview, Install a version, Roll back | `--from` |
| `remote add HOST` | Settings > Remotes and Containers > Add a machine, with label, tunnel and installing Claude Code; a container (`--container`, `--ssh`, `--user`) from Containers > Set up… | `--no-restart` (the window offers a separate restart instead) |
| `send` | The prompt box, and the New Session dialog for routing to a project | `--mode inject\|launch`, `--dry-run` |
| `focus` | A session's Focus | `-p PROJECT` |

## Not tasks: run by Claude Code, the binary itself, or the tests

`hook`, `statusline` and `permission` are what Claude Code's hooks run.
`remote-channel`, `inbox-send` and `hook-relay` run on a remote machine over
SSH. `type-into` delivers a queued prompt into a Windows console.
`policy-decide`, `settings-check`, `slash-check`, `projects-check`,
`focus-check` and `sessions batch` are for the conformance suite and the
integration tests.

## Already in the window

`sessions`, `projects`, `queue`, `history` (with resume), `changes`,
`activity`, `pending` / `allow` / `deny` (the Decision Bar), `usage`,
`errors` (Insights), `hosts` (Settings > Remotes and Containers), `notify`
(Settings > Notifications), `new`, `resume`, `fork` (the session's menu and
the New Session dialog), `health` and `version` (Settings > Updates).

Added to Settings on 2026-11-30, from this list:

- `remote remove HOST [--purge]`: Remotes and Containers > Remove on each host.
- `update --rollback` and `update --version V`: Updates > Roll back (while a
  previous binary is kept) and Install a version.
- `start` / `stop` / `restart [all|dispatcher|streamdeck|hotkey]`: Service,
  with each part's state. Only from the dispatcher the service runs; the
  dispatcher is restarted or stopped there, never started.
- `voice status` and `voice fetch [--cpu]`: Dictation > Model files.
- `events`: Event log, the newest hundred, with a filter.
