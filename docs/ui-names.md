# UI names

One name for every part of the window, so a change, a bug or a screenshot
can be talked about without describing where on screen it is. Each name is
followed by the DOM id or class it maps to, so a name can be grepped straight
to `imperatorium/ui.py` (`render_shell` for the main window, `render_matrix` for
the Chat Matrix; everything else is filled in by the script).

## Convention

- Names are Title Case and nest with `›`: Window › Region › Component › Part,
  e.g. *Sidebar › Session Tile › Meta Line*.
- A **Window** is a browser window. A **Region** is a fixed part of the
  layout. A **Pane** is one of several views that take turns in the same
  area. A **Panel**, **Card** or **Bar** is a block inside a region. A
  **Badge**, **Button** or **Line** is a small part.
- In conversation use the shortest name that is unique ("the Meta Line",
  "the Find Window"); give the path only when it is ambiguous.
- A new part gets a name here in the same change that adds it.

## Main window (Imperatorium)

**1. Sidebar** `#side`
- **Sidebar Header** `#side h1` (no title text: the list speaks for itself)
  - Settings Button `#setbtn` (gear; opens the Settings window)
  - Matrix Button `#matrixbtn` (shows the Chat Matrix where the chat goes;
    lit while it shows there or popped out, and then brings that window
    forward)
  - Map Button `#mapbtn` (the same for the Map; amber, `.attn`, while
    something on it needs you)
  - **Sidebar Menu** `#sidemenu` (☰; 2026-11-16, in place of three buttons):
    - New Session Item `#new` (opens the New Session Dialog)
    - History Item `[data-view=history]` (opens the History Pop-up)
    - Insights Item `[data-view=insights]` (opens the Insights Pop-up)
    - Project Changes Item `[data-view=project]` (opens the Project Changes
      Pop-up; the View Menu has one too)
- **Usage Meter** `#meter.meters`: Limit Bars (`.row`, in one grid `.rows` so
  every bar is the same length; "Claude 5h" etc. when a provider row is
  there), Provider Rows (`.row.prov`: a provider key's share of its limit
  used, its tip the dollars left and spent), Reset Tick, Percentage (`.pct`), Meter Tip
  (`.tip`, on hover: the window's name, use, reset time, time elapsed),
  Waiting Row (`.row.waiting`: the window has reset and no session has
  reported the new one yet; 0%, no tick),
  Meter Caret (`#meter::after`). Shows only the bars until clicked; a click
  opens the **Meter Details** (everything marked `.extra`, the meter gets
  `.open`) and another folds them, remembered per browser
  - Pace Line (`.pace`), Plan Label (`.plan`)
  - **Spend Lines** `.spend`: Global Line (this machine's spend in the
    account's windows) and Open Line (the open sessions, each over its whole
    life); detail in each line's title
  - **Model Mix** (`.cap`, `.row.mix`, `.legend`): a stacked bar per global
    window and for the open sessions, output tokens by model family in cost
    order (haiku, sonnet, opus, fable, other), colours from claude-lens's
    ironbow ramp (`--iron-1`…`--iron-4`, `--iron-other`); per-family detail
    in each row's Meter Tip
- **Sidebar Tools** `#tools`
  - Session Filter `#filter`
  - Group Selector `#group` (by state, folder or machine)
- **Host Line** `#hostline`: each remote machine that is not answering, when
  it last answered and its next try, with Retry Now (`[data-retry]`); hidden
  while every machine answers
- **Constellation Rows** `#conrows` (2026-12-22), under Fleet: a
  **Constellation Row** (`.conrow`, `[data-conrow]`) per flow constellation
  waiting for its task (amber edge, `.attn`), running, or over within six
  hours - its name, where it stands, its task; picked, the Constellation
  View shows
- **Session List** `#sessions`
  - Group Header `.g`
  - Archive Fold `#archfold`
  - **Family Header** `.fam`: the row for a folder with several sessions.
    Parts: Caret (`.car`), Family Name, New Count (`.newn`), Waiting-Hidden
    Tag (`.nowait`), Dot Row (`.dots`)
  - Family Children `.kids`
  - **Session Tile** `.s`
    - Asking Mark `.s.asking` (on a folded node, `.fam.asking`): the tile
      whose question or permission request the Decision Bar shows, in the
      bar's colours; Pointed `.pointed` while the pointer is on its card
      (2026-11-30)
    - Tile Actions `.acts`: Not Reviewed `[data-unreview]` (↺, a reviewed
      session only), Pin, Close, Unarchive, Dismiss (archived, nothing running);
      in the open tile's top right corner (end of its Name Line), on no closed tile
    - Name Line `.n`: App Icon (or VS Code Icon), Worktree Icon, Host Badge
      (`.hb`, a remote session's machine), Pin Star, New Badge, Fork Mark
      (`.fork`, ↳ on a fork) or Helper Mark (`.fork.helper`, "↳ helper" on a
      Helper's own session; 2026-12-04); a click shows its card on the Map
      (`[data-mapof]`; since 2026-12-18 the list no longer nests them)
    - Unreachable Line `.w.unr`: in place of the Window Title Line while the
      session's machine is not answering, with Retry Now
    - Window Title Line `.w`
    - Doing Line `.d`
    - Meta Line `.m` (open tile only): what it has running; its idle time,
      context and cost moved to the Status Line, its PR Badge to the Session
      Subtitle (2026-12-07)
    - **Task List** `.tk`: Tasks Header `.tkh` (counts everything running),
      Map Button (`.tkmap`, `[data-tasks-map]`: the session on the Map), Task
      Rows `.tki` (Kind Mark `.k`, plain text; Fresh-Output Dot `.live`,
      pulses) for what the Map does not draw: the tool call in flight, Stop-hook
      tasks, Recently Completed. Since 2026-12-18 shells, Monitors, subagents,
      processes, Helpers, the Scheduled Line and the Watches Line are the Map's

**2. Main Area** `#main`
- **Cache Bar** `#coldbar`: above the Decision Bar, at the chat's bottom
  edge: the prompt cache expired, what the next prompt re-sends, and Dismiss
  (`[data-coldact=dismiss]`, until the cache next expires)
- **Decision Bar** `#decide`: Decision Rows (`.dq`) with Allow / Deny;
  a parked AskUserQuestion is a Question Card (`.dqq`) instead - one
  Question (`.qq`) per question with Option buttons (`.qo`, numbered
  `.qn`) and an Other box (`.qother`), then Submit answer / Answer in
  terminal / Decline (`.qa`) and Key Hints (`.qkeys`). With several
  questions one shows at a time: Question Tabs (`.qtabs`: ←/→ `.qnav`, a
  Question Tab `.qtab` each, the Submit Tab `.qsubmit`) and, on the Submit
  Tab, the Answer Review (`.qrev`)
- **Session Header** `#head`: one row, the title on the left and the
  Header Controls on the right
  - Session Title `#title`
  - Session Subtitle `#sub`: Branch Badge (`.hbr`), the branch's PR Badge
    (`.badge.pr`, opens the PR; dimmed `.ended` once merged or closed),
    Worktree Tag (`.hwt`, or "main checkout"), then the folder (not the
    window title, which the tile shows)
  - **Header Controls** `#headctl`, left to right:
    - Tab Picker `#tabpick`: Conversation, Changes, Activity, Worktrees
    - **View Menu** `#viewmenu`: Show Window (`#showbtn`, for a running
      session on this machine), Copy Resume Button (`#copybtn`), Open Folder
      in Editor (`#editbtn`), Merge Worktree Back (`#mergebtn`, for a
      session in a worktree under `.claude/worktrees`), Current
      Prompt Button (`#curbtn`), Stop All Button (`#stopallbtn`, 2026-12-05:
      the turn, Helpers, Relays and every background task, asked once in the
      New Session Check box), Display Shapes (`#shape`) with Group Tool
      Calls (`[data-group]`, off by default) under the Tool results row,
      and under them Display Times (`[data-times]`, off by default: each
      block of the chat shows when it was written, as a Block Time `.bt`,
      in the zone Settings > Chat > Times shown in picks: Local, UTC or
      Local + UTC, kept in the browser).
      Its button is lit while any kind of text is not shown in full or tool
      calls are grouped
    - Find `#findbar` (below): the Find Button, shown on the Conversation tab only
    - Session Actions `#acts`: the ones that stay buttons - Resume,
      Resume in bg. Between the two pairs of arrows, to keep
      them apart
    - Prompt Jump `#jump` (below), shown on the Conversation tab only
- **Session Pane** `#sessionpane`
  - **Current Prompt Card** `#current`
    - Card Header `#curhd`
    - Card Body `#curbody`
  - **Conversation Log** `#log`
    - Turn `.turn`, headed by its Speaker Line `.who`
    - Prompt Band: a turn of yours (`.turn.you-turn`) under
      `html.hl-prompts` (Settings > Highlighting > Your prompts), in
      `--hl-prompt` (Settings > Highlight colours > Your prompts)
    - Sent Prompt `.turn.pend` (`.sending`, `.sent`, `.failed`): a prompt
      sent from the window, at the end of the log until the conversation
      has it, with its Sent Note `.pnote` and a dismiss button
      (`[data-unpend]`) once it has an answer
    - Thinking Block `.think`
    - Tool Line `.tool`
    - Collapsed Block `details.cmp`
    - Tool Group `details.tgroup` (View > Group Tool Calls): a run of tool
      calls and results, collapsed to one line (count, tools, failures);
      its blocks inside in `.gb`
    - Compaction Marker `details.compact`
    - Helper Block `.turn.helper-turn` (2026-12-04): a Helper's answer, or a
      Relay's outcome (`Relay` in place of `Helper`), delivered into the session, folded (`details.hlp`) under its header: Helper, the
      model, the title (`.ht`), the outcome (`.hs`, `.bad` unless done), the
      cost (`.hc`) and the Helper's id (`.hid`)
    - Path `.pth`: a click opens the Path Menu (below)
    - Question Record `.askq`: with several questions, Record Tabs
      (`.asktabs`) and one Record Page (`.askp`) at a time
    - Earlier Button `.earlier`
    - Via-Inbox Tag `.via`
    - Show Most Recent Button `.newest button`: floats at the bottom of
      the log while its end is out of view
  - **Task View** `#taskview`: a task opened from the tile's Task List, in
    place of the chat (Task Header `#tvhead`, Task Text `#tvtext`). A Helper
    shows its model, access, brief and answer, with Stop (`[data-tvact=hstop]`,
    asked twice) while it runs and Copy. The
    Process Drawer (`#procs`) that sat here was removed 2026-11-15
  - **Changes Panel** `#changes`: Review Box (`#review`, holding Line
    Comments `.rv`), Branch Line, File List, Diff View, Recent Commits
  - **Activity Panel** `#activity`: Totals Line, Event Rows (`.ev`)
  - **Worktrees Panel** `#worktrees`
    - Worktree Card `.card`
    - Worktree Diff `.wdiff`
- **History Pop-up** `#histbox` (over the window; Esc, ✕ `[data-popclose]` or a
  click outside returns to the chat), holding the History Pane `#historypane`
  - History Search `#hq`
  - History Filters `#histfilters`: Folder `#hfolder`, Sort `#hsort`, Active Within `#hdays`
  - History Folder Note `#histbias` (opened by /resume: the session's folder, with Show All Folders `#hall`)
  - History Results `#hits`, made of History Hits (`.hit`)
- **Insights Pop-up** `#insightbox`, likewise, holding the Insights Pane `#insightpane`
  - Cost Card `#costs`: Cost Chart (`svg.chart`) and Cost Tables
  - Tool Failures Card `#errs`
- **Project Changes Pop-up** `#projbox`, likewise: Project Picker `#pjpick`,
  Refresh `#pjrefresh`, and the Project Pane `#projpane`
  - Overlaps Card: one Overlap `.pjov` per file more than one line of work
    changes, opening to each line's diff of it (`.pjdiffs`)
  - Line Cards `.pjline` (edged `.meets` when they hold an overlap): one
    per line of work - the main checkout, each worktree, each branch ahead
    of its base without one - with Session Chips `.pjs`, the File List
    `.pjfiles` (a File Row `.pjf` opens its diff `.pjfd`; `.shared` when
    another line changes it too) and, for a background session's worktree,
    Merge / Push + open PR / Discard
- In the Header Controls (above), from what was the Chat Strip:
  - **Find** `#findbar`
    - **Find Button** `#findbtn`: opens and closes the Find Window (ctrl+F
      opens it too); lit while it is open
    - **Find Window** `#findpop`: floats under the button and leaves the
      chat usable; closing it (its close, Esc, or the button again) clears
      the find
      - Find Input `#cfind`
      - Find Filter `#cfilter`
      - Match Count `#cfcount`
      - Previous / Next Match `#cfprev` / `#cfnext`
      - Close Find `#cfclose`
  - **Prompt Jump** `#jump`: Previous / Next Prompt `#jprev` / `#jnext`
- **Prompt Dock** `#ask`
  - **Prompt Box** `#prompt`
  - **Send Bar** `#bar`
    - **Send Split** `.split`: Send `#send` and the Send Menu `#sendmore`
      (its ▾), which holds the New Session Options (`[data-spawn]`: Send to
      New Session, ... with Context, Send to New Background Session, ...
      with Context) and Send As Typed `#sendtyped`
    - Stop `#stop` (only while the session works; Esc in the Prompt Box
      does the same)
    - Queue `#queue`, Dictate `#mic`
    - Say Line `#say`
  - **Heavy Warning** `#heavy`
  - **Status Panel** `#status`
    - Status Line `.hd`: the line that stays when the panel is folded, in
      this order (2026-12-07): state, idle time, cost, model, Context Bar
      (`.ctxb`, a `.cbar` meter, amber from 80%), Cache Countdown (`.badge.work.cache`, moved from the open tile 2026-12-07; a closed tile still shows it in its last ten minutes), MCP Chip (`.mcpchip`,
      "MCP ×5": it opens the MCP servers' list, as the tile's MCP Line did
      until 2026-12-07), permission mode; each part a `.si`, wrapping
      between parts in a narrow window
    - Status Grid `.grid` of Status Cells (`.c`); the Mode Cell
      (`.c.act[data-stact=mode]`) opens the Mode Picker (the Slash Sheet's
      `permission mode` picker, also Change mode in `/permissions`); in
      bypass permissions it and the Status Line show the Bypass Chip
      (`.mchip`) in place of the mode's words; the MCP Cell
      (`[data-stact=mcp]`) lists the MCP servers and opens the same list
    - Run List `.run`
  - **Queue List** `#queued`: Queued Items (`.qi`), numbered in the order
    they are sent, each with Earlier / Later (`[data-qmv]`) and Cancel

**3. Jump Box** `#jumpbox`: the ctrl+K overlay
- Jump Input `#jq`
- Jump List `#jlist`, made of Jump Rows (`.ji`)
- Key Hints `.keys`

**4. Quick Phrase Box** `#quickbox`: the overlay the quick-phrase shortcut
opens from the Prompt Box
- Phrase Filter `#qq`
- Phrase List `#qlist`, made of Phrase Rows (`.ji`, numbered `.qn`)
- Key Hints `.keys`

**5. New Session Dialog** `#newbox`: from the Sidebar Menu
- Project Search `#find`
- Project List `#projects`, made of Project Rows (`.p`)
- Permission Mode `#nmode`, Model `#nmodel`, Effort `#neffort`
- Provider Mode Note `#nmodenote`: whose starting mode a provider's model put in Permission Mode
- Constellation Field `#ncrow` (2026-12-20): the **Constellation List**
  `#ncon` - the constellations the picked project can start (None - one
  session, the default; a file that does not read is listed, disabled) - and
  the **Constellation Note** `#nconnote`. Picking one greys out Permission
  Mode, Model, Effort and the Background Option (its file sets them) and
  shows the Task Box; Start starts it (POST /api/constellation)
- Background Option `#nbg`: start it in the background
- Task Box `#ntask`: a background session's task (shown when it starts in the
  background, on a host, or as a constellation; filled from the Prompt Box;
  empty starts it idle)
- Remote Note `#nbnote`, Start `#nstart`, Cancel `#ncancel`, Key Hints `.keys`

**6. Path Menu** `#pathmenu`: a click on a Path in the chat - the path
(`.cap`), then View in window and View split screen (a file the File Viewer
reads, 2026-12-25), Open, Open folder, Copy path (`[data-pact]`). A Markdown
link to a file (`.pth.mdlink`) is a Path whatever is highlighted.

**The Dock** `#dock` (2026-12-25, `dock.js`): a pane in the chat's place
(`#app.dock-full`: the main column steps aside; another session or view,
Esc or close takes it back) or beside it (`#app.dock-split`, the Dock Grip
`#dockgrip` between them). Dock Header `#dockhd`: Dock Title `#dockname`,
Dock Line `#docksub`, its owner's Dock Tools `#docktools`, Layout Switch
`#docklayout` (Split screen / Fill window), Close `#dockclose`; Dock Body
`#dockbody`. Its first owner is the **File Viewer** (`fileview.js`):
Markdown with Contents, code at its line, logs, diffs, JSON, JSON Lines, CSV
and TSV; Back, Raw, Reload, Open, Folder, Copy path (`[data-fv]`).

**7. New Session Check** `#spawnbox`: before another session is started in a
worktree, or when there is something to warn about - Check Text `#sbbody`
(with a Warning `.sbwarn`), Check Buttons `#sbbar` (`[data-sb]`: Create
worktree, Use the same folder, Copy changes and continue, Start without
context, Cancel), Check Footer `#sbfoot`

The same box is the **Relay Plan Card** (2026-12-04, titled Relay): what a
message asking for a build-and-review cycle would start (Task, Builds,
Reviews, Rounds, and where the work goes), a Warning when a model was not
found, and Start Relay, Send as a message instead, Cancel (`[data-sb]`
relay, send, cancel)

## Chat Matrix and Map, where the chat goes (2026-12-12)

- **Matrix View** `#matrixview` and **Map View** `#mapview`, in place of
  the Session Pane while they show (`#app.sys`, with `.matrix` or `.map`);
  the prompt box and the Header Controls step aside
- **Pop Out Button** `#popbtn`, in `#sysctl` at the head's right: moves
  the view to a window of its own (`/matrix`, `/map`)

## Constellation View, where the chat goes (2026-12-22)

- **Constellation View** `#conview` (`#app.conv`), in place of the Session
  Pane while a Constellation Row is picked; the prompt box gives the
  constellation its task (its first, or the next run's), and Queue, the
  Send menu and Stop step aside
  - **Agent Bar** `#conbar`: its agents (`.cagent`, `.on` while working; a
    finished one a button that reads its conversation), then Stop (running)
    or Close (not running), and Show on Map
  - **Constellation Log** `#conlog`: each run's task as your turn (*you ·
    run N*), then each agent's answer, a **Step Block** (`details.constep`,
    the last of a run open) with *Open conversation* (`[data-conread]`),
    then the run's **End Line** (`.conline.conend`)
- **Read-Only Conversation**: the same view (`#conview.reading`) showing a
  session that has no row any more - a finished member's or Helper's, from
  the Agent Bar, a Step Block or a Map card - with **Resume**
  (`data-conact=resume`) and, from a constellation, **Back to the
  constellation**

## Chat Matrix window

The same grid fills `#mx` in the Matrix View and in its own window
(`body.mxpage`), where it has the whole window: no bar, and closing the
window is the way back (2026-12-15). The Map's own window (`/map`,
`body.mappage`) has no Back Button either.

The Map is laid out by depth (2026-12-13): a **Map Row** (`.mband`) per session you started, the **No-Starter Row** (`.mband.orphan`, labelled *No starter on the map*) on top; **Host Pills** (`.mcard.mnet`, `data-mapnode="net:..."`) at the end of each row; **Map Lines** (`#mapcanvas path`: `.start`, `.start.cmd`, `.req.open`, `.req.done`; `.far` when not joined to the card picked), each leaving its card at a **Line Dot** (`.mnetport`) and bridging where it crosses another. The Map Bar's *Network* and *Claude Code traffic* toggles (`data-mapopt=network`, `claude`) show the hosts and Claude Code's own traffic.

A **Constellation Card** (2026-12-20, kind word CONSTELLATION, `.mk.k-constellation`) is a flow constellation, like a Relay's card: its name and task, its agents, and a **Members Strip** (`.ml.strip`) with those working now marked (`.cur`); its details list the agents and steps, with **Open** (its Constellation View) and **Stop constellation** (`data-mapact=constellation_stop`). A led constellation has no card of its own: its lead session's card says LEAD. Every agent of a constellation is a **Member Card** (kind word MEMBER; 2026-12-22 for a flow's too), named for the member, with *in NAME* on its second line and a Constellation row in its details: a flow's hang from its card, a led one's from its lead, and one with no Helper on the map yet says *not started yet* (or *between turns*). A finished one's details have *Open conversation*, read-only. Each of a session's subagents and teammates is a card of its own (kind word SUBAGENT or TEAMMATE, 2026-12-22), named for what it was given; past the ones listed, one card counts the rest.

Only what is active shows (2026-12-19): **Resource Lines** (`#mapcanvas path.res`, `.res.live` while open) join a card to each pill it is actively using; the **Inactive Fold** (`.mcard.more.idle`, `[data-mapidle]`, *+N inactive*, opened *Fold N inactive*) under a card holds what it started that is not active; the row's **More Pill** (`.mcard.mnet.more`, `[data-maphosts]`, *+N more*) holds its inactive pills and the hosts past eight; the **Inactive Count** in the Map Bar's foot (`#mapfoot [data-mapopt=inactive]`) the rows not active; **Show inactive** (`data-mapopt=inactive`) shows them all, faded (`.mcard.idle`); a card on the map doing nothing itself is `.mcard.quiet`.

- **Matrix Grid** `#grid`
- **Matrix Tile** `.tile`
  - Tile Header `.th`: State Dot (pulses while working), Tile Name
    (`.nm`), Tile Meta (`.meta`)
  - Attention Line `.why`
  - Tile Body `.tb`: scrolls with the mouse wheel, no scroll bar; one left
    at its end follows new replies, one scrolled back (`data-away`) stays
    - Reply `.rp`
    - Step Chip `.cur`, in three variants: tool, thought (`.thought`) and
      wait (`.wait`: "waiting on …" or "Agent working")
- **Stats Tile** `.tile.stat`: scrolls with the mouse wheel, no scroll bar
  - Tile Meters `.meters.top`: the Usage Meter's bars, pace and plan lines
    and Model Mix, always open (the spend lines are left out; the tile spells
    the spend out below)
  - Current Sessions: Spend Figure `.big`, token line
  - Global Table: this machine's spend in each of the account's windows
  - By-Session Table
- **Offline Banner** `#gone`

## Settings window (`/settings`)

- **Settings Form** `#set`: a section per part of `config.json`, each
  **Setting** `.f[data-key]` with its label, control, help, and **When Line**
  `.when` (`.live`: applies at once; otherwise which restart it waits on).
  Changed settings are marked `.dirty`, refused ones `.bad` with the reason
  in `.err`. The Notifications section also has the **Desktop Notification
  Switch** `#desk` (`#deskrow`; per browser, not in `config.json`, applies
  at once) and ntfy's last error when there is one.
- **Rows without a setting** `.f[data-find]` (2026-11-30; Find matches
  their `data-find` words): Updates' **Roll Back** `#rollf` (shown while a
  previous binary is kept) and **Install a Version** `#pinf`; Dictation's
  **Model Files** (`#vfst`, Check `#vfcheck`, Download `#vfget`, its log
  `#vflog`); Remotes and Containers' **Remove** `[data-remove]` on each host.
- **Remotes and Containers** `#sec-remote` (2026-12-18, was Remote machines):
  **Added** (each entry with its route: SSH, or a container and where it
  runs; Test `[data-test]`, Remove `[data-remove]`, Refresh now `#rrefresh`),
  **Containers** `#rctr` (the list `#rctr-list`, per place `.cplace`;
  **Set up…** `[data-csetup]` opens a container's **Container Form**
  `.cform` with Name `.c-name`, Label `.c-label`, User `.c-user`, Test
  `[data-ctest]` and Add `[data-cadd]`; **Look again** `#rctr-find`), and
  **Add a machine** `#radd`.
- **Service Section** `#sec-service`: **Service Parts** `#svc`, a row per
  part (dispatcher, Stream Deck, hotkey) with its state and Start / Stop /
  Restart `[data-svc][data-part]`, then Restart everything and Stop
  everything (`data-part="all"`).
- **Event Log** `#sec-events`: Filter `#evq`, Refresh `#evrefresh`, the
  table `#evlist`.
- **Ask Row** `.ask`: the step before something that cannot be taken back
  (`confirmIn`): the question, Yes and Cancel, in place of the button.
- **Shortcut List** `#keys`: every keyboard shortcut (`ui.SHORTCUTS`), as a
  table under the form; keys that are settings show their saved value.
- **Restart Note** `#wait`: saved settings waiting for a restart, with the
  command.
- **Save Bar** `#bar`: status `#msg`, Revert `#revert`, Save `#save`
  (also ctrl+S).

## Names kept apart

- **Session Tile** (sidebar) and **Matrix Tile** (Chat Matrix): both are
  "tiles" in the code.
- **Session Actions** (`#acts`, in the Session Header) and **Tile Actions**
  (`.acts`, on each Session Tile).
- **Status Panel** (`#status`) and a session's state: the state is the
  **State Dot** / **State Label**, never "status".
- **Panels** and **Panes**: the tab bodies (Changes, Activity, Worktrees)
  are Panels. History and Insights are Panes, because each takes over the
  whole Main Area. All of them share the `.panel` class.
