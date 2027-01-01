# Changelog

All notable changes to Imperatorium. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/); see [docs/releasing.md](docs/releasing.md).

## [Unreleased]

The first release of the native build: 0.4.0.

Needs Claude Code 2.1.234 or later (2.1.224 on macOS and Linux); the
Imperatorium mod needs 2.1.287. git is required; gh, Windows Terminal and Edge
are optional.

### Added

- The File Viewer: click a file path in a chat and choose *View in window*
  or *View split screen*. Markdown is drawn as it reads, with a Contents
  list and working links to other files and headings (Back returns);
  source code is highlighted and opens at the line the chat named; logs,
  text and diffs get line numbers; JSON and JSON Lines are pretty-printed;
  CSV and TSV become tables. Raw shows the file as written, and an open
  file follows changes while an agent is still writing it. Split screen
  keeps the chat working beside it: drag the divider (remembered),
  double-click it for half and half; Esc closes. Local sessions only, up
  to 2 MB, text files only.
- Bare file names ending in `.patch`, `.diff`, `.jsonl` or `.markdown` are
  clickable in a chat, and a Markdown link to a file is clickable even with
  path highlighting off.
- Prompt cache lifetimes: Settings > Providers sets how long Claude keeps a
  session's conversation, and its subagents' and background calls', cached
  (Claude Code's default, 1 hour, 5 minutes) for every session started from
  this PC on the Claude login; a provider profile that lists a Claude model
  sets its own. Each provider model's row says what its cache does, and the
  status panel's cache cell says the lifetime a session got.
- Constellations: a set of agents from one YAML file, each with its own
  model (Claude or a provider's), access and instructions, started by one
  command (`imperatorium constellation start NAME "task"`), New session >
  Constellation, or a message ending *with constellation NAME*.
  - Led: the lead is a new session told its members; it sends each a
    request by its short name, and the member (a Helper) starts on its first.
  - Flow: steps, parallel steps and a review loop (check, reviewers, fixer,
    rounds) run by the dispatcher; the outcome comes back to the session that
    started it.
  - Instructions inline, from a file, or from a Claude Code agent in
    `.claude/agents/`; `can_ask` says who may ask whom; one budget for the
    whole; one worktree when an agent writes, writing agents taking turns.
  - `constellation check` reports every mistake in a file and any model not
    found. Four are built in (build-test-review, build-review,
    plan-build-review, council): every project can start them, and
    `constellation new` copies them into the project to change them.
  - On the Map, a flow is one card; a led one's lead and members say so.
    A member waiting for you to allow a tool turns the card to *needs you*
    and names it.
  - A session may start a flow constellation (the `constellation` tool),
    never a led one, and a flow's check command only if config.json lists it.
  - A flow opens and is prompted as a session is: started with no task it
    waits in a Constellation Row under Fleet; picked, it takes the chat's
    place, showing each run's task and each agent's answer, and the prompt
    box gives it its task. A prompt after a run ends is the next run, its
    agents keeping their conversations (`imperatorium constellation task ID
    TASK`, `POST /api/constellation/task`). Close takes a row off.
  - Each member's session is named for its work (*council · first: why does
    the cache miss?*), and a finished one's conversation opens read-only,
    with Resume, from the view and from its Map card.
  - On the Map every agent of a constellation is a card of its own, a
    flow's under its card; one not started yet says so.
- On the Map each of a session's subagents and teammates is a card of its
  own, named for what it was given (they shared one card).
- The Task Map: how the sessions, Helpers, Relays and forks on each task are
  arranged. The Map button beside the Chat Matrix's shows it in the chat's
  place, and Pop out moves it to a window of its own.
  - Each session you started is a row, with what it started to its right.
    Lines show who started whom (dash-dot for a session started by another's
    `claude --bg` command) and who asked whom.
  - A Relay is one card with its steps. A card whose worktree changes the
    same files as another's says so.
  - Focus: needs you fades all but what needs you and what it waits on.
  - A timeline under the map shows each card's states over two hours.
  - Click a card for its details and Stop turn, Compact or End; double-click
    opens its conversation.
- The Network area on the Map: the hosts each session reaches, as pills at
  the end of its row. They are found from what its tool calls name (web
  fetches, ssh, git remotes, curl, package managers, MCP servers) and from
  what its processes connect to, on remote hosts too. No administrator rights
  are needed.
  - The Network button shows or hides them.
  - Addresses are listed newest first.
  - A row with more than eight active hosts shows seven and a "+N more" pill.
- The Map shows active work: a card only while it was active in the last
  `map.active_seconds` (60 by default; Settings > Task Map), a card while
  anything it started is active, what needs you always, a scheduled job
  until it fires. What is not active folds into "+N inactive" cards, the
  row's "+N more" pill and a count in the Map Bar, or is left off
  (`map.inactive`). Lines join each card to the resources it is using.
  Show inactive shows the last hour, faded; it replaces All sessions and
  Finished requests. An MCP server counts as active by its last call. The
  timeline has the same cards as the map.
- Scheduled: what a session set to run later (`ScheduleWakeup`,
  `CronCreate`, `schtasks`, `crontab`, `at`, systemd timers, launchd) is
  listed as pills on the Map. Windows tasks on this machine
  are checked with Windows every minute. Each run of a job shows in the chat with the prompt
  it sent.
- Requests between sessions: a session can send another session or a Helper
  a request and get back the exact reply of the turn it started. The target
  needs the mod (0.6 or later). It arrives as from another session, never as
  you, and by default a request to a session waits for you to confirm it in
  Fleet. Each request has a receipt with its state, and one whose target
  ends is never sent somewhere else.
- The Chat Matrix shows where the chat goes, like Fleet, with Pop out to a
  window of its own.
- A copy button on every block of the chat, and on each code block in it.
- Requests and replies from other sessions and Helpers are drawn in a violet
  band, labelled with who sent them, instead of as your prompts.
- The deck button beside Settings, and Settings > Stream Deck > Drive the
  Stream Deck, let go of the Stream Deck so Elgato's software can have it,
  and take it back.
- Relay: one model builds and another reviews, in a fixed loop, until the
  reviewer approves or the rounds run out. "implement the new feature using
  claude opus 5.5 and then review with gpt-6.2 sol" in the prompt box
  brings up a Plan Card with the models it found, and nothing runs until
  Start.
  - The implementer works in a worktree of its own and commits.
  - An optional check (the project's tests) runs before each review.
  - The reviewer reads the diff and gives a verdict.
  - The implementer verifies the findings and fixes the real ones.
  - The outcome comes back into the session that started it.
  - Also `relay_start` in `imperatorium mcp` and `imperatorium relay`.
  - Up to three reviewers in parallel ("review with gpt-6.2 sol and
    gemini"). It is approved only when all of them approve.
  - An optional planning step ("plan it with gpt, then implement X using
    opus and then review with gemini"): its plan goes to the implementer.
  - A project's own check command (`relay.checks`) and named recipes
    (`relay.recipes`).
  - Free wording ("get kimi to build it and have gpt look it over") is read
    by Haiku, and confirmed on the card.
- Stop All (View menu, or shift+click Stop) stops a session's turn, its
  Helpers and Relays, and every background task with Claude Code's own
  TaskStop through the mod, with no model turn. A task's own Stop in the
  tile goes the same way.
- Several Helpers can be waited on together (`helper_wait` with `ids`).
- `imperatorium provider qualify NAME --review` scores each model as a reviewer
  on planted bugs. The pickers and the Relay's Plan Card show "found 3/3
  planted bugs".
- Helpers: a session can hand part of its work to another model and get the
  answer back. Ask for it in your own words: "have this plan reviewed by
  gpt-6.2 sol", "ask gemini why this fails". The other model is its own
  Claude Code session, on your login or on a provider such as OpenRouter.
  - It gets a brief, plus exact attachments when asked: the last plan, the
    last reply, recent turns, files, or a git diff.
  - It reads the repository, answers from the brief alone, or does work. A
    Helper that writes gets a git worktree of its own and commits there; its
    permission prompts park in the window, and its branch is in the
    Worktrees tab. `fork` starts it on a copy of the whole conversation.
  - Esc on the turn that waits for a Helper stops it. One in the background
    keeps going and reports back. Helpers stop when their session ends.
  - In the window, a session's Helpers are cards on the Map beside it, and
    a Helper's own session is marked "↳ helper" in the list. Settings has
    a Helpers section.
  - Its answer comes back to the session that asked. If it finishes later,
    the answer is queued into that session and starts a turn there.
  - Optional limits, none set by default: a budget per Helper (stopped when
    it goes over), a ceiling on any Helper's budget, a daily total per
    session, and how many run at once.
  - The `helper_*` tools in `imperatorium mcp`, the `/helpers` skill, and the
    `imperatorium helper` command. The mod now brings `imperatorium mcp` to
    every session.
  - On by default; `helpers.enabled: false` turns it off.
- A running session's permission mode can be changed from the window: click
  the mode on the status line, or Change mode in `/permissions`. No command
  changes a running session's mode, so the session is restarted in the new
  mode, on the same model and provider, with the same conversation. In the
  status bar, bypass permissions shows as a chip in place of its words.
- The usage meters show each provider key beside Claude's windows: Claude's
  rows read "Claude 5h", "Claude 7d", and an OpenRouter row shows the share
  of the key's limit used. Its tooltip gives the dollars left and spent today,
  this month and in all. The sidebar and the Chat Matrix's usage tile both
  show them, so you can pick the service with room left.
- Chat Matrix tiles, and its usage tile, scroll with the mouse wheel to show
  what runs off the top, with no scroll bars. A tile left at its end keeps
  following new replies; one scrolled back stays where you put it.
- OpenRouter models, picked the way Claude's are. Settings > Providers takes
  an OpenRouter key, kept encrypted beside config.json (DPAPI on Windows) and
  only ever shown masked. Its models (GLM, Kimi, DeepSeek, GPT, Gemini, Qwen
  and the rest; the list is yours to change) then appear in New session and
  in /model, grouped under the provider. A session on one still runs in
  Claude Code, with hooks, approvals and this window as usual; only its model
  calls go to OpenRouter, billed to that key. Picking a model on the other
  side - OpenRouter from a Claude session, or back - ends the session and
  resumes the same conversation there, its tool-call ids made acceptable to
  the other side. Sessions on a provider carry a badge, start in the
  provider's own mode (acceptEdits unless Settings changes it), show context
  against the model's real window, and are costed at the price of the host
  that served each request (else the provider's list price); the key's spend is read from OpenRouter and the
  budget alerts apply to its limit. `imperatorium provider` manages keys and
  models from a terminal. Other Anthropic-compatible gateways can be added
  as profiles in config.json (`providers`). A remote host with a tunnel takes
  them too: the dispatcher hands the key to that host's sessions through the
  tunnel, for a token of that host's, and never stores it there. See
  docs/research-openrouter.md.
- Imperatorium is now a single native binary, `imperatorium`. There is no
  Python, no virtualenv and nothing else to install. It does everything the
  Python version did: the dispatcher, the window, the hooks, the command-line
  tools (`status`, `send`, `queue`, `history` and the rest) and setting up
  other machines over SSH (`remote add`), which now copy the binary rather
  than a Python tree.
- One-command install on Windows, Linux and macOS: the install script downloads
  the binary, checks its SHA-256, and runs `imperatorium install`.
- `imperatorium update` and the window's update badge. The badge and the daily
  check offer releases only; Settings > Updates can also look for a preview
  build and install it when you ask (`imperatorium update --channel preview`
  from a terminal).
- Signed releases. Each release's `manifest.json` carries an Ed25519 signature
  (`manifest.json.sig`) that the binary checks before it updates; an unsigned
  or wrongly signed manifest is refused. Release files also carry build
  provenance attestations.
- Code-signed Windows binaries. `imperatorium.exe` and `imperatorium-voice.exe`
  carry an Authenticode signature (Azure Artifact Signing, publisher Lester
  Wilhelm), so Windows and antivirus software can tell where they came from.
- Your prompts stand out in the chat: a tinted band, which Settings >
  Highlighting turns off and Settings > Highlight colours recolours.
- View > Group tool calls (off by default) folds each run of tool calls and
  their results into one line that opens on its own.
- A prompt you send shows in the chat at once, marked as sending, then sent
  and waiting for Claude (or not sent, and why), until the conversation has it.
  Prompts that come back joined in one turn (a stopped one leaves no reply
  between them) each count, so none is left marked as waiting.
- Project changes (☰ menu, or View): every line of work in a project at
  once - the main checkout, each worktree, and each branch ahead of its base
  that no worktree has - with the sessions working in each, what is not
  committed, how far ahead and behind, the PR, and the files each touches.
  Files changed in more than one of them come first, each opening to every
  line's diff of it, so a coming merge conflict shows before the merge. Two
  lines only count what each changed since they parted, so a branch made
  from another's unmerged work does not flag the commits they share.
- A session cleared with `/clear` opens its new conversation in the window,
  with the prompt box ready for the first prompt. Another session's clear does
  not take you away from a prompt you are typing.
- A file opened from a path in the chat, or its folder, comes to the front
  instead of opening behind other windows.
- `imperatorium update --version X.Y.Z` installs a specific release, newer or
  older, and `imperatorium update --rollback` returns to the previous binary.
- `imperatorium uninstall --purge` removes the config and state folders as well
  as the hooks, mod and service.
- `IMPERATORIUM_VERSION` (and `-Version` for `install.ps1`) pins the install
  scripts to one release.
- The state folder is versioned, so an older binary refuses to read state that a
  newer one wrote instead of misreading it, which is what makes a rollback safe.
- Slash commands work from the window. Bare `/model`, `/effort`, `/fast` and
  `/output-style` open pickers fed by Claude Code's own list of models and
  levels. `/context`, `/usage`, `/status`, `/help`, `/skills`, `/hooks` and
  `/permissions` open views, and `/config` opens a form. `/resume`, `/export`,
  `/branch`, `/copy` and `/add-dir` use the window's own features. With mod 0.4.0
  a command runs inside the session and its output comes back to the chat.
  Typing `/` in the prompt box lists the session's commands and says which ones
  start a model turn. Commands only the terminal can do are refused with Show
  Window and the reason. New session lets you choose the model and effort.
- Send to a new session: the Send button's menu has Send to New Session, Send
  to New Session with Context, Send to New Background Session and Send to New
  Background Session with Context (ctrl+Enter and ctrl+shift+Enter). The New
  session dialog can start a session in the background.
- New sessions get a git worktree of their own when another session is
  already running in that folder, so two sessions don't edit the same
  checkout. The window says so first and offers to share the folder instead
  (Settings > Worktrees turns the question off). A fork of a folder with
  uncommitted files warns, and can copy them into the worktree or start
  without context.
- A session with context started while its parent is mid-turn begins at the
  end of the last finished turn.
- An introduction site, https://hypertetrahedron.github.io/imperatorium/, that
  walks new users through Imperatorium by function area.
- A question or permission request under the chat shades the tile of the
  session that asked (or its folded project node) and brings it into view, so
  a request from another session is not taken for the open one's.
- ↺ on a reviewed session's tile marks it not reviewed: it goes back to
  waiting for you, as it was, to remind you to come back to it.
- Every install carries the Linux builds a remote machine runs (x86_64 and
  aarch64), beside the binary in `targets/`: the install scripts download
  them, `imperatorium install` copies them from a checkout or release folder,
  and `imperatorium update` refreshes them on every platform. From a
  checkout, `rust/build.ps1` or `rust/build.sh` builds them with the binary.
- docs/cli-only-tasks.md: what the command line can do that the window
  cannot.
- Settings now does what only the command line did: Remote machines > Remove
  (`remote remove`, optionally deleting `~/.claude/imperatorium` there);
  Updates > Roll back and Install a version, newer or older; a Service
  section with the dispatcher's, Stream Deck's and hotkey's state and Start,
  Stop and Restart for each; Dictation > Model files, to check and download
  the worker and models; and an Event log. Each asks before anything that
  cannot be taken back.

- Settings > Remotes and Containers (was Remote machines) finds the
  containers running on this computer and on each SSH machine, and sets one
  up from the window: Set up… suggests a name and, for a dev container, the
  user VS Code runs it as. Its sessions are then polled and report in like a
  machine's. Test on a container says whether it is running, which user and
  home its commands run as, and how many sessions `claude agents` lists
  there, and warns about a user other than the dev container's or host
  networking that collides with a tunnel. `remote add` takes `--container`,
  `--ssh` and `--user`, and a container entry takes `"user"`.

### Changed

- The window shows the session you chose. A session started elsewhere (a
  Helper's, a fork or agent another session started, a constellation's
  member, one from a terminal) is announced in the status line instead of
  taking the window; one you start from the window (New session, resume,
  fork) is still opened, unless you pick another session before it shows up.
  Another session's /clear is announced, not followed. When the session
  you are looking at ends, the window goes back to the last one you chose.
- A read-only tool (Read, Grep, Glob) on one of Imperatorium's own controls
  (`settings.json`, `config.json`, `policy.json`, the installed binary or
  mod) is asked about instead of refused, so you can let a session diagnose
  its setup. Changing one is still refused, as is reading `state.json` (it
  holds the hook tokens) and any shell command naming a control.
- The Map takes over most of a session tile's task list. A session's
  subagents and teammates are a card beside it. Its background shells,
  Monitors, artifact watches and MCP servers are pills before its hosts.
  Its card shows how many processes its shells started and when its hooks
  fail. A request waiting for you to confirm is a line with Send it and
  Decline. *Show output* opens any of them in place of the chat, as the
  task list did.
  - The tile's task list keeps the tool call in flight, hook errors, work
    only the Stop hook reports, and what ended lately. Its header still
    counts everything running, and a Map button shows the session there.
  - Gone from the tile: Helper rows, the Scheduled and Watches lines, and
    the Idle Agents row. Gone from the status panel: the MCP servers and
    artifact watches cells (the MCP chip stays).
  - The session list no longer nests forks and Helper sessions under their
    parent. A click on the ↳ mark shows the session on the Map.

- The popped-out Chat Matrix and Map have no Back to main window button, and
  the Matrix's window no bar at all: close the window and the button shows it
  in the main window again. The Map's legend and its timeline's key are gone.
- Complete is white, not violet, which read too much like working's blue
  (dark in the light theme), and its mark is a grey double circle, a state
  machine's accepting state. Reviewed, for a session that needed you or
  completed, is a grey check. The Stream Deck's complete key is white.

- The expired-prompt-cache warning is now a bar at the bottom edge of the
  chat, where a permission or a question appears, rather than a box over the
  chat. It no longer has a New session button: carry on as usual, or send
  /clear to start afresh. Dismiss hides it until the cache next expires.

- The Background button and the session header's New / Fork menu are gone:
  their actions are in the Send button's menu. New+close and "Close this &
  start new" are gone too (`/new` does the same).
- Find in the chat is one Find button on the session header. It opens a
  small window with the find box, what to search, the match count and the
  earlier/later arrows, which leaves room on the header row. ctrl+F opens it
  too; Esc, its close or the button again closes it and clears the find.
- Show Window is in the session header's View menu instead of a button of its
  own.
- The line under the session's name no longer repeats its window title (the
  gist of its prompt); the tile shows it, and so does Show Current Prompt.
- The install scripts do their work in one function called on the last line, so
  a download that is cut short runs nothing.
- `install.sh` says that macOS builds are experimental.
- The question before closing a working session, removing an idle one or a
  worktree action is the window's own dialog, in the middle of the window,
  instead of the browser's box at its top. Its buttons say what they do.
- The prompt box is made taller from its top edge: drag the line above it up
  and the chat gives up the room. Double-click the line to put it back.
- The folded status line under Send names the session's model and permission
  mode.
- An open session tile lists artifact watches under a folded Watches line of
  their own, shown only while there are any, instead of among its tasks.
- A waiting session is reviewed once its chat has been on screen, read to the
  end, for a moment with the window in front; a click in the chat is no longer
  needed.

### Fixed

- Claude Opus 5.6 and Sonnet 5.6 (Claude Code 2.1.354) are priced at their
  own list prices ($4/$20 and $2/$10 per million tokens). Opus 5.6 was
  priced as Opus 5 ($5/$25), overstating spend and Helper budgets by a
  quarter. A Claude model id the table has not heard of is now priced as
  the 5.6 model of its family.
- `/changelog` (Claude Code's new name for `/release-notes`) opens the
  changelog from the window, as `/release-notes` does; the removed
  `/design-login`, `/design-consent` and `/design-revoke` are no longer
  treated as built-ins.
- On the Map, a host reached from several rows pulses, dims and shows its
  last use in each row from that row's own cards, not every row's.
- On the Map, an idle connection to a shared web address is no longer named
  after a site another session fetched at the same address; only ssh and
  rsync/nc hosts, and hosts named by their address, lend their name across
  sessions.
- The New session dialog's Constellation row showed even for a project with
  none, holding only *None*: the row's flex layout beat its `hidden`
  attribute.
- `imperatorium relay show` and `helper show` printed "refused" and failed
  for a Relay or Helper that had ended with an error, instead of showing it.
- Adding a container installed a permission hook its one-way relay cannot
  answer, so its sessions' permission requests never reached the window.
  Containers no longer get it; their sessions ask in their own terminal.
- A model added in Settings > Providers was missing from New session and
  /model for up to 10 minutes, and from Claude Code's own /model until the
  next session on that provider started. Settings now tells the window to
  ask again, and a save rewrites the provider's settings file at once.
- A session restarted by Imperatorium could come back in a mode that asks
  for permission, and then sit waiting while nobody watched it. This
  affected a /model switch to another provider (OpenRouter or back), a
  resume, and a fork, whether in a tab or in the background. Every restart
  now passes the mode the session was running in, and its effort level.
  Settings > Background's mode and a provider's Starts in now apply only to
  new sessions. The /model switch confirmation shows the mode the session
  will resume in (its current mode, which you can change). When the mode
  does change, the chat says so. A session that had been running without
  asking and then starts waiting for a permission sends its push
  notification at once, without the usual delay, and says which mode it had
  been in. Quick new sessions from the Send menu start in the mode New
  session last used. When picking a provider's model changes New session's
  mode, the dialog says so.
- A repository git would not work in (one it takes to be another account's:
  network shares, OneDrive, a folder IT made) read as "not a git repository"
  in New session and the Worktrees tab, while the session's header showed its
  branch. It is now told apart: the dialog and the tab give git's reason and
  the `git config --global --add safe.directory` line to trust it. And a
  folder on a mapped drive is no longer swapped for its `\\server\share` path
  when a New session goes to the main checkout.
- The /model, /effort, /fast and /output-style pickers drew each choice on the
  accent blue, where its grey description and the "now" badge were all but
  invisible (1.08:1). A choice is now a row on the panel colour: its
  description reads at 5.3:1 or better in both themes.
- Behind a company firewall that inspects TLS, Imperatorium's own https calls
  (OpenRouter's models, key and costs; updates; account spend; model
  downloads; ntfy) failed with `invalid peer certificate: UnknownIssuer`: they
  trusted only a bundled root list. They now ask the operating system to check
  certificates (the Windows certificate stores, the macOS Keychain, the Linux
  system bundle), so a root the machine trusts, as curl does, is trusted here.
- A Linux install could not set up a remote Linux machine of its own kind: it
  looked for a second copy of itself in `targets/` that nothing put there. It
  now pushes itself.
- `imperatorium install-hooks` replaces `settings.json` atomically, and a
  `settings.json` that is valid JSON but not an object is refused rather than
  overwritten. Only the five newest `settings.json` backups are kept.
- The pull-request badge no longer runs git through Git for Windows' wrapper,
  or gh through a scoop shim; the Changes tab runs one git a refresh instead of
  six, and none while the window is hidden.
- `imperatorium update` fetches and checks every file it replaces before it
  replaces any, and refuses an option it does not know (a trailing `--from`
  once fell back to the default channel).
- A finished session that Claude Code compacted while idle no longer turns
  from "complete" to "ready" with a "new" badge. The compaction makes the
  session busy for a moment with no prompt and no turn. That used to clear its
  "waiting for you" for good, and the window took the moment for a finished
  turn. Now a wait is cleared only by a new prompt or reply, and "new" goes by
  when the last turn ended.
- A background job that Claude Code shut down while it was waiting on you now
  says "resume to answer" instead of "waiting for you", since its Resume button
  is the way to answer it.
- A session whose only open items were artifact watches, or named agents that
  had finished, no longer shows "waiting on tasks": it shows as complete and
  says it is waiting for you. Work only Claude Code's Stop hook reports (an
  MCP task, say) is now named on the tile instead of a bare "tasks".

### Security

- The dispatcher's HTTP server (tiny_http) is at 0.12.2, which refuses
  CR and LF in header values and honours `Transfer-Encoding`
  (RUSTSEC-2026-0729, RUSTSEC-2026-0730).
- On Windows, a command a session ran through a shell whose parent had
  already exited could pass as you on the routes only you may use: Git Bash
  runs every program that way, and `start` can too. The check now follows the
  process line past exited parents and refuses any process that carries a
  Claude Code session's `CLAUDE_PID`.
- serde_json 1.0.157, for RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (a
  stack overflow parsing deeply nested untrusted JSON).
- Auto-approval no longer lets a chained command through as read-only. A lone
  `&` and a carriage return now separate commands as `;` does, a leading
  `NAME=value` other than a short list of harmless variables (`CI`,
  `NO_COLOR`, `LANG`, ...) is asked about (`GIT_EXTERNAL_DIFF=x git diff` runs
  `x`), and PowerShell's `(...)` and `{...}` are asked about.
- Text from a session (a Bash command in a tile, a tool's output) can no
  longer close an HTML attribute in the window, and the window's pages carry a
  Content-Security-Policy that runs only the dispatcher's own scripts.
- A remote host whose ssh destination or container name starts with `-` (an
  option to ssh or docker) is left out, wherever the configuration came from.
- The install scripts refuse a release URL override that is not https, unless
  it points at this machine.
- Release signatures are checked with ed25519-dalek 3 (curve25519-dalek
  5.1.0), for RUSTSEC-2026-0620. Builds were not affected: the bug is in the
  AVX-512 backend, which a stable compiler does not build into 4.1.3. A
  manifest signed before the change still verifies.

### Breaking

- `imperatorium serve` needs `--live` or `--state FILE`; the read-only shadow
  it started without them is gone. The installed service already passes
  `--live`; only a `serve` you run by hand needs the flag.
- The Python implementation is gone from this line (the last version with it is
  the tag `last-python`). Nothing is migrated: run the Python version's
  `setup_machine.py uninstall` first, then the install script, then
  `imperatorium remote add HOST` for each remote host. `CCONTROL_*`
  environment variables are no longer read; use `IMPERATORIUM_*`.

## [0.1.0] - 2026-11-03

The Python implementation, before the Claude Code mods.
