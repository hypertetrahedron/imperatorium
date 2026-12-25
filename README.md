# Imperatorium

One place to see every Claude Code session on this machine and the machines
you reach over SSH, and one way to send work to any of them without hunting
for its window.

Built for a desk running ~20 concurrent sessions across separate repositories,
spread over several Windows virtual desktops. The premise is that *finding the
window* is a symptom, not the problem: if you can dispatch without visiting a
session, and be told when one actually wants you, most of the hunting stops
being necessary.

![The Imperatorium window: sessions grouped by what they need on the left, the selected session's conversation in the middle, its status panel underneath](docs/images/window.png)

*Sessions down the left, grouped by what they need from you; the selected session's conversation, prompt box and status panel on the right. (Demo data.)*

New here? The [introduction site](https://hypertetrahedron.github.io/imperatorium/)
walks through what Imperatorium does, area by area. This README is the full
reference.

## What sets it apart

Most ways of working with Claude are built around one conversation.
Imperatorium is built around many of them at once, so you can see which
sessions need you next:

- **Every session, on every machine, in one list.** Local sessions, SSH
  hosts and containers, grouped by what each needs from you. Any one's full
  conversation, running tasks, cost and prompt cache are a click away, with
  no trip to its terminal. ([The window](#the-window),
  [Other machines](#other-machines))
- **Send work without visiting.** In the window, pick any session and type
  or dictate; it reaches that session even mid-turn. From a terminal, a
  script or another session, `imperatorium send -p "laser ledger" "run the
  tests"` reaches that project's running session, or opens one. Only a
  certain match acts without asking.
  ([How dispatch actually works](#how-dispatch-actually-works))
- **Other models as colleagues.** A session can hand part of its work to
  GPT, Gemini, Kimi, GLM or another Claude: "have this plan reviewed by
  gpt-6.2 sol". Each Helper is a real Claude Code session of its own, with
  hooks, approvals and this window, on your login or a provider such as
  OpenRouter. ([Helpers](#helpers-another-model-on-part-of-the-work),
  [Models from OpenRouter](#models-from-openrouter))
- **Build with one model, review with another.** A Relay builds in a
  worktree of its own, runs the project's check if you set one, then has
  another model review and the first fix, until the reviewers approve or
  the rounds run out (two by default).
  ([Relay](#relay-build-with-one-model-review-with-another))
- **Constellations: a set of agents from one file.** Name each agent once
  in a YAML file - its model, from Claude or any provider, its access and
  its instructions, or a Claude Code agent from `.claude/agents/` - and how
  they work together: a lead session that sends the others requests, or
  fixed steps the dispatcher runs. `imperatorium constellation start
  build-test-review "add CSV export"` starts the lot.
  ([Constellations](#constellations-a-set-of-agents-from-one-file))
- **Sessions that ask each other.** With the mod, a session can send
  another session or a Helper a request and get back the exact reply of the
  turn it started. It never arrives as you, and by default you confirm a
  request to a session in Fleet before it is delivered.
  ([Requests between sessions](#requests-between-sessions))
- **A map of the work.** The Task Map draws how the sessions, Helpers,
  Relays and requests on each task connect, the hosts each one reaches on
  the network, what each set to run later, and a timeline of their states.
  ([Map](#map-how-the-agents-on-a-task-are-arranged),
  [Scheduled](#scheduled-what-a-session-set-to-run-later))
- **Approvals that remove prompts, never answers.** An optional policy
  answers the cheap, routine asks. Everything else is the prompt you would
  have had, except an agent changing the approval machinery itself, which is
  denied. ([Auto-approval](#auto-approval))
- **Parallel work in separate checkouts.** By default a new session gets a
  git worktree of its own when its folder is taken, and Project changes
  shows which files two lines of work both touch before you merge.
  ([New sessions and worktrees](#new-sessions-and-worktrees))
- **One local binary.** The dispatcher listens on 127.0.0.1 by default, has
  no cloud service of its own, transcribes dictation on your machine, and
  its releases are signed. It runs beside ordinary Claude Code sessions
  rather than replacing Claude Code. ([Install](#install),
  [Dictation](#dictation))

## Install

You need [Claude Code](https://claude.com/claude-code) 2.1.234+ (2.1.224 on
macOS/Linux) and git. Claude Code 2.1.287+ adds
[the Imperatorium mod](#the-imperatorium-mod), which setup offers when it
finds that version. `gh`, Windows Terminal and Edge are optional; each
switches a feature on (PR badges, Resume/Fork tabs, a chromeless window).
Imperatorium itself is one Rust binary, `imperatorium`, with nothing else to
install: no Python, no virtualenv. The last version with a Python
implementation is the tag `last-python`. For a Claude Code without mods,
[v0.1.0](https://github.com/hypertetrahedron/imperatorium/releases/tag/v0.1.0)
is the last version built only on hooks, the statusline and each session's
socket; this one still works that way when the mod is not installed.
[ONBOARDING.md](ONBOARDING.md) walks through the whole thing step by step,
including other machines.

**From nothing** - the install script downloads the binary for this machine
from the newest preview, checks its SHA-256 against the release's manifest,
puts it in `%LOCALAPPDATA%\Programs\imperatorium` (`~/.local/bin` elsewhere)
and runs `imperatorium install`. Run the one line for your system; each block
has its own copy button.

Windows, in PowerShell:

```powershell
$env:IMPERATORIUM_CHANNEL='preview'; irm https://github.com/hypertetrahedron/imperatorium/releases/download/preview/install.ps1 | iex
```

Windows, in cmd.exe (when PowerShell's execution policy blocks the line above):

```bat
curl -fsSLo install.cmd https://github.com/hypertetrahedron/imperatorium/releases/download/preview/install.cmd && set "IMPERATORIUM_CHANNEL=preview" && install.cmd
```

Linux or macOS:

```sh
curl -fsSL https://github.com/hypertetrahedron/imperatorium/releases/download/preview/install.sh | IMPERATORIUM_CHANNEL=preview sh
```

Until 0.4.0 is released these take the preview channel
(`IMPERATORIUM_CHANNEL=preview`), the only builds published so far; once it
is, the links become `releases/latest/download/...` and the stable channel.
`IMPERATORIUM_VERSION=0.4.0` (or `-Version 0.4.0` to `install.ps1`) installs
that release exactly, for reproducible installs or to go back to one that
worked.

**Read it first** - each script is short. Download it and read it, then run
it. The script always puts the binary in place; `--dry-run` makes
`imperatorium install` only say what it would do to your config, hooks and
service (drop it to install for real).

Windows, in PowerShell - download and read:

```powershell
irm https://github.com/hypertetrahedron/imperatorium/releases/download/preview/install.ps1 -OutFile install.ps1; notepad install.ps1
```

then run:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1 -Channel preview --dry-run
```

Linux or macOS - download and read:

```sh
curl -fsSLO https://github.com/hypertetrahedron/imperatorium/releases/download/preview/install.sh && less install.sh
```

then run:

```sh
IMPERATORIUM_CHANNEL=preview sh install.sh --dry-run
```

macOS builds are experimental: CI builds them, but they have not been tested
on a Mac. The Windows and Linux builds are the supported ones.

`imperatorium install` asks where your projects live and which extras you
want (dictation, Stream Deck, auto-approval, the mod, statusline, tool hooks,
phone push, the global hotkey, start at logon). Then it copies the binary into
place, with the two Linux builds (x86_64 and aarch64) a remote Linux machine
runs beside it in `targets/` (on Linux, the other one: the binary itself is
the build for a host like it) - the install scripts download them, so a
Linux machine can be added at any time, whatever this one runs - writes `config.json` and `policy.json` from the built-in examples into
the config folder (`%APPDATA%\imperatorium`, or `~/.config/imperatorium`),
adds the hooks to `~/.claude/settings.json` (backing it up first) and
registers the service that keeps the dispatcher up: scheduled tasks on
Windows, a systemd user unit on Linux, a launchd agent on macOS. Every step
can be run again safely, and your existing `config.json` and `policy.json` are
never overwritten. Restart running Claude Code sessions afterwards so they
pick up the hooks.

| Command | What it does |
|---|---|
| `imperatorium check` | what is present and missing; changes nothing |
| `imperatorium install --dry-run` | what install would do |
| `imperatorium install --yes` | all defaults, no questions |
| `imperatorium uninstall` | hooks, mod and service; config and state stay |
| `imperatorium uninstall --purge` | ...and the config and state folders too |
| `imperatorium service status` | also `install`, `uninstall`, `restart` |
| `imperatorium remote add HOST` | onboard another machine (see [Other machines](#other-machines)) |
| `imperatorium remote check` | every configured host, piece by piece |
| `imperatorium update` | self-update from the releases; the manifest's signature and the binary's SHA-256 are checked |
| `imperatorium update --version 0.4.0` | a specific release, newer or older |
| `imperatorium update --rollback` | back to the binary before the last update |

Installing does not change PATH. `~/.local/bin` is usually on it already on
Linux and macOS; on Windows, use the full path
(`%LOCALAPPDATA%\Programs\imperatorium\imperatorium.exe`) or add that folder
to PATH yourself. The window needs neither: open `http://127.0.0.1:8792/`.

The Settings window does most of this too: Settings > Updates checks, updates,
installs a given version (newer or older) and rolls back; Settings > Service
shows the dispatcher, Stream Deck and hotkey and starts, stops or restarts
each (only from the dispatcher the service runs: a stopped dispatcher is
started again from a terminal, `imperatorium start`); Settings > Remotes and
Containers adds, tests and removes machines, and finds, sets up and tests the
containers on them and on this computer; Settings > Dictation checks and
downloads the worker and models; Settings > Event log lists the newest
hundred events. What still needs the command line is in
[docs/cli-only-tasks.md](docs/cli-only-tasks.md).

How releases are made, versioned and checked is in
[docs/releasing.md](docs/releasing.md); what changed in each is in
[CHANGELOG.md](CHANGELOG.md).

Hook entries in `~/.claude/settings.json` point at the installed binary, so if
you move it, run `imperatorium install` again.

To build it yourself, `pwsh rust/build.ps1` (Windows, PowerShell 7) or `sh rust/build.sh` makes
the binary and the two static Linux builds remote machines run (`cargo build
--release`, then each `--target *-unknown-linux-musl`; Rust's own rust-lld
links them, no cross toolchain needed); `imperatorium install` run from
`rust/target/release` does the rest and copies the Linux builds along. A
plain `cargo build --release` works too, but then a remote Linux machine
needs `imperatorium update` first, which fetches the Linux builds.

What the command line can do that the window cannot is listed in
[docs/cli-only-tasks.md](docs/cli-only-tasks.md).
## The window

```
imperatorium open                  # chromeless, via Edge --app= where there is one
http://127.0.0.1:8792/         # or just open it
```

Sessions down the left, the selected session's conversation in the middle, a
prompt box underneath (drag the line above it up to give it the chat's
room; double-click the line to put it back). Selecting a session shows what it actually said - text,
tool calls, tool results - so you can see what a blocked session is blocked on
instead of guessing from a status dot on another screen. What Claude writes
is rendered as Markdown - bold and italic, inline code, links, headings,
lists, quotes, code blocks and tables - by a small renderer in the window's own script, not
a library, so the page still loads with no network. Enter sends to that
session. The Send button's menu starts another session instead: Send to New
Session, Send to New Session with Context (a fork of this conversation), and
the same two in the background (ctrl+Enter and ctrl+shift+Enter). See
[New sessions and worktrees](#new-sessions-and-worktrees). The prompt
box keeps an unsent draft per session (in this browser), so switching away
mid-sentence and back loses nothing.

The chat shows the whole conversation, back through every compaction - each
one, including those Claude Code runs on its own while a session sits idle,
is marked by a folded "compacted here" divider holding the summary it kept.
What you send from the window shows as yours ("via inbox") even when it
reached a session mid-turn. A long conversation draws its latest 60 turns
first, with **show earlier** above them (jumping up past the first one
draws more), and the last few sessions you viewed are kept in the page, so
switching back to one paints at once; the dispatcher parses a transcript
again only when it has changed. Claude Code's own messages - a background task
finishing, a slash command's output, a subagent's report - are captioned as
such rather than as you. What another session, a Helper or Imperatorium sent into
the session - a request from another session, the reply to one this session
sent, a Helper's answer, another session's own message - is never drawn as
you either: it has a violet band and is named by who sent it ("reply from
Helper h-7fd359 to request q_54d87ff1 (completed)"), without the delivery
frames Claude Code and Imperatorium put round it (2026-12-14). In a Helper's
own conversation, its prompts are named as from the session that started it. A strip between the chat and the prompt box sets
how each kind of text shows - prompts, replies, thinking, tool calls, tool
results and Claude Code's own messages - as **Full**, **Compact** (one line,
click to open) or **Hidden**, remembered in that browser; at its right, ▲/▼
(alt+Up/Down) jump between your prompts. **Show Current Prompt** pins the
prompt the session is working on above the chat.

Every block of the chat has a copy button at its top right, shown on hover
(2026-12-14), and each code block in a reply has one of its own. It copies
the block's own text, not the page: a reply's Markdown as written, a tool
call's command or argument (an Edit's change after it), a result as the
window holds it (its tooltip says when that was cut short).

While the session is waiting on something, a drawer under the chat has a
tab for each running shell, Monitor and subagent. A shell's or Monitor's
tab shows the end of what it has printed. A subagent's tab shows what it
has said, a `> Tool what` line for each call it made and an `x` line for
each call that failed, read from its own transcript under the session's
`subagents/` folder. With several, an **Auto** tab comes first and follows
whichever wrote last. Drag the drawer's top edge to resize it.

A tile opens when you click it (not when the pointer passes over it), and
the open tile ends in a folded **Tasks** line - `Tasks · 2 shells · 1
subagent` - that counts everything the session has going. Since 2026-12-18
the [Map](#map-how-the-agents-on-a-task-are-arranged) draws most of it -
background shells, Monitors, subagents and teammates, the processes its
shells started, its Helpers, what it scheduled and its artifact watches -
and the **Map** button beside the header shows the session there. The list
keeps the rest: the tool call in flight, any hook failures, and work only
Claude Code's Stop hook reports (an MCP task, a workflow), named by its
description. An **artifact watch** is the live subscription Claude Code
arms on an artifact the session publishes, so comments reach it. Claude
Code reports a watch as a running monitor, but nothing waits on it: it is
not counted as a task and it does not hold back *waiting for you*. A named
subagent (a teammate) is counted only while it works: Claude Code keeps
listing it as running after it has gone idle, and the session's transcript
is what says which it is. The session list no longer nests a fork or a
Helper's session under its parent: its ↳ mark shows it on the Map.
What ended in the last half hour - with how it ended (done, failed, killed,
stopped, timed out) - waits under its own folded **Recently completed (N)**
row, so it never crowds the list until you open it. Click an item there, or
*Show output* on its Map pill or card, to see it in place of the chat:

- a shell's or Monitor's output, live, with **Copy output**, **Copy path**
  and **Ask Claude to stop it** (asked twice; it sends the session a prompt
  to use TaskStop);
- a subagent as a chat of its own - its task, every call and result, its
  replies - with its model, context, tokens and list-price cost;
- the processes beneath the session as a table: name, pid, age, CPU time,
  memory and executable, each with **End** (asked twice, and refused for a
  process the session did not start);
- a wakeup's prompt and when it fires; the MCP servers; the hook errors.

A finished item keeps its last output, marked with how it ended. The tool
call jumps to itself in the chat instead. A click anywhere else on the
tile, **Chat**, or Esc brings the chat back. Remote and container sessions
list their tasks too, read on their own machine (processes are local only).

Under the Send buttons, a status panel (click its line to fold it; folded,
the line still names the model and the permission mode) shows the
selected session in more detail than its tile: subagents, backgrounded
commands and Monitors still running, the shell processes under it, whether
its prompt cache is still warm and for how long (and its lifetime: 1 h or
5 min), context, cost and token
totals, model, permission mode, prompts and turns, age, compactions and
branch. Background work and the cache come from the session's transcript
(`sessionstat.rs`, read incrementally), context from the
statusline, and cost and tokens from the transcripts: the whole session,
subagents included, estimated at API list prices (`costs.rs`).

Spend comes in two parts, both read from the transcripts, so a restart loses
neither. **Global** is everything sent from this machine in the account's
windows: the 5-hour and 7-day windows on a Pro or Max subscription, the
calendar month on any other account. **Current sessions** is the sessions
open in Imperatorium, each over its whole life. The sidebar meter shows only
its bars until you click it; then it also shows both spend lines (the detail
is in their tooltips) and a **model mix**: a stacked bar for each window and
for the open sessions, splitting output tokens by model family (haiku,
sonnet, opus, fable, other) in cost order, after claude-lens's model mix
chart. Click again to fold it. With a provider key in Settings > Providers,
the meters show it beside Claude's windows: Claude's rows read "Claude 5h" and
"Claude 7d", and an OpenRouter row shows the share of the key's limit used
(its tooltip has the dollars left, and spent today, this month and in all),
so you can pick the service with room left. The Chat Matrix's status tile starts with the
same bars and model mix, then shows both spend parts in full. Usage from claude.ai or other machines isn't
in these transcripts, so it shows only in the meters' percentages. The last
rate-limit reading is kept in `limits.json` beside the state file, so the
meters are back as soon as the dispatcher restarts.

Every local tile carries the same at a glance: `-58` is the minutes until
the prompt cache expires (gone once it has), and `0/2/1/0` counts subagents /
background shells / monitors / shell processes while the session's process
lives - anything but zeros means other work is in progress. A session that
scheduled its own next turn (`/loop`'s `ScheduleWakeup`, or `CronCreate`)
shows `wakes 20m`: it is idle, but not waiting for you. Hover any of them for
the long form. The panel's line (the one left when it is folded) says the
cache the same way, `cache -58m`, and ends with the tile's totals.

Conversations are read straight from the session transcripts by the binary,
in the same message order Claude Code shows. That includes what the public
readers drop: prompts that arrived through the inbox, prompts folded into a
running turn, and everything before a compaction. These are fields Claude
Code does not document, so a Claude Code release can move them; the goldens
(see below) pin what is read today.

Tabs above the conversation show the session's **Changes** (git status and
diff), its **Activity** (every tool call, what failed and why) and the
project's **Worktrees** (the branches new sessions are given, each with
the branch it was made from, the sessions working in it, and merge into that
branch, PR and discard). A session in a worktree can also merge it back from
the View menu, which opens any session's folder in VS Code too; History names a
worktree's sessions under their project. The header offers Resume (in a new tab or in the
background) for a session that has finished; forks are in the Send button's menu. **Queue** (alt+Enter) holds a prompt until the session's current
turn ends. The sidebar groups by state or folder, pins, archives and
filters; each tile says what the session is doing now, its context use and
its PR. A session between turns that still has a background command running
shows as working ("waiting on a background task"), not idle. The 5h and 7d
usage bars carry a tick showing how far through each window the clock is, and
a reset that is not today names its weekday. When a window resets, its bar
drops to 0% and waits there (the tip says so) until a session's status line
reports the new window. Each session's status line carries the figure from its
own last response, so a session that has sat idle is behind the others: within
a window the bars only climb on a session's report, and the account's own
figure (asked of Anthropic every five minutes, as below) is the one that can
set them right. Only a claude.ai Pro or Max plan
has those windows (and a Claude apps gateway its spend limit); a session on
AWS Bedrock, Google Vertex AI, Microsoft Foundry, an API key or a gateway, or a
Team or Enterprise login, has none, so the space names the plan instead -
"AWS Bedrock" - and beside real bars it adds "also AWS Bedrock - no limits".
The statusline script reads the provider from the session's environment
(`CLAUDE_CODE_USE_BEDROCK` and the like), the model id is the fallback, and
the Team or Enterprise plan comes from `organizationType` in `~/.claude.json`.

A usage-based Team or Enterprise login has an admin's monthly budget that no
statusline carries, so the dispatcher asks Anthropic for it every five minutes
(`GET /api/oauth/usage`, the call Claude Code's `/usage` and the desktop app
make) with the login's token from `~/.claude/.credentials.json`, and shows it
as the **spend** meter - "$558 of $1000 left (monthly)" - with the usual
80%/95% budget alerts. A Pro or Max login is asked too, and its 5h and 7d
figures from the same answer go to the bars. The token is only read, never refreshed (Claude Code
owns it); an expired one waits for Claude Code to renew it, and on macOS,
where the login is in the keychain, there is no meter. The endpoint is
undocumented: an answer this does not recognise shows nothing rather than a
wrong number. `IMPERATORIUM_ACCOUNT_SPEND=off` turns it off.

**Usage from elsewhere.** The plan's windows count every use of the login,
wherever it runs: a benchmark in Docker on a host, a script given the login's
token, another machine, claude.ai. A Pro or Max login is asked for its windows
the same way every five minutes, whether or not a session here is running, and
each reading is set beside the spending Imperatorium can see: this machine's
transcripts (Claude models only), plus what host sessions and Claude Helpers
on hosts added. When a window rises much faster than that explains, a red
line under the meters says so - "7d: +15.2% in 20 min from outside
Imperatorium (~33%/h)" - and the same goes to the phone and the voice once
every three hours while it lasts, and into the event log (`unseen_usage`).
The `spend` MCP tool reports it as `unseen`. A window is judged over the
readings of the last hour, at least 20 minutes of them. How far a dollar moves
each window is learned from stretches where everything was seen (a low
quantile, kept in `unseen.json` beside the state, so a stretch that had
something unseen in it does not teach a rate that hides the next); until
enough are learned, a generous stand-in (the smallest plan's) is used, so
only a rise no session here could explain is named. It cannot say what the
other use is, only that the login is being used somewhere Imperatorium does
not see.

A project with more than one session open gathers them under a node named
for the project, its tiles indented beneath it and named without the
project (`5b`, `fizzy-wondering-lark`). The node carries one dot per
session, so how many there are and what each is doing reads at a glance;
clicking it folds the family away and clicking again shows it all;
double-clicking hides only the sessions waiting for you (both remembered in
this browser). The family sits in the group of its most
urgent member. A session started in a worktree (`claude --worktree`, or
any linked worktree) counts as its repository's and carries a branch icon:
its made-up name `<worktree>-<id>` is shown as `<project>-<worktree>`,
while a name someone chose is kept. Grouped by folder, the list becomes that
tree outright: every project gets a node, even with one session.
On the Stream Deck the same session takes a key under its project's name.

![The Changes tab: branch, changed files and the diff against HEAD for the selected session](docs/images/changes.png)

*The Changes tab of the same session. (Demo data.)*

The gear at the top left of the sidebar opens **Settings**, a window of its
own (categories on the left, the chosen one on the right, and *Find a
setting* above them) for what you would otherwise edit in `config.json`: project folders,
Send As Typed, quick phrases, background-session options, notifications, usage alerts, dictation, remote
sessions, the palette hotkeys and the Stream Deck's pinned projects. Each
setting says when it takes effect; notifications, alert thresholds and
background options apply at once, the rest after the restart the window
names. A save checks every value first and changes nothing if one is wrong,
keeps the previous file as `config.json.bak`, and keeps its `_comment` keys.
Some things are left to `config.json` by design: the auto-approval rules
(`policy.json`), a bypass permission mode, the ntfy token, and removing
remote hosts (`imperatorium remote remove`).
The bottom of the window lists every keyboard shortcut, with the ones you
can set showing their current keys.

![The Settings window's keyboard shortcut list, grouped by where each key works](docs/images/shortcuts.png)

*The shortcut list at the bottom of Settings. (Demo data.)*

**Quick phrases.** In the prompt box, the quick-phrase shortcut (Ctrl+Space
unless you change it) opens a list of your stock phrases - "implement as
recommended", "continue as recommended" and whatever else you add under
Quick phrases in Settings, one per line. Type to filter, then Enter, a
click, or 1-9 before typing puts the phrase into the box at the cursor;
nothing is sent until you send it. To set the shortcut, click its field and
press the keys; one the window already uses (Ctrl+Enter, Ctrl+K, Alt+1-9, ...)
is refused.

![The quick phrase list open over the prompt box, with five stock phrases](docs/images/quick-phrases.png)

*Ctrl+Space in the prompt box. The phrases and the shortcut are set in Settings:*

![The Quick phrases section of the Settings window: the shortcut and one phrase per line](docs/images/settings.png)

Next to it, the grid icon shows the **Chat Matrix** where the chat goes
(click again to go back to the chat), with a tile for every running session.

![The Chat Matrix: a tile per running session with its latest replies, outlined in its state's colour, and a status tile with the usage meters, model mix and cost](docs/images/matrix.png)

*The Chat Matrix in the chat's place. (Demo data.)*

**Pop out**, at the top right while it shows, moves it to a window of its own
that can sit on another screen; the icon then stays lit and brings that window
forward. Close that window and the icon shows it in the chat's place again.
The grid is whichever one makes 1-by-1.5 tiles biggest for the space it has;
the tiles then stretch to fill it. Each holds only Claude's
replies, newest at the bottom with a dashed rule between turns (older
replies run off the top; the mouse wheel scrolls back to them, with no scroll
bar, and a tile left at its end keeps following), and under them the one step in
flight: a tool call while it runs, or a thought while it lasts. A working
session with neither says what it is waiting on instead, such as
`waiting on 1 background shell · 1 process`.
Double-click a tile to open that session's conversation in the main window. Prompts, tool results and finished
steps are left out. Each tile is outlined in its state's colour: blue while
working, green while waiting on tasks, and a doubled outline for the states
that want you - white when complete, amber when it needs you, red when it
failed - which also say why. When the grid has spare cells, they always come at the end and become
one status tile: the usage meters and model mix, what the open sessions
have cost and how many tokens they have used over their whole lives, this
machine's spend in each of the account's windows, and each session's
share. By default the status tile keeps a cell of its own even when the
sessions fill the grid; Settings > Chat > **Always show cost in the matrix**
(`chat.matrix_status`) off shows it only in spare cells. The
condensing is done by the dispatcher (`matrix.rs`, `GET
/api/matrix`), so the page polls one small answer.

**States.** Every tile's mark is a colour and a shape, so it reads without
colour too:

| Mark | State | Means |
|---|---|---|
| blue dot | working | in a turn |
| green ring | waiting on tasks | idle, but a background shell, monitor, subagent or scheduled wakeup it started is still pending; it comes back by itself |
| grey double circle | complete | its turn ended and nothing is pending: your turn |
| amber diamond | needs you | blocked on you: a permission prompt, a question |
| red cross | failed | the turn failed |
| grey check | reviewed | it wanted you and you have read it (see below) |
| grey ring | ready | opened, never given work |
| grey dash | finished | a background job that ran to completion |

Complete, needs you and failed count as wanting you: the title's count,
notifications, n for the next one and the Stream Deck (white, amber) all
follow them. Complete is decided by the dispatcher
the moment the turn ends, rather than when Claude Code's minute-later
`idle_prompt` arrives, which it may never do.

**Keys:** j/k move through the session list, n (or alt+N from anywhere)
goes to the next session waiting for you, alt+1-9 picks the nth tile, /
filters, and ctrl+K opens a palette to jump to any session by name. A
session that finished a turn while you were looking elsewhere carries a
**new** badge until you open it. A session that is waiting for you is marked
**reviewed** once its chat has been on screen, read to the end, for a moment
and a half with the window in front (no click needed): a hollow grey diamond,
no amber bar, no Matrix outline, no Stream Deck colour or notification, until
it next needs you (`POST /api/reviewed`). Looked at but no time for it now?
The open tile's ↺ marks it **not reviewed**: back to waiting for you (or
complete) as it was, and it stays so until you have opened another session
and come back (`POST /api/unreviewed`). A question or permission request in
the Decision Bar under the chat may come from any session, not the one open:
the tile that asked is shaded in the bar's colours (its folded project node,
if it is folded away) and scrolled into view, and pointing at the card
points the tile out further. The window's title counts the sessions
waiting for you, "(2) Imperatorium", and its tab icon takes the most urgent
state's colour and shape. A tile also warns `cold 178k` when a context sits
behind an expired prompt cache, and a bar at the chat's bottom edge (where a
permission or question shows) says so in words, with what the next prompt
costs; carry on, or send /clear to start afresh. When the context is nearly
full, that is said above the prompt box. By default that is
said for any size of context; Settings > Chat > *Cache-expired warning from
(tokens)* sets a floor. The session list arrives over server-sent
events (`/api/stream`), so a session asking for you shows at once; the page
falls back to polling if the stream drops. An idle list is re-read at most
every 5 s (hook events still wake it at once, never
more than once in 2 s), because each re-read runs
`claude agents --json` and so starts a `claude.exe` and its `git` children.
At 1 s that was a steady ~1 new process a second.

**ctrl+F** (or the find box under the chat) searches the open conversation -
all text, tool calls only, or failed results only - and steps between
matches, newest first. In the **Changes** tab, click a line of the diff to
leave a comment on it; the comments go to the session as one prompt, or into
the prompt box to edit first.

**history** searches every past session, narrowed to one project folder
(its worktrees included), sorted by when it was last active or started,
by title or length, and limited to a recent stretch; `/resume` opens it on
the current session's folder. **insights** tallies tool
failures across projects, estimates what the last 7/30/90 days of tokens
would cost at API list prices (by day, project and model, from the
transcripts). The phone, spoken and desktop alerts are switched on in the
Settings window (gear), under Notifications.

## What it does

- **Registry** - every live session, its project, and whether it is idle,
  working, or blocked on you. A session between turns that still has a
  background command running (a build, a test run, a `Monitor`) shows as
  working - "waiting on a background task" - not idle, since it wakes when
  that command exits. Found by counting the shells under its `claude`
  process; background subagents run in-process and are not seen.
- **Attention** - Claude Code hooks push `permission_prompt`, `idle_prompt`
  and `agent_needs_input` here the moment they happen, so the window shows what
  is waiting and for how long. Claude Code 2.1.303+ no longer sends
  `idle_prompt`, so the dispatcher raises it itself a minute after `Stop`
  when the session is idle with nothing running in the background and no
  self-scheduled wakeup pending.
- **Reload on restart** - each dispatcher has a random boot id (in the pages
  and in `/api/health`); an open window, Matrix, Map or Settings page that sees it
  change reloads, so it never keeps running the last dispatcher's code.
- **Dispatch** - "project: laser ledger, implement the new feature as
  recommended" is matched to a project and delivered to that project's running
  session. With no session running, it opens one with the prompt pre-filled.
- **The window** - one page at `http://127.0.0.1:8792/`, served by the
  dispatcher and needing no network: the session list, the conversation, the
  Chat Matrix and the Map. The Matrix and the Map each pop out to a window of
  their own for a spare monitor.

## Requirements

Claude Code 2.1.234 or later on native Windows (2.1.224 on macOS/Linux) - that
is when a session's inbox became reachable. Claude Code 2.1.287 or later for
the mod, which is optional. Nothing else: the binary is self-contained. The
optional dictation worker (`imperatorium-voice`) is fetched with `imperatorium
voice fetch`.

## Running it

`imperatorium` is the one front door: service control, sessions, approvals,
setup and tests.

```
imperatorium help                      # every command and its parameters
imperatorium help send                 # one command in full
imperatorium status                    # service components, and is the dispatcher up
imperatorium restart [dispatcher]      # stop then start (all, or one component)
imperatorium stop | start [COMPONENT]  # stop stays stopped: the task is disabled
imperatorium open                      # raise the window, or open it
imperatorium sessions                  # live sessions
imperatorium send -s NAME "prompt"     # or -p PROJECT; --dry-run to see the route
imperatorium resume | fork | new ID    # sessions by id, id prefix or name
imperatorium pending; imperatorium allow ID
```

The HTTP commands take `--json`, and `IMPERATORIUM_URL` points them at a
dispatcher other than `http://127.0.0.1:8792`.

The pieces underneath, run directly:

```
imperatorium run                       # the dispatcher, here, on http://127.0.0.1:8792
imperatorium install --dry-run         # show what would change, hooks included
imperatorium hook | statusline | permission    # what Claude Code runs (they read stdin)
```

Tests are Rust and node, in three tiers run by
[cargo-nextest](https://nexte.st) (`cargo install cargo-nextest --locked`),
whose profiles in `rust/.config/nextest.toml` say which test is in which:

| Tier | When | Command (in `rust/`) | Takes |
|---|---|---|---|
| quick | every commit | `cargo nextest run -P quick` | ~10 s once built |
| PR | before a pull request; CI on every push and pull request | `cargo nextest run` | ~1 min |
| release | before a release; CI on a tag | `cargo nextest run -P release --run-ignored all` | ~2 min |

The quick tier is the unit tests (less those that run git or PowerShell),
the goldens of the pure checks, hooks and install, the core HTTP surface and
its gates, and the window's JavaScript. The PR tier is everything else. The
release tier adds the `#[ignore = "release tier: ..."]` tests (the local
private corpus). Turn on the quick tier before each commit with
`git config core.hooksPath .githooks`.

Without nextest, `cargo test --workspace` runs the PR tier's tests, one test
binary after another (several minutes), and `-- --include-ignored` the
release tier's; `imperatorium test` runs `cargo test` in a checkout. CI runs
the tiers that way: under nextest on the Windows runner every PowerShell a
test starts took ~20 s. Also:

```
node --test imperatorium/web/tests/*.test.mjs     # the window alone; needs node
cd rust && cargo clippy --workspace --all-targets -- -D warnings   # CI gates on this
```

A test that needs node or `sh` and finds none says so and passes; with
`IMPERATORIUM_REQUIRE_TOOLS=1` (CI sets it) it fails instead. The goldens
were recorded in US Eastern time, and the twins compare the clock times they
print: on a machine in another zone those fail (CI sets the zone). No test
command builds the stand-ins the tests run (fakecli, the fakessh example):
`cargo build --workspace --examples` first, as the hook and `imperatorium
test` do; the harness refuses a fakecli older than its source.

CI (`.github/workflows/check.yml`) builds and tests with `--locked` on a
pinned toolchain (`RUST_TOOLCHAIN` there), on Windows and Ubuntu, runs
`cargo audit` on both lockfiles, and measures line coverage with
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) (reported in the
run summary and as an artifact, not gated). The same locally:

```
cargo install cargo-llvm-cov && rustup component add llvm-tools-preview
cd rust && cargo build -p fakecli --target-dir target/llvm-cov-target
cargo llvm-cov --workspace --html     # report in target/llvm-cov/html
```

The suite starts many processes. Run it in a console of its own, not one
another tool shares and may interrupt.

The goldens under `rust/imperatorium/tests/golden` are the specification; see
the `README.md` there.

Individual pieces can be asked on their own, which is usually the fastest way
to see what is wrong:

```
imperatorium sessions --json            # what is running
imperatorium projects                   # the catalogue
imperatorium send -p "gem trip" --dry-run "fix it"   # what would it match
```

## HTTP surface

Every POST route has a gate, listed in one table (`ROUTES` in
`rust/imperatorium/src/server/route.rs`); a path missing from it is 404, so
a route cannot be added without choosing one:

- **window** - only the window's own request (its Origin and the page's
  token): Settings (`/api/settings`, providers, remote hosts, service,
  updates), Stop and Stop All, Send As Typed, `/api/spawn`, `/api/close`,
  `/api/worktree`, `/api/open_path`, `/api/kill_process`, `/api/ask`,
  `/api/session/op`, `/api/constellation/dismiss`.
- **person** - the window, or a process that is not inside a Claude Code
  session or Helper (the CLI at a terminal, the Stream Deck):
  `/api/decide`, `/api/new`, `/api/resume`, `/api/constellation/new`. Read off the connection's
  owning process and its ancestors (a `claude` process, a pid a session file
  names, a running Helper's), never from the body; on Windows a caller whose
  process cannot be read is refused.
- **any** - the handler decides: dispatch, the queue, Helpers, Relays,
  constellations (a session may start a flow one, never a led one),
  requests between sessions, watches and proposals, focus, prefs.
- **mod** - the mod's token: `/api/mod/beat`, `/api/mod/check`.

As before, the window's token keeps scripts and sessions from doing the
window's things by accident; it is not a wall against a process on this
machine set on forging it.

| Method | Path | Purpose |
|---|---|---|
| GET | `/` | the window |
| GET | `/api/conversation` | `?session=<id>&limit=N` - what a session said |
| GET | `/api/sessions` | merged registry (a snapshot up to 5 s old may be served) |
| GET | `/api/stream` | server-sent events: the merged registry whenever it changes |
| POST | `/api/mod/beat` | the mod's beat: state, usage, prompt acknowledgements; answers the prompts to submit and the status line (mod token) |
| POST | `/api/mod/check` | the permission policy's verdict on one tool call (mod token) |
| GET | `/api/projects` | the project catalogue, and `roots` (the project folders set; none: only the folders sessions ran in are listed) |
| GET | `/api/events` | recent attention events |
| GET | `/api/decisions` | recent auto-approval verdicts |
| GET | `/api/hosts` | configured hosts and their reachability |
| POST | `/api/remote/refresh` | poll every remote host now, parked or not |
| POST | `/api/remote/test` | `{host, tunnel}`: probe one host, as `remote check` rows (Settings window only) |
| POST | `/api/remote/add` | `{host, label, tunnel, install_claude}`: start `remote add` without questions (Settings window only) |
| POST | `/api/remote/key` | `{host}`: this computer's SSH key (made if there is none) and the command that copies it to the host (Settings window only) |
| GET | `/api/remote/job` | that add's progress: its lines, running, added |
| POST | `/api/remote/remove` | `{host, purge}`: `remote remove HOST -y --no-restart [--purge]` as a job, for a host in `config.json` (Settings window only) |
| GET | `/api/job?kind=` | a Settings job's progress (`voice-fetch`, `remote-remove`): its lines, running, exit `code` |
| GET | `/api/service` | the service's parts (dispatcher, Stream Deck, hotkey): unit, state, installed; `can_control` (the live dispatcher the service runs) |
| GET | `/api/streamdeck` | the Stream Deck switch (`enabled`) and whether a deck process runs (`running`, asked within 30 s) and holds a deck (`connected`, `device`, `keys`); `beat=1&connected=&device=&keys=` is the process's own poll (the window switches it through `/api/settings`, `streamdeck.enabled`) |
| POST | `/api/service` | `{op, part}`: `imperatorium start\|stop\|restart PART` (`all` too; never `start dispatcher`), detached (Settings window only; the live dispatcher only) |
| GET | `/api/voice/status` | dictation's worker and the models the saved settings want, there or not; `devices=1` also asks the worker what it runs on |
| POST | `/api/voice/fetch` | `{cpu}`: `imperatorium voice fetch [--cpu]` as a job (Settings window only) |
| POST | `/api/update/apply` | `{}` the release the last check found, `{preview: true}`, `{version}` one release newer or older, or `{rollback: true}` (Settings window only) |
| GET | `/api/update` | this version, the last checks' answers, an update under way, and `previous` (the version `--rollback` would put back) |
| POST | `/api/remote/restart` | restart the dispatcher's own unit, so it polls a new host (Settings window only; the live dispatcher only) |
| GET | `/api/health` | liveness: `{ok, pid, boot}` - `boot` changes on every dispatcher start |
| POST | `/hook` | Claude Code hook events |
| POST | `/api/transcribe` | raw audio in, text out |
| POST | `/api/voice/warm` | `{}` - start the dictation process now (the mic was pressed) |
| POST | `/api/focus` | `{project}` or `{session_id}` - raise that session, or open one |
| POST | `/api/dispatch` | `{text}` or `{project, prompt}`, plus `mode`, `confirm`; a prompt starting with `/` is typed at the session's prompt instead (see below) |
| POST | `/api/typed` | `{session_id, prompt}` - Send As Typed; only from the window (its Origin and token), and only when turned on in Settings |
| GET | `/api/changes` | `?session=` - branch, changed files, diff against HEAD |
| GET | `/api/activity` | `?session=` - tool-call timeline and counts |
| GET | `/api/session_status` | `?session=` - background work, prompt cache, tokens and cost (the status panel) |
| GET | `/api/awaited` | `?session=` - the end of what each running shell and Monitor has printed, and what each running subagent has said and called (the process drawer) |
| GET | `/api/worktrees` | `?project=` - linked worktrees, ahead/behind/dirty |
| GET | `/api/worktree_diff` | `?project=&path=` - what a worktree's branch would bring |
| POST | `/api/worktree` | `{project, path, action: merge\|pr\|discard, force}` |
| POST | `/api/spawn` | `{kind: new\|fork\|resume, where: window\|background, session_id, cwd, prompt, plan, worktree, copy, model, provider}` - only from the window: start another session where the worktree rules put it; with `plan`, only say where. A `model` only a provider profile serves (or `provider` by name) starts it on that profile; a resume or fork stays on its parent's, in its parent's permission mode and effort (Settings > Background's mode and a provider's starting mode are for new sessions); the answer names the `permission_mode` it started in, and `expect`: the dialogs Claude Code will show in its terminal first (folder trust, new project MCP servers, CLAUDE.md imports from outside, the bypass or auto mode warning), which the window cannot answer |
| GET | `/api/preflight` | `?cwd=&mode=` - those dialogs for a session started in `cwd` in `mode`. A running session that has not sent a hook since its process started carries `terminal_wait` `{since, hints}` in `/api/sessions`: most likely waiting at one |
| GET | `/api/providers` | each provider profile: on, key set (masked), its models with context and prices, the key's credit, what failed |
| GET | `/api/providers/catalog` | `?name=&q=` - the provider's whole model list (those that take tools), searched |
| POST | `/api/providers/key` | `{name, key}` (checked with OpenRouter first) or `{name, forget: true}` (Settings window only) |
| POST | `/api/providers/save` | `{name, enabled, models, main, haiku, subagent, permission_mode}` into `config.json`'s `providers` (Settings window only) |
| POST | `/api/providers/refresh` | the model lists and credit, now (Settings window only) |
| POST | `/api/session/switch` | `{session_id, model, provider, permission_mode}` - an idle local session on a model another provider serves, or in another permission mode: closed and resumed by id there, in its own mode and effort unless `permission_mode` names another; answers `permission_mode` and `was_mode` (window only) |
| GET | `/api/history` | `?q=&folder=&sort=modified\|created\|oldest\|title\|size&days=` - search past sessions; also lists every folder with its count |
| POST | `/api/resume` | `{session_id, where: window\|background, fork, prompt}` |
| POST | `/api/new` | `{session_id, cwd, close}` - a fresh session in that project, in a new tab; answers its `session_id`. With `close`, the old session is then ended (typed `/exit`, killed if it stays) |
| POST | `/api/close` | `{session_id}` - end a running local session and its terminal tab; one no longer running is taken off the list (`how: "gone"`). A host's session is ended over SSH (`claude stop` for a background one, SIGTERM otherwise) and taken off the list; one with nothing running there just goes |
| POST | `/api/dismiss` | `{session_id, force?}` - take a local session with no process off the list until it starts again; `force` (Remove anyway) takes one off whose process still runs, or a host's that is not answering, ending nothing |
| POST | `/api/x/send` | `{to, text, attach?, wait?, key?, follow?}` - a request to a session or Helper; the receipt, with the reply when it ended within `wait`. The caller is read off the connection (Requests between sessions) |
| POST | `/api/x/start` | `{model, brief, attach?, access?, where?, fork?, name?, serve?, keep?, fresh?, budget?, wait?}` - a Helper, its brief its first request |
| POST | `/api/x/control` | `{target or request, action: stop_turn\|stop_all\|end\|compact\|cancel, expected_turn?}` - runs, or is proposed, per trust |
| POST | `/api/x/wait` | `{conditions: [{request}\|{relay}\|{session, state, after?}], mode: any\|all, seconds}` |
| POST | `/api/x/detach` | `{request, stop_if_own?}` - the caller stops waiting (its tool call was cancelled) |
| GET | `/api/x/sessions`, `/api/x/inspect?id=&turns=&cursor=`, `/api/x/models` | every session and Helper; one handle; the models start can name |
| POST | `/api/reviewed` | `{session_id}` - you have looked at a session waiting for you: it stops being flagged until it next needs you |
| POST | `/api/unreviewed` | `{session_id}` - undoes `/api/reviewed`: the session is flagged again as it was; `{unreviewed}` says whether it had been reviewed |
| GET/POST | `/api/queue`, `/api/unqueue` | prompts held until a session's turn ends |
| POST | `/api/queue/move` | `{session, id, by: -1\|1}` - send a queued prompt earlier or later |
| GET | `/matrix` | the Chat Matrix, popped out of the main window |
| GET | `/map` | the Map, popped out of the main window |
| GET | `/settings` | the Settings window |
| GET | `/api/quick` | the quick-phrase shortcut and phrases, for the prompt box |
| GET/POST | `/api/settings` | the settings form; POST `{changes: {key: value}}` checks them all, writes `config.json` (old copy in `.bak`) and applies what it can at once |
| GET | `/api/matrix` | every running session's replies and current step, plus total spend |
| GET | `/api/usage` | rate-limit windows and their pace (needs the statusline; the last reading survives a restart), plus `spend`: global and current-session tokens and estimated cost, `providers`: each enabled provider key's last credit reading (dollars used, limit, left, share used), and `unseen`: each window rising faster than the sessions Imperatorium sees explain (window, risen, minutes, seen_usd, explained, per_hour, learned, text) |
| GET | `/api/errors` | `?days=` - tool failures by cause, tool and project |
| GET | `/api/costs` | `?days=` - estimated cost by day, project and model, from transcripts |
| GET/POST | `/api/prefs` | pinned, archived, grouping |
| GET/POST | `/api/notify` | ntfy and speech channels, on/off |
| GET | `/api/pending` | parked permission requests; `POST /api/decide` answers one |
| GET | `/api/fleet` | every session as a few fields (state, waiting and why, doing, cost), the permission requests waiting, the active watches |
| GET | `/api/fleet/book` | watches, proposed and answered actions, what has fired |
| POST | `/api/fleet/watch` | `{op: add\|confirm\|pause\|resume\|remove, ...}` - anyone may add (it is proposed); only the window confirms or changes one |
| POST | `/api/fleet/action` | `{op: propose, action, session, prompt, reason}` from anyone; `{op: confirm\|decline, id}` only from the window |
| POST | `/api/ask` | `{question}` - only from the window: a tool-less `claude -p` answers from the fleet snapshot |

`mode` is `auto` (inject if a session is live, else launch), `inject`, `launch`,
`background`, or `dry-run`; any other mode is refused. With `session_id`,
`dry-run` says what a send to that session would do (`would`, `reachable`).
A session whose remote machine is not answering is refused with why.

`background` runs `claude --bg` instead of opening a window - work you want
done rather than a window you want to sit in. It runs in a worktree made
here, at `.claude/worktrees/<name>` on branch `worktree-<name>`, from the
branch checked out where the chosen session (`session_id`) works, else the
project's; that branch is noted in git config
(`branch.<worktree branch>.imperatoriumBase`), and the Worktrees tab diffs
against it and merges into it, in whichever checkout has it. Left to Claude
Code, the worktree would come from the remote's default branch. A folder
that is not a git repository runs the session in place. It still reports
through the same hooks, so it shows in the window and turns its key orange if
it gets blocked. Options for it live under `background` in `config.json`.

### New sessions and worktrees

The window starts other sessions from the Send button's menu, the New
session dialog (which can start one in the background), and Resume. All of
them go through `/api/spawn`, which decides where the session runs so that
two running sessions never share a checkout by accident:

| Case | Where it runs |
|---|---|
| New session, nobody running in the project's main checkout | The main checkout |
| New session, a session is running there | A new worktree from what the main checkout has checked out |
| With context (a fork) of a running session | A new worktree from the parent's branch |
| With context, the parent has ended and its folder is free | The parent's own folder |
| Resume, its folder is free | Its own folder |
| Resume, its folder is taken | A new worktree; edits it left uncommitted stay where they were |
| Not a git repository | The same folder, with a warning |

Before a worktree is made the window says so and offers to share the folder
instead (Settings > Worktrees turns that question off). A fork of a folder with
uncommitted files is always warned about: a worktree starts from the last
commit, so the fork would remember changes its folder does not have. Copy and
continue copies them in (they then exist in both places, and merging back may
conflict), or it can start without context. The new session's first message
starts with a short `[Imperatorium]` note saying where it is and what else is
running.

A fork of a session that is mid-turn starts from the end of its last finished
turn, so it never sees the turn still running. Only print mode can cut a
conversation there (`--resume-session-at`), so that fork's first message runs
as `claude -p` in the background-session permission mode, with its approvals
in the window like any background session's; a tab then opens on it, or a
background fork is left to continue with Resume in bg. See
`docs/print-mode-spike.md`.

Bound to `127.0.0.1`. POSTs must be JSON and must carry no `Origin` header: a
cross-origin `fetch` with a plain-text body is a CORS "simple request", so a
page you merely had open could otherwise drive this.

## The Imperatorium mod

`mod/imperatorium` is a [Claude Code mod](https://code.claude.com/docs/en/plugins/mods/overview):
a small TypeScript module Claude Code loads into every session (2.1.287+),
listed in `CLAUDE_CODE_PLUGIN_DIRS` in `~/.claude/settings.json` by
`imperatorium install` (it offers when it finds Claude Code 2.1.287+). It is the
dispatcher's hand inside each session:

- **Prompts from the window arrive as your own words.** A prompt sent to a
  session's socket arrives as another session's message (below), which
  Claude treats as someone else's request. With the mod, the dispatcher hands
  the prompt to the session's mod, which submits it with `$.prompt.submit`
  once the session is idle - as you, when you sent it from the window.
  Anything else - `imperatorium send`, the palette, a script, another Claude session
  calling the API - is still submitted framed as someone else's, because
  the window's page token is the only proof the dispatcher has that a person
  sent it. Send As Typed goes the same way, busy session or not.
- **State and usage, pushed.** The mod beats to `POST /api/mod/beat` every
  two seconds and at once when a turn starts or ends: busy or idle, and
  `$.session.usage()` - context, cost, the 5-hour and weekly limits - which
  feeds the same meters, pace and alerts the statusline did. The statusline
  is no longer needed.
- **A line under each session's prompt**: who else is waiting on you, and
  what is queued for this session. `/imperatorium` says whether the mod
  reaches the dispatcher.
- **The permission policy, in-process.** For a tool call the session's
  rules and mode would put to you, the mod asks `POST /api/mod/check`, which
  runs the same `policy.decide` as the permission hook, and only while
  auto-approval is on (`"decision_format": "object"`). No answer within 1.5
  seconds, or no dispatcher, leaves the session's own decision standing. The
  PermissionRequest hook stays: it parks what the policy leaves as an ask in
  the window, and answers AskUserQuestion, which a mod cannot.

Both endpoints want the token the dispatcher keeps in its state folder
(`mod-token`), which the mod reads from disk. A session without a live mod -
an older Claude Code, a remote host - is reached through its socket, as
before. The status panel's **link** row says which a session uses.

The window's **Stop** (or Esc in its prompt box) ends a working session's
turn as Esc at its terminal does: through the mod (0.3.0 and later) with
`$.turn.abort`, the beat's reply carrying the request and the next beat
saying what came of it; for a session without one, Esc is pressed in its
console, never twice within 3 s (Esc Esc there opens the rewind menu).
When the turn is already over and what still runs is a background shell it
started (Claude Code says `shell`, the mod says no turn), Stop says so and
opens that shell's task view, where Stop on the task or ending its process
finishes it.

A session started from an administrator terminal is marked **admin** on
its tile and in its header. Windows does not let a dispatcher that is not
elevated type into its console, so Close's typed `/exit` does not reach it
and Close ends its processes instead, one by one with TerminateProcess
(`taskkill /T` left one running), leaving its terminal tab open. Keys that
never arrived are not waited on. If even that fails, Close says to
type `/exit` in its own window or run `taskkill` from an administrator
prompt.

From 0.4.0 the beat's reply can also carry **ops**:
- a slash command from the window, run once with `$.command.run`;
- a read of the session's context breakdown, usage, status, settings or
  `/config` rows;
- one `/config` change, through `$.config.set`.

Each answer goes back on the next beat (`results`). Beats also carry the
session's command list (`commands`) for the prompt box. Only the window
can ask for a read or a change (`POST /api/session/op`, which needs its
origin and token).

`claude plugin validate mod/imperatorium` and `claude plugin test
mod/imperatorium` check and test it. `IMPERATORIUM_MOD_ENDPOINT` and
`IMPERATORIUM_MOD_TOKEN_FILE` point one session's mod at another dispatcher,
for testing.

## Fleet: Ask, watches and agent tools

One place to ask about every session at once, and to be told when
something happens, without an agent that acts on its own. (Why it is shaped
this way: `docs/research-super-agent.md`.) **Fleet** is the first row of the
session list; picked, it takes the chat's place: the watches as a folded
list at the top, then what waits for you to confirm, what happened
recently, and Ask's answers, asked in the normal prompt box. Its row says
how many proposals wait and how many watches are on.

- **Ask.** "Who needs me?", "what finished while I was away?" A
  `claude -p` with no tools, no hooks and no MCP servers reads a snapshot
  the dispatcher builds (each session's state, wait, current step, cost;
  the permission requests waiting; the recent events) and answers, naming
  sessions as links that open them. It spends your plan's usage, so it runs
  only when you ask, and only from the window. The model is `ask.model` in
  `config.json` (default `sonnet`).
- **Watches**, checked by the dispatcher itself every few seconds with no
  model in the loop: a session (or a project's, or any) *finishes its
  work*, *waits for you more than N minutes*, or *costs more than $N*. When
  one comes true it is pushed and spoken on the notification channels that
  are on, said in the window (and on the desktop, if desktop notifications
  are on), and logged as an event.
- **Proposals.** Ask, or an agent through `imperatorium mcp`, may propose a
  watch or an action from a fixed menu - queue a prompt, stop a turn,
  `/compact`, open the terminal. Nothing is watched or run until you
  confirm it in Fleet (a badge, *N to confirm*, says one is waiting); the
  dispatcher takes a confirmation only from the window's own page. A
  confirmed prompt is queued as any prompt is and arrives framed as another
  session's message, never as you, so it cannot approve anything. Nothing
  here answers a permission request or a question. Each answered action is
  logged to `actions.jsonl` beside `decisions.jsonl`; watches and
  proposals live in `fleet.json` beside the state.

**`imperatorium mcp`** makes any Claude Code session the "super agent": a
stdio MCP server over the same API, with 13 tools (2026-12-08):
`sessions`, `inspect`, `models` (reading), `start`, `send`, `control`,
`wait`, `relay` (acting, below), and `recent_events`, `spend`,
`project_changes`, `list_watches`, `propose_watch`. Text that comes from a
session's transcript or a reply is handed back marked as data, not
instructions. The Imperatorium mod brings it to every session (as
`plugin:imperatorium:imperatorium`). Without
the mod, register it once, for every project:

```
claude mcp add --scope user imperatorium -- "%LOCALAPPDATA%\Programs\imperatorium\imperatorium.exe" mcp
```

## Map: how the agents on a task are arranged

When a session starts Helpers, a Relay or a fork, or sessions send each
other requests, a task can have many agents on it. **Map** draws them
(2026-12-11). Its button, beside the Chat Matrix's in the sidebar header
(2026-12-12; amber while something on it needs you), shows it in the chat's
place, and **Pop out** moves it to a window of its own, as the Chat Matrix's
does:

![The Task Map: a row per session with the Helpers it started, a dashed request line to another session, and the hosts and a scheduled job at the end of each row, with a timeline underneath](docs/images/map.png)

*A session with two Helpers and a request to another session, the hosts each
row reached, a session's scheduled job, and the timeline. (Demo data.)*

- **Only what is active shows** (2026-12-19): a card while it works, waits
  on background work or needs you, or did within Settings > Task Map >
  Active window (60 seconds unless changed, 25 at least since remote
  machines report every 20); what needs you always, however long it has
  waited; a card while anything it started is active, so none is left
  without its starter; a session using a host, a running shell or monitor,
  an MCP server it called within the window, or a scheduled job that has
  not fired yet (a repeating one stays). An open request makes both its
  cards active. What is not active folds: under its starter into a *+N
  inactive* card, at a row's end into the *+N more* pill, and whole rows
  into the Map Bar's *N inactive* count; each opens with a click.
  Settings > Task Map > What is not active set to *hide* leaves them off
  instead. *Show inactive* in the Map Bar shows everything of the last
  hour, the inactive faded and with no lines to them. A card on the map
  but doing nothing itself is drawn a little quieter, and the card picked
  stays while it is picked. Its details say when it was last active; the
  timeline has the same cards as the map, so what is folded or left off is
  not on it either.

- **Each session you started is a row, its work a tree to the right**: a
  solid line from a session to each Helper, Relay or fork it started.
  More than five children fold into a *+N more* card until you open it.
- **Requests are dashed lines** from the session that asked to the one
  asked, blue while open, grey once they end (within the active window;
  *Show inactive* shows the last hour's). A card's details list all of its
  requests of the last hour.
- **Shared Helpers** (a named evaluator other sessions send to) sit in the
  row of the session that started them; a fresh evaluator's forks, one per
  request, fold under it.
- **A Relay is one card** with its steps (implement › check › review ›
  fix), the one it is on highlighted, and its round.
- **Overlaps:** a card whose worktree changes the same files as another
  card's says so in red - the same reading as Project changes, a minute old
  at most.
- **Started by a command** (2026-12-12): a session another session started
  with a command - `claude --bg` there, or through `ssh <host> '... claude
  --bg ...'` - hangs from it on a dash-dot line. The id `claude --bg`
  prints matches it exactly; failing that, its `-n` name on that host
  within minutes of the command (drawn fainter: probably). Finished
  sessions are faded and leave the map after an hour.
- **What a session has going itself** (2026-12-18, from its tile's task
  list): each of its subagents and teammates is a card of its own beside it
  (since 2026-12-22), named for what it was given; double-click one to see
  what it has said and done; its background shells
  and Monitors, the artifacts Claude Code watches for it and its MCP
  servers (one pill for them all; the status bar's MCP chip counts them)
  are pills at the start of its row's pills, before its hosts, never folded
  into *+N more hosts*. Its card says how many processes its shells started
  and when its hooks are failing. *Show output* (or *Show*) in a pill's or
  card's details opens it in place of the chat, as the tile's rows did.
  The MCP pill says which server is answering a call, or when one was last
  called; MCP servers never called do not keep a session on the map.
- **A request waiting for you to confirm** (one a session proposed, which
  Fleet also lists) is an amber dotted line; either card's details have
  **Send it** and **Decline**.
- **States** use the session list's marks; whatever needs you pulses
  amber. *Focus: needs you* fades everything else except what it hangs from
  and who it is waiting on.
- **Click a card** for its details: model, where it works, who started it
  and when, cost, what it is doing, its requests, and Open conversation,
  Stop turn, Compact and End (Stop Relay for a Relay). **Double-click** opens
  its conversation.
- **The timeline** under the map has a row per card on the map: working, waiting on
  background work, needing you, the Relay's check and review, from the
  dispatcher's own sample every few seconds over the last two hours (kept
  in memory, so it starts again when the dispatcher restarts).

- **Laid out by depth** (2026-12-13): each session you started is a row,
  oldest active first, with everything it started to its right, a column
  per level - a shared Helper sits in the row of the session that started
  it. Helpers and Relays whose starter is not on the map have a row of
  their own at the top, *No starter on the map*. Every line leaves the card
  that started or asked on its right side and enters the card started or
  asked on its left; lines run on their own tracks through the gaps between
  columns and rows, a line going backwards loops through a gap between rows
  (whichever crosses fewest lines), and where two cross, the vertical one
  bridges over the other. A dot marks where each line leaves a card.
  Clicking a card brightens what it started, what started it, what it asked
  or was asked by and the hosts it reached, and fades the rest.
- **Hosts** (the Network area, 2026-12-12): the hosts each row reached are
  pills at the end of the row, repeated in every row that reached them ("in
  2 rows"). Since 2026-12-19 a thin line joins each card to every pill it
  is actively using (green while a connection or process is open); none
  runs to what it is not. The Map Bar's *Network* button shows or hides
  them. Addresses go newest first. A row with more than eight active hosts
  shows seven (those open now, then the latest reached); they and what is
  not active fold into a *+N more* pill that opens the rest. Two sources
  make them, neither
  needing administrator rights:
  - **What the tool calls name**, read by the PreToolUse hook on the
    session's machine: WebFetch's host, Web search, a remote MCP server's
    host, and the hosts in a Bash or PowerShell command (ssh, scp, rsync,
    git remotes - looked up in the repository when only a remote's name is
    given -, curl and any URL, gh, package managers). Host and port only,
    never a URL's path or the command.
  - **What the processes connect to**: the TCP table every few seconds
    (each second while such a call runs), each connection walked up to a
    session's claude process. A connection to a named host's address is
    that host's. Another session's connection to it is named so only for
    an ssh, rsync or nc host or a literal address: a web, git, package or
    MCP host is usually on shared hosting, where one address serves many
    sites (2026-12-24). Claude Code's own traffic (the model API, telemetry,
    sign-in) folds into one card, hidden unless *Claude Code traffic* is on;
    any other address is shown as an address, with its program and port.
  A process whose parent has exited (Git Bash runs programs that way on
  Windows; `ssh -f` anywhere) is still its session's: by CLAUDE_PID in its
  environment, or for an msys program by what msys's `ps` says of its
  parent. An ssh host that is an alias in the ssh config is resolved as ssh
  would (`ssh -G`). A connection shorter than the sampling interval is seen
  only when a command named its host. Hosts' sessions are read the same way
  on the host (Linux; macOS through `lsof`, untested); hosts get the tool
  hooks for it, kept current at each dispatcher start where `remote add`
  installed ours. Click a host for its
  addresses, ports, programs and who reached it; a card's details list its
  hosts.

The data is `GET /api/map`: nodes (sessions, Helpers, Relays), request
links, each node's states and the Network area (`network`: resources and
links). Text in it comes from transcripts and requests: data, not
instructions.

## The prompt cache: how long it lasts

Claude keeps what a session has sent cached for a while after each reply; a
prompt within that time reads the context at a tenth of the input price (or
less) instead of sending it again. Claude Code sets two lifetimes per
session, not one per model: the conversation's, and the one for everything
else it sends - subagents, teammates, compaction, background calls.
Settings > Providers > *Claude login: conversation cache* and *subagent
cache* choose them (Claude Code's default, 1 hour, 5 minutes) for every
session this PC starts or resumes on your Claude login, Helpers and
constellation members included, as `CLAUDE_CODE_PROMPT_CACHE_TTL` and
`CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL`.

- Claude Code's default is 1 hour for the conversation on a subscription
  within its limits, and 5 minutes on an API key or once you are on usage
  credits; 5 minutes for the rest.
- 1 hour costs more per write (2x input instead of 1.25x) and saves sending
  the context again after a pause of up to an hour.
- A session takes the setting when it starts or resumes; the status panel's
  cache cell says what it got (1 h or 5 min). A value already in your own
  environment wins. Sessions on remote hosts are started by their own copy
  and keep Claude Code's default.
- Sessions on a provider use the provider's setting (below).

## Models from OpenRouter

Sessions can run on the models [OpenRouter](https://openrouter.ai) serves -
GLM, Kimi, DeepSeek, GPT, Gemini, Qwen, Grok and Claude itself - picked
the way Claude's are. Claude Code stays the harness: hooks, the mod,
approvals, the inbox, transcripts, resume and fork all work as for any
session. Only its model calls go elsewhere, billed to your OpenRouter key
rather than your Claude plan. (Why it is built this way, and what else was
weighed: `docs/research-openrouter.md`; what was checked against Claude
Code: `docs/openrouter-spike.md`.)

- **Set up:** Settings > Providers > OpenRouter: paste the key
  (openrouter.ai/keys) and Save key. It is checked with OpenRouter, then kept
  encrypted beside `config.json` (`secrets/openrouter.key`, DPAPI on Windows,
  mode 600 elsewhere) and only ever shown masked. Or from a terminal:
  `imperatorium provider set-key openrouter`.
- **Pick a model:** New session and `/model` list the profile's models
  under **OpenRouter**, below Claude's. Within one provider `/model` switches
  as usual. Picking a model on the *other* side - OpenRouter from a Claude
  session, or back - asks first, then ends the session and resumes the same
  conversation there (a new tab, or the background for a background
  session); it remembers everything so far. A session must be idle to
  switch. A background session carries on as a copy under a new id (Claude
  Code keeps a background session's options); the original stays stopped
  where it was. Tool-call ids another model wrote that Claude's API refuses
  (some of OpenRouter's hosts write `functions.Read:0`) are renamed in the
  transcript before it is resumed, so the conversation goes back to Claude
  too. A resume from History goes back to the provider and the model the
  conversation ended on.
- **What is offered:** a tested list (`imperatorium provider models
  openrouter` marks it). Settings > Providers adds any model OpenRouter lists
  that takes tools, removes and reorders them, and sets the default (what
  `opus`/`sonnet` mean on that provider), the model for background calls
  and subagents, and the mode its sessions start in (acceptEdits unless you
  change it): New session puts that mode in its list when one of the
  provider's models is picked, and your own mode back for a Claude model. A
  host where Claude Code's Bypass permissions disclaimer was never accepted
  refuses a background session in that mode; accept it there once
  (`claude --dangerously-skip-permissions`) or pick another mode.
- **The prompt cache:** each model's row says what its cache does - how long
  it lasts and what a read costs at the provider's prices. Through Claude
  Code only a Claude model's lifetime can be set: a profile that lists one
  offers *Conversation cache* and *Subagent cache* (Claude Code's default,
  1 hour, 5 minutes), written to its sessions' settings file. Other models
  are cached automatically, for as long as the host serving them keeps it:
  OpenAI's at least 30 minutes, the rest up to the host OpenRouter picks
  (OpenAI's 12-hour option and Kimi's 1-hour one do not pass through
  OpenRouter's Messages endpoint, which Claude Code uses; tried 2026-12-23).
- **Where it shows:** a badge on the tile and in the header, a **provider**
  row in the status panel. Context is shown against the model's own window
  (Claude Code's statusline assumes 1M for a model it does not know). Cost
  is the session's tokens at the price of the host that served each request
  (OpenRouter names it in the transcript; its hosts charge differently, and
  one serving a model more than one way is taken at its dearest), else at
  OpenRouter's list price. It is an estimate - Claude Code's own figure for
  these models is a guess - and what the key was actually billed is in
  Settings > Providers. The key's
  spend today, this month and what is left of its limit are in Settings >
  Providers, and the budget alerts (Settings > Usage alerts) apply to that
  limit as to the plan's windows.
- **When the plan runs low:** a 5-hour or weekly alert says, when a provider
  has a key, that a session can carry on with its models through `/model`.
- **Which models work:** `imperatorium provider qualify openrouter [MODEL...]`
  runs three small agentic tasks per model (a fix committed with git, a
  search handed to a subagent, a rename everywhere) in throwaway
  repositories, headless and without your settings, hooks or mod. It spends
  the key's credit (about $0.05-0.30 a model) and runs only when asked; the
  pickers then say "tested 3/3" or what failed.
- **Which models review well:** `imperatorium provider qualify openrouter
  --review [MODEL...]` has each model review four small changes with the
  Relay's own review brief:
  - three changes plant a bug (an off-by-one, an SQL injection, a wrong
    boundary), and one is correct;
  - a bug counts as found when the verdict is CHANGES and the review names
    the bug;
  - asking for changes to the correct change is a false alarm.

  The pickers and the Relay Plan Card then say "found 3/3 planted bugs".

How it works: a profile is one settings file
(`<state>/profiles/openrouter.settings.json`) that every launch path passes
as `claude --settings FILE` - new, resume, fork, `--bg` and the print-mode
fork. Its `env` points Claude Code at `https://openrouter.ai/api` and maps
the model aliases; its `apiKeyHelper` runs `imperatorium provider key
openrouter`, so the key is never on a command line or in a file Claude Code
reads; its `modelPicker` lists the models, so Claude Code's own `/model`
shows them; its `modelSettings` gives each model its real context window, so
compaction comes in time. The session reports the profile through its hooks
(`IMPERATORIUM_PROFILE`), which is how a resume finds it again. Your Claude
login stays signed in for every other session. Another Anthropic-compatible
gateway is one more entry under `providers` in `config.json` (a name,
`base_url`, `models`).

**On another machine** (a host with `"tunnel": true`), New session takes a
provider's model too. The key never goes to the host: the dispatcher pushes
the profile's settings and a random token for that host (kept in
`provider-host-tokens.json` in the state folder) to the host's own binary,
which writes them under `~/.claude/imperatorium`, readable by that user
alone. The host's key helper, `imperatorium provider key NAME --remote`,
asks the dispatcher for the key through the host's tunnel each time; the
hook-only listener there answers `/provider/key` for that host's token and
nothing else, and a wrong token is logged as an event. A host without a
tunnel cannot take a profile. Only the window starts a host's session on a
provider: a send from anywhere else stays on the host's own login.

## Helpers: another model on part of the work

A session can hand part of its work to another model and get the answer
back in its own conversation: "have this plan reviewed by gpt-6.2 sol",
"ask gemini why this test is flaky", "get a second opinion from opus". The
other model is a **Helper**, its own Claude Code session on its own
provider: Claude on your login, or any model a provider profile serves.
(Why it is built this way: `docs/research-multi-model.md`.)

**Using it.** You just ask. The session uses the `start`, `send` and
`wait` tools of `imperatorium mcp` and the `/helpers` skill. Both come with the
Imperatorium mod, so `install` sets them up with nothing to register.

**What the Helper gets.** The brief the session writes. Helpers see none of
the conversation unless it is attached, so exact material can be attached
instead of paraphrased:

| Attachment | What it adds |
|---|---|
| `last_plan` | The plan from plan mode. |
| `last_reply` | The previous reply. |
| `turns:N` | The last N turns. |
| `files:a|b` | Those files. |
| `diff:BASE` | `git diff BASE`, uncommitted changes included, and new untracked files' contents (up to 100 KB each, 400 KB in all). |
| `fork: true` | (a start option) The whole conversation: the Helper starts on a copy of it, cut at the last finished turn. For "carry this on with another model", not for an independent review. |

Attachments are read in the asking session's own checkout and conversation
when the call is made, and recorded with each part's sha256 and the
checkout's revision.

**What it may do.** Every Helper names its permission mode, so your own
default (bypass, say) never reaches one.

| Access | What the Helper may do |
|---|---|
| `read` (default) | Read the repository and run read-only git. Anything else it tries is refused, not asked. |
| `none` | Answer from the brief alone. |
| `write` | Do work: edit files and run commands, in `acceptEdits` mode, so its permission prompts park in the window like any session's. By default it works in a new git worktree made from the asking session's branch, and commits there. Its answer names the branch, and the work shows in the Worktrees tab to merge, open a PR or discard. `where: here` puts it in the session's own folder instead, only when asked. |

**Naming the model.** Models are named as people say them. "gpt-6.2 sol",
"opus 5.5", "kimi" and `openai/gpt-6.2-sol` all work. The name is matched
against Claude Code's own list and each provider's whole catalog. A Claude
model runs on your login, not a provider's copy, unless asked. A name that
fits several models is refused with the candidates; one that fits none
lists the nearest. Nothing is guessed. `latest`/`newest` picks the newest of
the rest of the words ("the latest Astra": by the provider's release date,
else the version in the id; two equally new are refused as several). Your
own names go in config.json `helpers.aliases` (`{"cheap": "kimi k2.7
code"}`). The `models` tool lists everything with prices and dates.

**The answer.**
- A session waits up to 25 minutes for it; Claude Code moves a long wait to
  the background after two minutes.
- If the Helper takes longer, its answer is queued into the session that
  asked and starts a turn there by itself, framed as a Helper's answer,
  never as you.
- A follow-up (`send` to the Helper) continues its own conversation.
- **Several can be waited on together**: `wait` on their requests with
  `mode: all`, or `any` for the first. This is for asking several models
  the same thing and comparing, or for letting two attempt a task.
- While a writing Helper waits for you on a permission prompt, the session
  waiting for it is told so, and can tell you.

**Stopping**, as Claude Code stops subagents:
- **Esc on the turn that waits for a Helper stops it**, as Esc stops a
  foreground subagent. Nothing is queued afterwards.
- **A Helper in the background keeps running and reports back**, as
  background subagents do. That is one the session started without waiting,
  or one whose wait Claude Code moved to the background after two minutes.
  Stop it from its row in the tile (Stop) or with `control`.
- **A Helper stops when the session that started it ends**, unless it was
  started with `keep`; a finished one it shared (`serve`) stops serving.
  `/clear` does not count as ending.

**On a remote host.** A session on a host with a tunnel uses the same
tools, and its Helpers run on that host, in its own checkout:
- When the tunnel comes up, the dispatcher gives the host its token (on
  stdin, kept 0600 at `~/.claude/imperatorium/provider-token`),
  registers `imperatorium mcp` in the host's Claude Code (user scope,
  pointed at the tunnel) and installs the mod there (below). Nothing to set
  up by hand.
- The host's MCP server calls through the tunnel with that token. Only the
  tool paths answer (`start`, `send`, `control`, `wait`, `sessions`,
  `inspect`, `models`, recent events, spend, project changes); everything
  else there is refused. A wrong or missing token is refused and logged.
- The caller must be one of that host's own sessions: by the session id it
  gives, or by its `claude` process among the MCP server's ancestors (a
  background session's MCP server is not told its id). A session the
  dispatcher has not polled yet counts once its SessionStart came through
  that tunnel. A host cannot act as a session on this machine or another
  host.
- The Helper is `claude -p` on the host over ssh, in the caller's folder,
  with the host's provider profile when the model needs one; a writing
  Helper gets a worktree there. Attachments are read on the host. Stop and
  Esc end it there (its pid is kept on the host while it runs), and its
  cost is read from its transcript there.
- `fork` and `last_plan` work as here (2026-12-09): the conversation is on
  the host already, beside where the Helper runs, so `--resume
  --fork-session` there finds it; it is read over ssh only for the cut (a
  turn still running is left out) and the plan (the host's
  `~/.claude/plans/<slug>.md`, else the plan in the conversation). A
  resumed conversation gets a new slug, so `last_plan` also tries the plan
  files its history names (here as well as on a host).
- **Requests to a session on a host** (2026-12-09) go through the mod, as
  here. `host-tools` puts the mod's files in
  `~/.claude/imperatorium/mod/imperatorium` on the host, adds that folder
  to `CLAUDE_CODE_PLUGIN_DIRS` in the host's `~/.claude/settings.json`
  (backed up first), and writes the host's token and the tunnel's address
  where the mod looks (`~/.local/state/imperatorium/mod-token`,
  `mod-endpoint`). It skips a host whose Claude Code is older than the mod
  needs, or one that runs a dispatcher of its own. Sessions load the mod
  when they next start; until a session's mod beats, it takes no requests.
  Its beats come through the tunnel with that token and are taken as
  `host/sid`, so a host's mod speaks only for that host's sessions. Stop
  (and `control` `stop_turn`, and cancelling a running request) reaches a
  remote session through its mod, as do slash commands (`control`
  `compact`, the window's commands) and the session reads; the mod's
  permission check answers "ask" there (auto-approval is this machine's
  policy).

## Requests between sessions

(2026-12-08, `docs/research-cross-session.md`.) A session can send a
**request** - plain text - to any other session or Helper and get its
reply: "ask the evaluator", "tell the ledger session to rebase onto main".

- **The reply is exact.** It is the final message of the turn that request
  started. The text carries a marker with the request's id; the target's
  mod (0.6+) reports which turn started from it and the answer that turn
  ended with. A turn of yours in between never lends its text. If the turn
  cannot be told apart, the request ends `outcome_unknown` rather than
  return the wrong reply. Only sessions with the mod take requests
  (`sessions` says), on remote hosts too once their mod beats through the
  tunnel; others are refused up front, never typed into a terminal.
- **It arrives as from another session, never as you**, so a target in
  auto mode does not take it as your consent.
- **Every call returns a receipt**: state (`proposed`, `queued`, `running`,
  `completed`, `completed_empty`, `interrupted`, `failed`, `rejected`,
  `expired`, `cancelled`, `outcome_unknown`), caller, target, timestamps,
  attachments' hashes. A `key` makes a retried call the same request. A
  long reply comes back as its first 20,000 characters, the rest paged
  with `inspect`. A reply nobody waited for is delivered into the asking
  session once, framed as data.
- **Never retargeted.** A request whose session ends or `/clear`s before it
  answers expires (or, with `follow`, goes on to the cleared session's new
  id).
- **Who asks is read off the connection**, not taken from what the caller
  says: the dispatcher reads the process that owns the request's TCP
  connection (Windows) and walks up its parents to a session's or Helper's
  claude process. A Bash command a session runs counts as that session.
  Helper and Relay starts take their parent the same way.

**Trust.** Settings > Helpers sets, for each kind of act on a session the
caller did not start, `off`, `propose` (it waits for you in Fleet, as
before) or `direct` (it runs at once and is logged):

| Setting | Default | Covers |
|---|---|---|
| `cross_session.read` | direct | reading another session's conversation and replies |
| `cross_session.message` | propose | sending it a request |
| `cross_session.command` | propose | `/compact` |
| `cross_session.stop_turn` | propose | stopping its turn |
| `cross_session.stop_all` | propose | Stop All on it |
| `cross_session.end` | propose | ending it |

- **Overrides** per project (`cross_session.projects.<path>`) and per
  session (`cross_session.targets.<key or name>`) in config.json.
- **View > Accepts Requests** on a session lets requests reach it directly
  whatever `message` says.
- **A session's own Helpers are always direct.** On a shared Helper, its
  owner may not cancel others' requests.
- **Only the window grants trust.** `/api/settings` takes no change at
  all from anything but the window, and `/api/prefs` no Accepts Requests
  change. Nothing approves a permission request or answers a question for
  another session: `/api/decide` refuses a session or Helper.

**Guards** (Settings > Helpers, applied at once; config.json `cross_session.limits`). Raise them for an exceptionally deep or wide pipeline:
- a chain of requests at most 4 deep (`depth`);
- 8 open under one root request (`per_root`);
- 10 waiting for one target (`per_target`);
- 60 minutes to be delivered (`queue_minutes`).

A wait that would wait on itself (A waits on B, which waits on A) is refused
at once: send without waiting instead.

**Shared evaluators.** Start a Helper with `name`, `serve`, `keep` and
`fresh`:

```
start {model: "gpt-6.2 sol", name: "evaluator", fresh: true, keep: true, brief: "You review diffs ... VERDICT: ..."}
```

Any session then sends `send {to: "evaluator", text, attach: ["diff:main"]}`.

- **With `fresh`**, each request runs as a print-mode fork of the evaluator's
  primed brief: requests do not see each other and run in parallel, and the
  primed session is never changed. Forks isolate history, not files, so a
  fresh evaluator answers from its brief and attachments (`access: none`)
  unless started with `access: "read"`; it never writes.
- **Without `fresh`**, requests queue and the Helper keeps one conversation.
- **Cost, measured 2026-12-08 on Haiku:** a fork read about 20,900 cached
  tokens and re-wrote about 5,400; a fresh session with the brief plus the
  request read about 20,400. Claude Code's own system prompt dominates the
  cache either way. So `fresh` is for isolation and parallelism, not
  savings, unless the priming turn is large.

**Stop All.** The View menu's Stop All… (or shift+click on Stop) stops
everything a session has going:
- its turn;
- the Helpers and Relays it started;
- every background shell, subagent, monitor and teammate, each with Claude
  Code's own TaskStop through the session's mod, with no model turn.

It asks once. It says what it stopped and what it could not, and the task
list marks each stopped task. The tile's per-task Stop uses the same path.
A session whose mod predates this is asked to stop the task instead. See
`docs/research-stop-all.md`.

**In the window:**
- A session's Helpers are cards on the [Map](#map-how-the-agents-on-a-task-are-arranged),
  beside the session that started them (since 2026-12-18 no longer rows of
  its tile's task list). Double-click one to open its conversation; one
  that has finished, whose session has left the list, opens read-only,
  with Resume to carry it on (2026-12-22).
- A Helper's own session is marked "↳ helper" in the session list; the mark
  shows it on the Map.
- An answer delivered into the session after the wait shows in its chat as a
  folded Helper Block: the model, the outcome, the cost and the title, with
  the answer beneath.
- Settings > Helpers turns them off and sets the limits below.

**Limits** are all in Settings > Helpers (`config.json` under `helpers`). None is set by default: a
Helper spends what the work takes, as the session that asked does.

| Setting | Default | What it limits, when set |
|---|---|---|
| `budget_usd` | none | One Helper. It is priced from its transcript at the provider's host price and stopped past the budget. Checked every 5 seconds, so one large request can go over. A session may also give a Helper a budget when you ask it to. |
| `max_budget_usd` | none | The most any one Helper may spend, whatever was asked. |
| `daily_usd` | none | One session's Helpers, per day. |
| `max_running` | none | Helpers running at once. |
| `nesting` | false | A Helper cannot start Helpers. |
| `enabled` | true | All Helpers. `false` turns them off. |

Each Helper is kept in `helpers/<id>/` beside the state: `helper.json`, the
briefs, the answer and the run's output. Starts and ends are events.

**From the command line:**

```
imperatorium helper start --model "gpt-6.2 sol" --attach diff:main --wait 600 "Review these changes for bugs"
imperatorium helper list
imperatorium helper show h-1a2b3c
imperatorium helper send h-1a2b3c "What about the migration?"
imperatorium helper stop h-1a2b3c
```

The HTTP API:
- `POST /api/helper`, `/api/helper/send` and `/api/helper/stop`.
- `GET /api/helper?id=&wait=S` waits up to S seconds for the answer.
- `GET /api/helpers?parent=` lists a session's Helpers.

## Relay: build with one model, review with another

A Relay runs one task through two models in a fixed loop, so nothing depends
on a model remembering the next step:

1. **Implement.** One model builds it, in a new git worktree made from the
   session's branch, and commits there.
2. **Check** (if given). The project's own command runs in the worktree,
   such as `npm test`. A failure goes back to the implementer first.
3. **Review.** Another model reads the diff since the work started, with
   the task and the implementer's account as a claim to check. It can
   change nothing. It ends with `VERDICT: APPROVE` or `VERDICT: CHANGES`.
4. **Fix.** The implementer gets the findings as claims to verify, fixes the
   real ones and says why it rejects the rest. Then the review repeats.

**When it ends:**
- It ends when the reviewer approves, or after the last round (2 by default,
  at most 5).
- The outcome (`approved`, `unresolved` with the last review, `failed` or
  `stopped`) is queued into the session that started it and starts a turn
  there, shown as a folded block.
- The branch is in the Worktrees tab to merge, open a PR or discard.

**Starting one:**
- **From the prompt box**, in plain words: "implement the new feature as
  described using claude opus 5.5 and then review with gpt-6.2 sol", with
  "up to N rounds" if wanted. Instead of sending it, the window shows a Plan
  Card: the task, which model builds and which reviews (found by name, as
  for Helpers), the rounds, and where the work goes. It has Start Relay,
  Send as a message instead, and Cancel. With no "using …", the session's
  own model builds.
- **From a session**, with the `relay` tool of `imperatorium mcp`.
  The session gets the outcome in its chat when the Relay ends.
- **From the command line:**

  ```
  imperatorium relay start --implement opus --review "gpt-6.2 sol" --rounds 2 --check "npm test" "Add CSV export to the report page"
  imperatorium relay start --review "gpt-6.2 sol,gemini 4 neon" --recipe gpt-review "Add CSV export"
  imperatorium relay plan "add export using opus and then review with gpt-6.2 sol"
  imperatorium relay list | show r-1a2b3c | stop r-1a2b3c
  ```

**A plan first.** "plan it with gpt-6.2 sol, then add CSV export using opus
and then review with gemini" adds a planning step. A read-only Helper on the
planning model reads the code and writes the plan, and the implementer gets
the plan attached to its brief. `--plan`, `plan` in the `relay` tool and a
recipe's `plan` do the same.

**Several reviewers.** "then review with gpt-6.2 sol and gemini 4 neon" (at
most three) reviews in parallel. It is approved only when every reviewer
approves, and the fixer gets every review, each labelled with its reviewer.

**A project's own check.** A start that names no check takes the project's
from `config.json`: `"relay": {"checks": {"gem-trip": "npm test",
"C:\src\api": "cargo test"}}`. The key is a project folder's name or its
path, and a worktree takes its project's check.

**Recipes.** A recipe is a named Relay in `config.json`:

```json
"relay": {"recipes": {"gpt-review": {"implement": "opus", "review": ["gpt-6.2 sol"], "rounds": 2, "check": "npm test"}}}
```

"add CSV export with recipe gpt-review" uses one, as do `--recipe gpt-review`
and `recipe` in the `relay` tool.

**Free wording.** A message the fixed phrases miss but that names a review
and two model families ("get kimi to build the export and have gpt look it
over") is read by Haiku. It runs as Fleet's Ask does: no tools, no hooks,
under a tenth of a cent. The Plan Card says the plan was read by a model.
A message naming one model ("have this reviewed by gpt") is sent at once
with no model call. `relay.planner: false` turns the planner off, and
`relay.planner_model` picks another model.

**How it runs.** The steps are Helpers, shown on the Relay's card on the
Map, with Stop Relay. The implementer's permission prompts park
in the window like any session's. The reviewer reads only. The same model
cannot review its own work. The Helper limits in Settings apply to each
step.

Each Relay is kept in `relays/<id>/` beside the state: `relay.json`, each
review and each check's output. The HTTP API is `POST /api/relay`,
`/api/relay/plan` and `/api/relay/stop`, and `GET /api/relay?id=` and
`/api/relays`.

A check runs unprompted, as you, in the Relay's worktree. The window and
`imperatorium relay start --check` name any; a session or Helper (the MCP
`relay` tool) only one `config.json` already lists, in `relay.checks` or a
recipe's `check` - leaving it out uses the project's own.

## Constellations: a set of agents from one file

(2026-12-20, `docs/research-agent-teams.md`.) A **constellation** is a set
of predefined agents working together, written down once in a YAML file and
started by one command:

```
imperatorium constellation new                    # copies the four built-ins into .imperatorium/constellations/, to edit
imperatorium constellation start build-test-review "add CSV export to the report page"
```

Each agent has its own model (any Imperatorium can name: Claude, or a
provider's), its own access (`none`, `read`, `write`) and its own
instructions. Every agent is a real Claude Code session, so it shows on the
Map, its permission prompts park in the window, its spend is counted, and
Stop ends it.

**Two shapes.**

- **Led** (`lead: NAME`): the lead is a new session in a terminal tab, one you
  can talk to. Its first message is its instructions, its members (name,
  description, access) and the task. It sends a member a request by its
  short name (`send {to: "coder", text, wait}`). A member is a Helper,
  started on the first request sent to it, and it keeps its own
  conversation between requests.
- **Flow** (`flow: [...]`): the dispatcher runs fixed steps, as a Relay
  does, and no model decides what happens next. Its outcome comes back into
  the session that started it, as a folded block.

**A flow in the session list** (2026-12-22). A flow opens and is prompted
as a session is:
- Started with no task, it opens a **Constellation Row** under Fleet that
  waits for one; picked, it takes the chat's place, and your prompt is its
  task. A flow started with a task gets a row too, for six hours after it
  ends; Close takes it off.
- Its view shows each run's task as your turn, then each agent's answer
  (the last one open), then how the run ended. *Open conversation* reads
  an agent's whole conversation - its tool calls and replies - read-only,
  with Resume.
- A prompt after a run ends is the **next run**: the same agents, in the
  same folder, keeping their conversations, so a follow-up reaches them
  with what they did. Each run is kept in `runs`. One that is running takes
  no task; one past its budget takes none.
- Each member's session is named for the work: *council · first: why does
  the cache miss?*.
- A session may give a task only to a flow it started, and may not open
  one without a task.

```yaml
version: 1
name: build-test-review
description: A lead splits the task; a coder builds, a tester tests, a reviewer checks.
where: worktree          # one worktree for the whole constellation (default when an agent writes)
budget_usd: 8            # the whole constellation: every member stops past it
lead: lead
agents:
  lead:
    model: opus
    access: read         # a lead that reads cannot edit (Edit, Write and NotebookEdit are disallowed)
    instructions: |
      Split the task into steps. Send each to the coder, then have the tester
      test it and the reviewer review git diff {{start}} ...
  coder:
    agent: implementer   # .claude/agents/implementer.md: its body, model, description, effort
    access: write
    instructions: Also run the checks and commit.   # added after the agent's own body
  tester:
    model: sonnet
    access: write
    instructions_file: roles/tester.md               # relative to this file
  reviewer:
    model: gpt-6.2 sol
    access: read
    description: Reviews a change; reads only.
    instructions: "Report real problems with file:line. End with VERDICT: APPROVE or VERDICT: CHANGES."
```

A flow's steps:

```yaml
flow:
  - step: planner                     # prompt: defaults to the task (then, later, the task and the step before's reply)
    prompt: "Plan this: {{task}}"
  - parallel:                         # at once; each one's reply is {{NAME.output}}
      - step: coder
        prompt: "{{task}}\n\nThe plan:\n{{planner.output}}"
      - step: docs
        attach: [diff:start]          # the change since the constellation started; any Helper attachment
  - review_loop:                      # check, every reviewer on the change, the fixer on their findings
      fixer: coder
      reviewers: [reviewer, second]
      check: project                  # config.json relay.checks; or a command; or left out
      rounds: 2                       # 1-5; approved only when every reviewer approves
```

**The file.**

| Key | Meaning |
|---|---|
| `version` | `1` (required) |
| `name`, `description` | Its name (lowercase, digits, `-`, `_`) and what it is for |
| `inputs` | More placeholders it needs: `--input NAME=VALUE` on the command line |
| `model`, `provider` | The default for agents that name none |
| `budget_usd` | The whole constellation's spend; its members are stopped past it |
| `where` | `worktree` (default) or `here` |
| `lead` / `flow` | One of them: the lead agent, or the steps |
| `agents.NAME` | `model`, `provider`, `access` (default `read`), `description`, `instructions` / `instructions_file` / `agent`, `can_ask`, `budget_usd`, `effort`; the lead also `permission_mode` |

- **Placeholders**: `{{task}}`, `{{name}}`, `{{id}}`, `{{start}}` (the commit
  it started from), `{{cwd}}` and the file's `inputs`, in instructions and
  prompts; `{{NAME.output}}` and `{{previous.output}}` in a flow's prompts.
  A placeholder it does not know is a mistake in the file.
- **`can_ask`**: whom an agent may send requests to. Left out, the lead may
  ask every member and a member asks no one. A member that may ask is told
  whom, and how.
- **`agent:`** reads a Claude Code agent definition by its `name` (or file
  name) from the project's `.claude/agents/`, its main checkout's, then
  `~/.claude/agents/`. Its body becomes the instructions; its `model`,
  `description` and `effort` are used unless the file sets them. Its
  `permissionMode` and `tools` are not: `access` decides, as for any Helper.
- **Where they work**: when an agent writes and `where` is `worktree`, the
  constellation gets one worktree from the current branch, and every agent
  works there. **Agents that write take turns**: a request to a writing
  member waits while another writing member works, so two never edit at
  once.
- **Each member is told its instructions before every turn**
  (`--append-system-prompt`, keeping Claude Code's own prompt), with who it
  is, what it may do, and whom it may ask.
- Anchors and aliases (`&x`, `*x`) work, so several agents can share one
  set of instructions.

**Finding one.** `start` and `check` take a file's name (its file name or its
`name:`), looked for in the project's `.imperatorium/constellations/`, its
main checkout's, then `<config home>/constellations/`; or a path to a file.

**Starting one.**

- **From the command line**: `imperatorium constellation start NAME [TASK]
  [--input K=V] [--cwd DIR]`; `task ID TASK` (a flow's first task, or its
  next run); `check NAME` (does it read, are its models found), `new
  [TEMPLATE] [--home]`, `files`, `list`, `show ID`, `stop ID`.
- **From the window**: New session > Constellation (the picked project's,
  with the task box for its task; empty, a flow opens and waits for it), or
  a message ending *with constellation NAME* (or *with the NAME
  constellation*), which starts it at once - the rest of the message is its
  task. Nothing asks first: you answer for your own files (user decision,
  2026-12-20).
- **From a session**: the `constellation` tool of `imperatorium mcp` (list,
  check, start, show, stop).

**What a session may start.** A led constellation opens a new session, and
only the person starts sessions (as `/api/new`), so a session or Helper
can start only a flow. A flow's `check` command runs unprompted, as you:
one a session starts must be `check: project` or a command config.json
already lists (`relay.checks`, a recipe's). The window and your own command
line start either, with any check.

**On the Map.** A flow is one card, like a Relay's, its agents on a strip
with those working now marked, and Open and Stop constellation in its
details. A led constellation's lead card says LEAD. Every agent is a card
of its own (MEMBER, named for its member; 2026-12-22): a flow's hang from
its card, a led one's from its lead, and one not started yet says so.

**When it ends.** A flow ends `approved`, `done`, `unresolved`, `failed`,
`stopped` or `over_budget`. A led one ends `stopped` (Stop, or `stop`),
`ended` (its lead session closed: its members are stopped), or
`over_budget`. Stop ends every member and cancels what was queued for them;
a led constellation's lead session stays open for you.

**Templates.** `build-test-review` (led: lead, coder, tester, reviewer),
`build-review` (a flow: coder, then a review loop), `plan-build-review` (a
planner first) and `council` (three reviewers at once, then a chair). They are built in:
every project can start them by name, and a file of the same name in the
project's or your constellation folder takes a built-in's place.

Each constellation is kept in `constellations/<id>/` beside the state:
`constellation.json`, each review and each check's output. The HTTP API is
`POST /api/constellation`, `/api/constellation/check`,
`/api/constellation/stop`, `/api/constellation/new`,
`/api/constellation/task` (`{id, task}`) and `/api/constellation/dismiss`
(the window only), and `GET
/api/constellation?id=`, `/api/constellations` and
`/api/constellation/files?cwd=`.

## How dispatch actually works
With the mod installed, the next paragraphs describe the fallback: sessions
without a live mod.

Claude Code binds an inbox for each session - a named pipe on Windows, a Unix
socket elsewhere - and exports its path and a per-session token to that
session's hooks and Bash children. Writing two JSON lines to that pipe puts a
message in the session:

```
{"type":"auth","token":"<CLAUDE_CODE_MESSAGING_TOKEN>"}
{"type":"user","message":{"role":"user","content":"..."}}
```

The auth line is mandatory on native Windows; a connection whose first line is
not a valid auth line is closed and delivers nothing.

**A dispatched message is not you.** It arrives as a peer message, and Claude
Code is explicit that such a message is not user consent: it cannot answer a
pending permission prompt, cannot change settings or `CLAUDE.md`, and a slash
command in its text arrives as inert text. What the token buys is delivery
*without an approval dialog*, not authority.

**Slash commands run in the session, not sent.** Because an inbox message
cannot run a command, a chat message that starts with `/` (`/compact`,
`/clear`, `/model opus`, a skill's command) goes another way. With the
Imperatorium mod 0.4 or later in the session, the mod runs it as if typed
(`$.command.run`), and its output comes back to the chat. Without the mod,
it is typed at the session's prompt through its console, the way `/exit`
is typed to close a session. That is real terminal input, so it only
happens when the session is idle at its prompt with no permission decision
parked for it - Enter would otherwise answer the dialog. A draft at the
prompt is cleared first. Queued, a command runs when the turn ends. Local
sessions only for now.

Some commands draw a picker or a panel in the terminal, which the window
cannot drive. The window does those itself (`docs/slash-commands-terminal-gaps.md`):

- **Pickers.** `/model`, `/effort`, `/fast` and `/output-style` with
  nothing after them open a picker in the window, filled from Claude
  Code's own lists. Picking sends `/model <value>`.
- **Views.** `/context`, `/usage` (`/cost`, `/stats`), `/status`,
  `/version`, `/help`, `/skills`, `/hooks` and `/permissions` open a view
  in the window. `/config` (`/settings`) opens a form whose rows change as
  in the menu. `/diff`, `/tasks` and `/workflows` open the Changes and
  Activity tabs. All of these except `/help`, `/skills` and the tabs read
  through the mod.
- **Window features.** Bare `/resume` is History, bare `/export` is Export
  as Markdown, bare `/branch` is Fork, and `/copy` copies the last reply.
- **Terminal only.** The rest (`/rewind`, `/plugin`, `/memory`, `/login`,
  `/theme`, ...) are refused with a **Show Window** button. The refusal
  says whether the command is account setup or only changes the terminal's
  look.

Typing `/` in the prompt box lists the session's commands, built-in,
plugin, skill and MCP alike. Each says what it does from here. Tab
completes one.

Which commands need a terminal comes partly from Claude Code itself. The
live dispatcher asks a headless `claude -p` once per Claude Code version
(one `initialize` request, no API call; cached in
`claude-catalog.json` in the state folder). That answer lists its models,
the effort levels each takes, its output styles, and the commands that run
without a terminal. The New session dialog takes its model and effort
choices from it too.

**Send As Typed** (the arrow beside Send) does the same for an ordinary
prompt, so it arrives as you typing at that terminal rather than as a peer -
it can approve what a sent message cannot, such as spending a budget. The
text is made one line (line breaks become spaces, control characters go, a
leading `!` or `#` is dropped so it cannot switch the input mode). It is off
until you turn it on in Settings, under Chat, and only the window can use it
or turn it on: the request must come from the page's own origin with the
token the page was served with. That keeps `imperatorium`, scripts and other
sessions from typing as you by accident; it is not a wall against a process
on this machine that sets out to forge it.

Claude Code also tells the receiving agent the message came from "another
Claude session" and to answer by `SendMessage` to its sender - but a
dispatched prompt has no sender. With two sessions open in one project, an
agent answered a window prompt by messaging the other session. So every
dispatched prompt starts with one line saying there is no sending session and
to reply in its own conversation; the window and
the event log strip it again. So this dispatches work; approving
what that work then asks for stays a human job, through the terminal, Remote
Control, or a `PermissionRequest` hook.

A token is only valid for the inbox it was recorded against. A resumed
session keeps its id but binds a new pipe, so the store hands out the socket
and token together and a token is honoured only while its socket still
matches; a mismatch shows up as `stale_credential` and dispatch falls back to
opening a window instead. Since `SessionStart` fires only once, every hook
event carries the credential, so a session that was already running when the
dispatcher started is repaired by its next `Stop` or `Notification` rather
than staying unreachable until it is resumed.

The token is the constraint that shapes the design. Claude Code hands it to
hooks and nowhere else, which is why `SessionStart` has to be a `command` hook
that reads its own environment, and why the store persists tokens: forget one
and that session is unreachable until it restarts.

## Matching

A wrong match here does not garble text, it fires a prompt at the wrong
repository. So `resolve` reports a confidence and only `certain` is acted on
silently; anything less needs `confirm`. On this machine that correctly lands
`book of errant pages` on `bookoferrantpages` and a slurred `amaranth a` on
`amarantha`, while refusing `home assistant`, which is not a project here.

## The hotkey

`imperatorium hotkey` (Windows) registers a global hotkey and raises the
window from anywhere, opening one if none is running; `--once` raises it a
single time and `--hotkey KEYS` picks the keys. It finds the window by title,
so the window's `<title>` and the hotkey's expected title have to agree - a
test pins that, because otherwise a press silently opens a second window
instead of raising the first.

Conflicts are the norm rather than the exception (`ctrl+alt+space` and `win+k`
were both already taken here), so `palette.hotkey` in `config.json` takes a
list and the first candidate Windows grants wins.

## Dictation

Hold **f9** and speak; letting go stops the recording, and the text lands in
the prompt box. Settings > Dictation > *F9 records* (`voice.shortcut`) set to
`toggle` makes f9 start on one press and stop on the next instead. The
Dictate button always starts and stops. The browser records and a dictation
worker beside the dispatcher decodes and transcribes, so nothing leaves the
machine.

The worker is `imperatorium-voice` (whisper.cpp), installed next to the
binary; the models are `ggml-*.bin` files in the models folder
(`%LOCALAPPDATA%\imperatorium\models`, `~/.local/share/imperatorium/models`,
or `IMPERATORIUM_MODELS`). `imperatorium voice fetch` downloads the worker and
the models, and `imperatorium voice status` says what is present; Settings >
Dictation > *Model files* does both (Check, Download what is missing).

Voice fills the *prompt*, never the project. Project names here -
`laser-ledger`, `amarantha`, `bookoferrantpages`, `fiducials` - are close to a
worst case for speech recognition, and a misheard name would not garble text,
it would fire a prompt at the wrong repository. Picking from the list costs a
keystroke and removes that failure completely, leaving speech to do what it is
good at: roughly 150 words a minute against 50 typed.

The model is `voice.model` (default `large-v3-turbo`) on the GPU. With no
usable GPU (none, or no CUDA runtime) it is loaded on the CPU instead, as
`voice.cpu_model` (default `small`) rather than `voice.model`:
`large-v3-turbo` on a CPU makes every dictation a wait. A config that names a
model other than the default but sets no `cpu_model` keeps that model on the
CPU. `"device": "cpu"` goes straight there. The Say Line then reads
"listening on CPU (small)…" and "dictated N chars on CPU (small)", so a slow
dictation explains itself.

The model lives in its own child process, not in the dispatcher: loaded it
holds about 3 GB, and only ending the process gives all of that back. With
`voice.preload` (the default) it starts with the dispatcher; after
`voice.idle_unload` seconds without dictation (default 1800, 0 for never) it
is ended, and pressing Dictate starts it again while you speak - a cold start
is a few seconds, mostly hidden behind the speaking. Only a config with a
`voice` block turns dictation on.

Near-silence returns nothing without ever calling the model - Whisper will
happily invent words for a fumbled keypress.

The microphone is the browser's, so it follows Windows' default input device
and its own permission prompt. Without the worker or a model, the window runs
as before and the button reports that dictation is unavailable.

## Stream Deck

`imperatorium streamdeck` puts one session on each key, coloured by what it is
doing: orange blocked, blue working, green idle, grey no session. A project
with several sessions gets a key for each, with a `1/2` counter in the
corner. A blocked key carries a badge counting how long it has been waiting,
and a key whose session changes state flashes between its old and new
colours for five seconds. Pressing a key raises that exact session, or opens
one if nothing is running.

```
imperatorium streamdeck
```

It is a separate process that talks to the dispatcher over HTTP and holds no
state - killing or restarting it affects nothing else. The service runs it
when installed with `--streamdeck`. Pin the projects you want in fixed
positions under `streamdeck.keys` in `config.json` - each expands into one
key per session, and keeps a grey key while nothing runs there. Every other
open session fills the remaining keys, blocked first. When keys run short,
the grey keys give way first. Remote sessions stay off the deck: a press has
no window here to raise.

**Switching it off (2026-12-14).** The deck button beside Settings in the
main window (shown while a Stream Deck process runs, or while it is
switched off) turns Imperatorium's control of the deck off and on; so does
Settings > Stream Deck > *Drive the Stream Deck* (`streamdeck.enabled` in
`config.json`, on unless set off). It applies at once and survives a
restart. Off, the process blanks the keys, shows the deck's own logo and lets
go of the device, so Elgato's software can have it; it keeps asking the
dispatcher and takes the deck back when switched on. While off, the
dispatcher also refuses presses that name the deck. The button is dimmed while
the switch is on but no deck is plugged in; the process waits for one rather
than exiting.

## Scheduled: what a session set to run later

An agent can set work for later - a wakeup, a cron job, a task in the
machine's own scheduler - and then act hours or days after your last prompt.
**Scheduled** lists it (2026-12-14):

- **On the Map**, a pill at the end of the session's row for each, after its
  hosts, picked as a host is (Map Bar: *Scheduled*): what set it, when it
  runs next, whether it repeats. A session with only a scheduled job still
  gets a row. Its details' **Show in the session** opens the whole prompt in
  place of the chat, with **Show where it was set**, which scrolls the chat
  to the call that made it. (Until 2026-12-18 the open tile listed them too,
  on a *Scheduled · N* line.)
- **In the chat**, each run of a job is a *scheduled job ran* note with its
  time, its cron and job id, and the prompt it sent. Claude Code records
  that prompt as meta and the chat would not show it otherwise.

What is covered:

| Set by | Runs | Ends | Shown with |
|---|---|---|---|
| `ScheduleWakeup` (`/loop`) | at most an hour ahead | with the session | its run time, from the transcript |
| `CronCreate` | once, or repeating; a repeating job may run up to half its period late (at most 30 minutes) | with the session; a repeating job after 30 days | its next run: Claude Code's figure first, then the next cron match with the same offset |
| a Bash or PowerShell command: `schtasks`, `Register-ScheduledTask`, `at`, `crontab`, `systemd-run --on-*`, `systemctl enable/start *.timer`, `launchctl load/bootstrap` | as the machine's scheduler says | when deleted (a delete made the same way removes it here) | Windows tasks on this machine: their next run and state, asked of Windows each minute (a task Windows no longer has leaves the list). The rest: as the command said, marked *not checked with the machine* |

**Not covered: cloud scheduled tasks** (`/schedule`, the RemoteTrigger
tool, "routines" on claude.ai). They run in Anthropic's cloud, not in a
session on this machine, and Imperatorium does not list them: it does not
read them from transcripts or ask claude.ai for them (2026-12-14, a
deliberate decision). Look for them on claude.ai. Also not covered: a job made
some other way than one of the commands above (a script that writes a cron
file, a scheduler's GUI), and a background shell that sleeps before it acts
(it is listed under Tasks, as a shell, with no time).

## Layout

The parts of the window itself are named in
[docs/ui-names.md](docs/ui-names.md). Use those names when talking about
the UI.

```
rust/imperatorium/          the `imperatorium` binary: every command below
  src/registry.rs           who is running, from `claude agents --json`
  src/procs.rs              is an idle session still waiting on a shell it started
  src/projects.rs           the catalogue, and turning speech into a project
  src/inbox.rs              the named-pipe client
  src/deeplink.rs           claude-cli:// open URLs
  src/background.rs         handing work to `claude --bg`
  src/voice.rs              dictation: the dispatcher's side of the worker
  src/remote.rs             sessions on other machines: polling, injection, tunnels, reading
  src/store.rs              tokens and events that outlive a restart
  src/server/               the HTTP server and the routing decisions
  src/ui.rs                 the window: sidebar, conversation, prompt
  src/matrix.rs             the Chat Matrix: replies and the step in flight, and spend
  src/closing.rs            ending a session cleanly, so its terminal tab closes
  src/transcript.rs         reading transcripts
  src/conversation.rs       session messages, ready to render
  src/sessionstat.rs        background work, prompt cache and tokens, from the transcript
  src/taskout.rs            what awaited shells, Monitors and subagents have written
  src/policy.rs             what may be auto-approved, and what may not
  src/winfocus.rs           raising a session's window, by process id
  src/changes.rs            git status/diff, and background-session worktrees
  src/activity.rs           tool-call timelines, "doing" lines, failure tallies
  src/history.rs            searching past sessions; resume and fork
  src/usage.rs              statusline readings, rate-limit pace, thresholds
  src/unseen.rs             usage from outside Imperatorium's view (a window rising faster than what it sees)
  src/costs.rs              estimated cost history from transcripts, at list prices
  src/prs.rs                the PR for a session's branch, off the request path
  src/notify.rs             ntfy pushes and spoken alerts (both off by default)
  src/install.rs            installing on a machine; check; uninstall
  src/remote_cli.rs         onboarding other machines
  src/hotkey.rs             the global hotkey
  src/streamdeck.rs         the Stream Deck, a separate process
  tests/golden/             the specification: recorded behaviour the binary must match
rust/voice/                 imperatorium-voice, the dictation worker (whisper.cpp)
rust/conformance/           the harnesses that compare the binary with the goldens
imperatorium/web/           the window's JavaScript, CSS and its tests
imperatorium/fonts/         Atkinson Hyperlegible Next and Mono, served to the window
mod/imperatorium/           the Claude Code mod
install.ps1 install.sh install.cmd   from nothing: download the binary, run `install`
ONBOARDING.md               the step-by-step walkthrough
config.example.json policy.example.json   what config.json and policy.json start from
```

The goldens in `rust/imperatorium/tests/golden` are the specification: see
the `README.md` there.

Runtime state lives in `%LOCALAPPDATA%\imperatorium\state.json` on Windows
(`$XDG_STATE_HOME/imperatorium`, or `~/.local/state/imperatorium`, elsewhere):
a file holding tokens, kept out of any synced or network-mapped folder, where
an atomic rename-over is not always allowed.

## Other machines

Hosts listed under `remote` in `config.json` are polled over SSH with the same
`claude agents --json` that answers locally, so a host needs no agent, no
daemon and no open port - just a key you already use. Their sessions appear in
the window tagged with the host.

```
imperatorium remote-probe                      # poll the configured hosts once and print their sessions
imperatorium remote-probe somehost             # one by name
imperatorium hosts                             # hosts and their state, from the dispatcher
```

The same SSH call reads the host's `~/.claude/sessions/*.json`, which is where
local rows get their status and inbox path, so a remote row says idle, busy or
waiting just as a local one does.

### Adding a host

```
imperatorium remote add HOST            # user@host or an ~/.ssh/config alias
imperatorium remote add HOST --label pi
imperatorium remote check               # what each host has and lacks
imperatorium remote remove HOST [--purge]
```

`remote add` walks through everything a host needs, and each step is safe to
repeat:

1. **SSH key login.** If a password-less login fails it offers to create a
   key (`ssh-keygen`) and copy it across - you type the host's password once.
2. **Claude Code** 2.1.224+ there, found by absolute path. If it is missing or
   old it offers Anthropic's installer (`--install-claude` to skip the
   question). Log in once on the host afterwards.
3. **The binary**, put at `~/.claude/imperatorium/bin/imperatorium` on the
   host and checked by SHA-256. The host needs nothing else but `sh`. It is
   the static Linux build for the host's `uname -m`, which every install
   carries in `targets/` beside its own binary (a Linux machine's own binary
   serves a host like it); `imperatorium update` refreshes them.
4. **The reporting hooks**, in the host's `~/.claude/settings.json` (backed
   up first), unless `--no-tunnel`.
5. **config.json**: the host entry with `"tunnel": true`, then a dispatcher
   restart (`--no-restart` skips it).

`remote remove HOST` takes the hooks and the entry away; `--purge` also removes
`~/.claude/imperatorium` there.

### Making a host as controllable as a local session

Two more things make a remote session reachable, and neither needs a daemon on
the host or an open port on either machine:

- **Hooks, through a reverse tunnel.** The dispatcher holds `ssh -R` open
  to each tunnelled host, so `127.0.0.1:8792` on the host leads back here and
  the host's hooks run the same `imperatorium hook`. That is what delivers
  attention (permission prompts, failed turns) and, above all, the session's
  inbox token, which Claude Code hands to hooks and nowhere else.
- **A tunnel is up only once it is checked** (2026-12-09). An ssh session
  whose client died (the dispatcher restarted, this machine rebooted) can
  keep `127.0.0.1:8792` on the host, so the new tunnel gets nothing (or only
  `::1`) and the host's hooks and tools reach nothing. A few seconds after
  each connect the host is asked for `127.0.0.1:8792/tunnel` (the binary's
  `tunnel-check`, else curl); only this dispatcher's own random id there
  counts as up. The tunnel's remote command records its sshd session's pid
  and start time in `~/.claude/imperatorium/tunnels/8792.<pid>`; when the
  port takes connections but never answers, the recorded sessions other
  than the current one are ended (only an sshd with the same start time)
  and the tunnel reconnects at once. A port held by something that answers
  is left alone and named. Either way the window's Host Line says the
  host's sessions cannot reach this machine, with the reason.
- **Injection, over SSH.** A prompt for a remote session is piped over SSH to
  `imperatorium inbox-send` on the host, which connects to the session's Unix
  socket. The token travels on stdin, never on a command line the host's `ps`
  could show.

The tunnel does **not** land on the dispatcher's own port. It lands on a
hook-only listener, one local port per host (8793 upward), which answers
`/hook`, the provider key, and the Helper tool paths for a caller holding
that host's token, and nothing else - otherwise every process on that host
could call `/api/dispatch` into the sessions on this machine. The host an event came from
is known from which listener it arrived at, never from the payload, and its
records are stored under host-qualified keys, so a host can describe only its
own sessions. The tunnel's `ssh` is bound to the dispatcher so killing the
dispatcher cannot orphan it holding the host's port.

With that in place, a remote project dispatches like a local one: into its live
session if one has reported in, otherwise into a fresh `claude --bg` there.
Focus still does not cross the wire - there is no window here to raise.

**Conversations** are read on the host, because that is where the transcript
is. The dispatcher keeps one SSH channel per host open to the host's copy of
the binary (`imperatorium remote-channel`), so a remote pane is built by
exactly the same code as a local one. A new connection per 1.5s poll would pay
the SSH connect every time; on a kept channel a read is ~10-20ms. The channel
dies with the dispatcher, and a host that fails is not re-dialled for 30
seconds.

**Cache and cost** for a remote tile come over the same channel, read on the
host: each poll asks it for the live sessions' numbers - when the prompt cache
expires, the context size and the model - so a remote session gets the cache
countdown, the `cold` badge and the cache-expired bar with its cost, as a
local one does.

**Containers.** A host entry with `"container": NAME` is a container, reached
by `docker exec` on this machine (`"ssh": false`) or on the SSH host named by
`"ssh"`, as `"user"` when it has one (`docker exec -u`). A container is a place
of its own, with its own home and its own `claude agents`: the sessions VS Code
runs in a dev container are listed only inside it, so the entry for the machine
it runs on never shows them. Each needs an entry, and the two live side by side:

```json
{"name": "devbox", "claude": "$HOME/.local/bin/claude", "tunnel": true},
{"name": "app", "ssh": "devbox", "container": "focused_hopper", "user": "vscode",
 "claude": "$HOME/.local/bin/claude", "tunnel": true}
```

Settings > Remotes and Containers writes these: under **Containers** it lists
what `docker ps` finds running on this computer and on each SSH machine
above, says which ones an entry already reaches, and has **Set up…** for the
rest - a name (a dev container's folder name, suggested), the user (a dev
container's `remoteUser`, suggested: the sessions run as it, and another
user's `claude agents` lists none of them), **Test** and **Add**, which does
what `remote add` does inside the container. `imperatorium remote add NAME
--container C [--ssh HOST] [--user U]` is the same from a terminal.

**Test** on a container looks at it from where it runs first: whether it is
running (or gone - VS Code gives a rebuilt dev container a new name, so set
the new one up), then the user and home its commands run as, Claude Code,
the binary and the hooks inside it, and the sessions `claude agents` lists
there, as the dispatcher will poll them. It warns when the user is not the
dev container's `remoteUser`, and when the container uses host networking on
a machine with a tunnel: its hooks post to `127.0.0.1:8792`, which is then
the machine's, held by the tunnel.

A container's hooks come back through `hook-relay`, one way, so its sessions'
permission requests are answered in their own terminal: `remote add` leaves
the permission hook out of a container (it installed it until 2026-12-18,
and those requests never reached the window).

Remote projects are host-qualified - `developmenthost1/bookoferrantpages` -
because that name also exists locally, and firing at the wrong machine is the
same class of mistake as firing at the wrong repository.

Each host is polled on a thread of its own every 20 seconds, never on the
request path, so a host on a slow link or timing out delays only its own
sessions. A host that fails is tried again at the poll interval three
times, then parked with a growing backoff (up to 15 minutes) and its real
reason, so a machine that is asleep costs nothing and never hides a working
one. Its sessions stay on the list for 30 minutes from its last answer,
marked as not answering, with the error and the next try; a prompt to one
is refused with why. The Host Line under the session filter names each
machine that is not answering, and it and each such tile have **Retry
now**. Settings > Remotes and Containers shows how each host's last poll went and
has **Refresh now**, which polls every host at once, a parked one too. Each host
has a **Test** button (what `remote check` prints for it), and **Add a
machine** does `remote add` from the window: test the connection first, then
Add, which shows each step as it goes and then offers to restart the
dispatcher so it starts polling the new host. When a test says the host
refused the login, **Set up key login** makes this computer's SSH key if it
has none (ed25519, no passphrase; an existing key is never replaced) and shows
the one command that copies it there: run it in a terminal, where ssh asks the
host's password once, then Test again. The password never passes through
Imperatorium. A box on the form installs or updates Claude Code on the host
with Anthropic's installer, as `remote add --install-claude` does. **Remove**
takes a machine away as `remote remove` does - its hooks come off and it
leaves `config.json`, and a box also deletes `~/.claude/imperatorium` there -
and shows each step as it goes. `claude` is
called by absolute path: it is not on PATH for a non-interactive SSH session on
Ubuntu, because `.bashrc` returns early.

## Auto-approval

At twenty sessions the bottleneck is not how fast agents work, it is how often
they stop to ask. `imperatorium permission` answers the cheap asks - reading a
file inside the project, `git status`, a test run - and forwards everything else
to you unchanged.

The rule that shapes it: **this removes prompts, never answers.** Anything not
provably cheap becomes `ask`, which is exactly the prompt you would have had,
so you keep the power to approve it. Refusing `git push` and `rm -rf` outright
was the first design and it was wrong - it took away the ability to say yes.

`deny` is reserved for one class: an agent changing the machinery that decides
what it is allowed to do - `settings.json`, `policy.json`, the hooks,
the policy code, or `--dangerously-skip-permissions`. There is no legitimate
mid-task reason to touch those, and the risk is an agent widening its own
authority. Reading one is not changing it: since 2026-12-18 a read-only tool
(Read, Grep, Glob) on one of them is asked about ("reads this system's own
controls"), so you can let a session diagnose its setup. The dispatcher's
`state.json` is the exception: it holds every session's hook token, and a
read of it is refused. A shell command naming a control is still refused,
read or not. Secrets (`.env`, `id_rsa`, `.aws/`, `*.pem`) are never
auto-approved, but they are asked about rather than refused: you may have good
reason to let Claude read one.

Configure in `policy.json`; `"enabled": false` turns it off without touching
hooks. Per-project keys are `auto_edit`, `allow_reads_outside_cwd`,
`safe_bash` and `never_auto_approve`, and the most specific matching project
path wins. Every verdict lands in `%LOCALAPPDATA%\imperatorium\decisions.jsonl`
and in the window, so it is never a black box.

The hook does no network I/O at all - it is on the critical path of every
prompt, so it must not depend on the dispatcher being up. Silence means "ask",
which is what every failure path does.

**Until `"decision_format": "object"` is set in `policy.json`, none of this
takes effect.** Claude Code reads the reply's `decision` as an object,
`{"behavior": "allow"}`; the hook's original reply sent a bare string, which
is ignored. The documented shape is implemented but switched off, so that
turning auto-approval on is a choice rather than a side effect of a bug fix.
The same switch is what lets an answer from the window's Allow/Deny banner or
the Stream Deck's decision keys reach the session (with `park.enabled`).

**Questions (`AskUserQuestion`)** go through the same hook: Claude Code asks
it before showing the question dialog, and an `allow` whose `updatedInput`
carries `answers` is taken as the answers. A parked question shows in the
window's banner as a card - its options with descriptions, multi-select,
free-text Other - with **Submit answer**, **Answer in terminal** (hands it
back at once) and **Decline**. A bare Allow is refused for a question, so the
Stream Deck and `imperatorium allow` cannot answer one and the deck does not show
them. Like every parked request, a question stays in the window until it is
answered or handed back (or the session stops waiting for it); with
`park.wait_seconds` set, it waits at least `park.question_wait_seconds`
(default 120). Needs the object `decision_format`; with the legacy one the
terminal asks.

**Remote hosts' requests** show in the same banner, led by the host's name.
`imperatorium remote add HOST` installs a permission hook there that only
asks (`permission --park-only`: no policy on the host, so nothing is
auto-approved there), and it reaches this window through the host's tunnel,
whose listener takes `/hook` and `/permission/park` and nothing else. The
answer goes back to the host; **Console** leaves it to the terminal there.

## Keep it running

`imperatorium install` registers this for you; `imperatorium service
install|uninstall|restart|status` does it again on its own, and
`imperatorium status`, `start`, `stop` and `restart` (all, or one of
`dispatcher`, `streamdeck`, `hotkey`) control it.

- **Windows:** per-user scheduled tasks, no elevation - the dispatcher, the
  Stream Deck (with `--streamdeck`) and the hotkey (`Imperatorium*`).
- **Linux:** systemd user units, `imperatorium-dispatcher.service` (and
  `imperatorium-streamdeck.service`), `Restart=always`. A user unit stops at
  logout unless you run `loginctl enable-linger $USER`.
- **macOS:** launchd agents, `local.imperatorium.dispatcher` (and
  `.streamdeck`), `KeepAlive`, logging to `~/Library/Logs/imperatorium-*.log`.

`imperatorium run` runs the dispatcher in the terminal you are in, for
debugging (stop the service first).

The dispatcher has to outlive any single Claude Code session: started from a
session's shell it is a child of that session and dies with it, taking the
window and the Stream Deck with it.

Two things about Task Scheduler are worth knowing before changing this.
`RestartCount` does not bring back a process that was *killed* - the task
records `0xFFFFFFFF`, goes to Ready, and schedules nothing. And a repetition
attached to the logon trigger never fires again, because that trigger's window
opened at logon. What actually self-heals is a second `-Once` trigger starting
immediately and repeating every minute, with `MultipleInstances=IgnoreNew` so
each repeat is discarded for free while the task is running. Measured
recovery after a force-kill: about 20 seconds.

### Installed from the Python version

This version is a clean break with the Python one: it does not migrate or
remove anything the Python version installed. Uninstall that first, with its own
`setup_machine.py uninstall` (from that checkout), then run `imperatorium install`
and `imperatorium remote add HOST` again for each host. Environment
variables are `IMPERATORIUM_*`; the older `CCONTROL_*` names are not read.

## Deliberately not built

Worktree isolation and mobile steering are first-party now (`claude --bg`,
`claude remote-control`); what is here is the part they leave to you - seeing
and finishing a background session's worktree, and a push that only fires if
a session is still waiting a minute later. See `ROADMAP.md` for what was
surveyed and rejected, and why.

## License

MIT - see [LICENSE](LICENSE). The bundled fonts in `imperatorium/fonts/` are Atkinson Hyperlegible
Next and Mono, under the SIL Open Font License 1.1 (licence files alongside them).
