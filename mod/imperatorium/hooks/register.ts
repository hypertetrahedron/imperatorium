// The Imperatorium mod: the dispatcher's hand inside each Claude Code session.
//
// Every couple of seconds, and at once when a turn starts or ends or usage
// changes, it beats to the dispatcher (POST /api/mod/beat): busy or idle, the
// session's context, cost and rate limits. The reply carries the prompts
// waiting for this session, which it submits with `$.prompt.submit` - the
// call waits for the session to be idle - and the line it shows under the
// prompt. A prompt the person sent from the Imperatorium window comes marked
// `as_user` and is submitted as their own words; anything else is submitted
// framed under this mod's name.
//
// A reply can also ask it to stop the running turn (the window's Stop, or
// Esc there): it cancels the main loop's turn with `$.turn.abort`, as Esc at
// the terminal does, and says on its next beat what came of it.
//
// A reply can carry ops (0.4.0): a slash command the person sent from the
// window, run with `$.command.run` as if typed so its output goes back to
// the window; and reads of the session's context, usage, status, settings
// and /config rows, or one /config change, for the window to show. Each
// answer goes back on the next beat (`results`). It also lists the
// session's slash commands (`commands`) for the window's prompt box.
//
// It also answers `tool.check` from the dispatcher's permission policy
// (POST /api/mod/check), for the calls the session's rules and mode would put
// to the person. Anything unsure, slow or broken leaves the session's own
// decision standing.
//
// Every request carries the token the dispatcher keeps in its state folder
// (`mod-token`). With no dispatcher, the mod does nothing at all.
import type { EngineInterface, Register } from 'claude-code'

type Engine = EngineInterface

const MOD_VERSION = '0.6.1'
const BEAT_MS = 2000
// How often the session's command list is sent again: a dispatcher that
// restarted has forgotten it, and plugins come and go.
const COMMANDS_MS = 60000
// How long a permission check waits for the dispatcher before leaving the
// decision to the session: a tool call should never wait on it for long.
const CHECK_WAIT_MS = 1500
// A request the dispatcher has not answered by then is given up on: the
// engine's fetch has no timeout of its own, and a beat waiting forever would
// hold back every beat after it (`beating` stays set).
const POST_TIMEOUT_MS = 10_000
// After three beats in a row go unanswered the timer slows down, doubling the
// wait each miss up to a minute: with no dispatcher there is nothing to hurry
// for, and each try reads the token files and lists the commands again.
const BACKOFF_AFTER = 3
const BACKOFF_MAX_MS = 60_000
// What one beat may carry of op results and turn reports, as encoded JSON
// (characters, so at most three times that in bytes). The dispatcher answers
// 413 to a body over 4 MiB, and a beat it refuses is retried whole, so one
// oversized beat would otherwise shut out every beat after it. The rest waits
// for a later beat.
const BODY_BUDGET = 900_000
// What is kept of a turn's answer that alone outgrows the budget.
const ANSWER_KEEP = 100_000
// Tools a hook can only tighten (a question to the person, a plan to
// approve): an allow from here would not dismiss their dialog.
const PERSON_TOOLS = new Set(['AskUserQuestion', 'ExitPlanMode'])

type Offered = { id: string; text: string; as_user: boolean }
type Ack = { id: string; outcome: 'accepted' | 'submitted' | 'dropped'; reason?: string }
type Op = { id: string; op: string; args?: Record<string, unknown> }
type OpResult = { id: string; ok: boolean; data?: unknown; error?: string; truncated?: boolean }
type BeatReply = { ok?: boolean; deliver?: Offered[]; status?: string | null; stop?: string | null; stop_turn?: string | null; ops?: Op[] }
// What came of a stop the dispatcher asked for, by its id.
type Stopped = { id: string; outcome: 'aborted' | 'idle' | 'failed' | 'moved_on'; reason?: string }
type CheckReply = { verdict?: string; reason?: string }

// The module's state. A reload starts it over: the dispatcher re-offers a
// prompt that was never accepted, and the next beat restores the rest.
let endpoint = 'http://127.0.0.1:8792'
// IMPERATORIUM_MOD_ENDPOINT was given: the dispatcher's own file does not
// override it.
let endpointFixed = false
let token: string | null = null
let sessionId = ''
let cwd = ''
let busy = false
let turnStarted: number | null = null
// The main loop's running turn, the id `$.turn.abort` takes.
let turnId: string | null = null
let stopped: Stopped[] = []
const stopsSeen = new Set<string>()
let interactive = false
let surfaces: readonly string[] = []
let version = ''
let usage: Record<string, unknown> | null = null
let usageDirty = false
let acks: Ack[] = []
let beating = false
let failures = 0
// Not before this time does the timer beat again (see BACKOFF_AFTER).
let backoffUntil = 0
// Requests in a row that got no usable answer: every third drops the cached
// token so the token and endpoint files are read again (a dispatcher that
// restarted may listen elsewhere, under a new token).
let transportFailures = 0
let shown: string | undefined
const seen = new Set<string>()
let results: OpResult[] = []
const opsSeen = new Set<string>()
let commands: unknown[] | null = null
let commandsSig = ''
let commandsSentAt = -Infinity
// Requests from other sessions (0.6.0, 2026-12-08): the turn each started,
// found by the marker the dispatcher puts in the request's text, and the
// answer it ended with - so a reply is never taken from someone else's turn.
const REQUEST_MARK = /⟦imperatorium request (q_[0-9a-f]{8})⟧/
const requestOfTurn = new Map<string, string>()
type TurnReport = { event: 'start' | 'end'; turn_id: string; request: string; reason?: string; answer?: string; aborted?: boolean; truncated?: boolean }
let turnReports: TurnReport[] = []

// Where the dispatcher keeps its state, as dispatcher.default_state_path
// decides it: %LOCALAPPDATA%, $XDG_STATE_HOME, or ~/.local/state, then
// imperatorium (or ccontrol, before the 2026-10-20 rename).
async function readToken($: Engine): Promise<string | null> {
  try {
    return await findToken($)
  } catch {
    // The mod is unloading, or the environment cannot be read: no token now.
    return null
  }
}

// A loopback http address: the only place the mod's token is ever sent.
// An override from the environment is held to it too, so a project's
// settings cannot point the token at another machine (2026-12-12 review).
export const LOOPBACK = /^http:\/\/(127\.0\.0\.1|localhost|\[::1\]):\d{1,5}$/

async function findToken($: Engine): Promise<string | null> {
  // A test dispatcher's own token, set by whoever started the session: a
  // file called mod-token, as the dispatcher writes it - not any file.
  const named = await $.env.get('IMPERATORIUM_MOD_TOKEN_FILE')
  if (named && /(^|[\\/])mod-token$/.test(named)) {
    try {
      const got = String(await $.fs.read(named)).trim()
      return got.length >= 32 ? got : null
    } catch {
      return null
    }
  }
  const bases: string[] = []
  const local = await $.env.get('LOCALAPPDATA')
  if (local) bases.push(local)
  const xdg = await $.env.get('XDG_STATE_HOME')
  if (xdg) bases.push(xdg)
  const home = (await $.env.get('HOME')) || (await $.env.get('USERPROFILE'))
  if (home) bases.push(home + '/.local/state')
  for (const base of bases) {
    // Only `imperatorium`: the pre-2026-10-20 `ccontrol` folder is not read
    // (paths.rs state_dir), so a leftover token cannot win over the live one.
    for (const name of ['imperatorium']) {
      try {
        const got = String(await $.fs.read(base + '/' + name + '/mod-token')).trim()
        if (got.length >= 32) {
          await readEndpoint($, base + '/' + name + '/mod-endpoint')
          return got
        }
      } catch {
        // Not there: try the next place.
      }
    }
  }
  return null
}

// Where the dispatcher that wrote the token listens (it writes this beside
// it at start), so a port other than 8792 is found. Only a loopback http
// address is taken: the mod's token goes wherever this points.
async function readEndpoint($: Engine, file: string) {
  if (endpointFixed) return
  try {
    const got = String(await $.fs.read(file)).trim()
    if (LOOPBACK.test(got)) endpoint = got
  } catch {
    // An older dispatcher writes none: the default stands.
  }
}

function transportFailed() {
  transportFailures += 1
  if (transportFailures % 3 === 0) token = null
}

async function post($: Engine, path: string, body: unknown, timeoutMs = POST_TIMEOUT_MS): Promise<unknown> {
  if (!token) token = await readToken($)
  if (!token) return null
  let res
  try {
    // The fetch takes no AbortSignal, but `timeoutMs` cancels the request in
    // the engine; the race still frees this call at the same moment.
    res = await Promise.race([
      $.http.fetch(endpoint + path, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Imperatorium-Mod': token },
        body: JSON.stringify(body),
        timeoutMs,
      }),
      $.clock.sleep(timeoutMs).then(() => null),
    ])
  } catch {
    transportFailed()
    return null
  }
  if (!res) {
    transportFailed()
    return null
  }
  if (res.status === 403) {
    // A new token (the dispatcher's state folder was reset): read it again.
    token = null
    return null
  }
  if (!res.ok) {
    transportFailed()
    return null
  }
  transportFailures = 0
  try {
    return JSON.parse(res.text)
  } catch {
    return null
  }
}

// What the dispatcher last said about this session, for /imperatorium only.
// Nothing goes in the terminal's status line: the window is where people
// look (2026-11-24, the user's call). A module hot-reloaded over one that
// did write there clears it once (see session.start).
function show(_$: Engine, text: string | undefined) {
  shown = text
}

// The timer's beat: not while the dispatcher has been silent and the backoff
// has not run out. Events (a turn starting or ending) beat at once.
async function tick($: Engine) {
  if (failures >= BACKOFF_AFTER && (await $.clock.now()) < backoffUntil) return
  await beat($)
}

async function beat($: Engine) {
  if (beating) return
  beating = true
  try {
    await beatOnce($)
  } catch {
    // Unloading mid-beat: the next module's first beat starts over.
  } finally {
    beating = false
  }
}

// The session's id now: a /clear goes on under a new id and fires no
// session.start, so the id read there goes stale (2026-11-21: a session
// /cleared at its start beat under its old id for hours, so the dispatcher
// had no mod for it and sent the window's prompts framed as a peer's).
// A new id also needs its figures sent again (2026-12-08): the dispatcher
// dropped the old id's at its SessionEnd, so the window's status bar had no
// model for the cleared session until its first turn finished.
async function currentId($: Engine) {
  const now = await $.session.id().catch(() => sessionId)
  const changed = !!now && !!sessionId && now !== sessionId
  if (now) sessionId = now
  if (changed) await measure($)
  return sessionId
}

// The next of `queue`'s items that fit in `room` (characters of encoded
// JSON). One that alone outgrows the whole budget is cut down by `shrink`
// rather than waiting for room it will never have.
function fit<T>(queue: T[], room: number, shrink: (item: T) => T) {
  const sizeOf = (x: T) => {
    try {
      return JSON.stringify(x).length + 1
    } catch {
      return Infinity
    }
  }
  const send: T[] = []
  let i = 0
  for (; i < queue.length; i++) {
    let item = queue[i]
    let size = sizeOf(item)
    if (size > BODY_BUDGET) {
      item = shrink(item)
      size = sizeOf(item)
    }
    if (size > room) break
    send.push(item)
    room -= size
  }
  return { send, rest: queue.slice(i), room }
}

const shrinkResult = (r: OpResult): OpResult => ({
  id: r.id, ok: false, truncated: true, error: 'result too large to send',
})
const shrinkTurn = (t: TurnReport): TurnReport => ({
  ...t, answer: typeof t.answer === 'string' ? t.answer.slice(0, ANSWER_KEEP) : undefined, truncated: true,
})

async function beatOnce($: Engine) {
  if (!(await currentId($))) return
  {
    const sending = acks
    acks = []
    const reporting = stopped
    stopped = []
    const body: Record<string, unknown> = {
      session_id: sessionId,
      cwd,
      busy,
      turn_started: turnStarted,
      interactive,
      surfaces,
      version,
      mod_version: MOD_VERSION,
      acks: sending,
    }
    if (reporting.length) body.stopped = reporting
    if (turnId) body.turn_id = turnId
    let listing = await commandsToSend($)
    if (listing) body.commands = listing
    if (usageDirty && usage) {
      body.usage = usage
      usageDirty = false
    }
    // The budget is for the whole body: what is always sent comes off it
    // first. A command listing too big to fit waits, so liveness still goes.
    let base = JSON.stringify(body).length
    if (base > BODY_BUDGET && listing) {
      delete body.commands
      listing = null
      commandsSentAt = -Infinity
      base = JSON.stringify(body).length
    }
    // Turn reports first (they are small), then op results, in what is left of
    // the budget; the rest stays queued for the next beat.
    const turnFit = fit(turnReports, Math.max(0, BODY_BUDGET - base), shrinkTurn)
    const turnsSent = turnFit.send
    turnReports = turnFit.rest
    if (turnsSent.length) body.turns = turnsSent
    const resultFit = fit(results, turnFit.room, shrinkResult)
    const answering = resultFit.send
    results = resultFit.rest
    if (answering.length) body.results = answering
    const reply = (await post($, '/api/mod/beat', body)) as BeatReply | null
    if (!reply || !reply.ok) {
      // Not delivered: keep the acks and the usage for the next beat.
      acks = sending.concat(acks)
      stopped = reporting.concat(stopped)
      results = answering.concat(results)
      turnReports = turnsSent.concat(turnReports)
      if (listing) commandsSentAt = -Infinity
      if (body.usage) usageDirty = true
      failures += 1
      if (failures >= BACKOFF_AFTER) {
        show($, undefined)
        const wait = Math.min(BEAT_MS * 2 ** (failures - BACKOFF_AFTER + 1), BACKOFF_MAX_MS)
        backoffUntil = (await $.clock.now()) + wait
      }
      return
    }
    failures = 0
    backoffUntil = 0
    show($, reply.status ? 'Imperatorium · ' + reply.status : undefined)
    if (reply.stop) stop($, reply.stop, reply.stop_turn)
    for (const offered of reply.deliver || []) deliver($, offered)
    for (const op of reply.ops || []) runOp($, op)
  }
}

// The session's slash commands when they changed, or once a minute.
async function commandsToSend($: Engine): Promise<unknown[] | null> {
  const now = await $.clock.now()
  if (commands && now - commandsSentAt < COMMANDS_MS) return null
  try {
    const list = (await $.command.list()).map(c => ({
      name: c.name, description: c.description, source: c.source,
    }))
    const sig = JSON.stringify(list)
    if (sig === commandsSig && now - commandsSentAt < COMMANDS_MS) return null
    commands = list
    commandsSig = sig
    commandsSentAt = now
    return list
  } catch {
    return null
  }
}

// What the session's context holds, as /context breaks it down, estimated
// locally (no token-count requests); the grid itself is the terminal's.
async function contextNow($: Engine) {
  const got = await $.session.usage({ breakdown: 'summary' })
  const b = got.context.breakdown
  return {
    context: { tokens: got.context.tokens, window: got.context.window, percent: got.context.percent },
    breakdown: b && {
      categories: b.categories, totalTokens: b.totalTokens, maxTokens: b.maxTokens,
      percentage: b.percentage, model: b.model, memoryFiles: b.memoryFiles, mcpTools: b.mcpTools,
    },
  }
}

async function statusNow($: Engine) {
  const quiet = <T>(p: Promise<T>) => p.catch(() => null)
  const id = await quiet($.session.identity())
  const tools = (await quiet($.tool.list())) || []
  const servers = [...new Set(tools.map(t => /^mcp__(.+?)__/.exec(t.name)?.[1]).filter(Boolean))]
  return {
    version: await quiet($.session.version()),
    model: await quiet($.session.model()),
    cwd: await quiet($.session.cwd()),
    root: await quiet($.session.root()),
    repo: await quiet($.session.repo()),
    identity: id && !('deny' in id && id.deny) ? id : null,
    surfaces: await quiet($.session.surfaces()),
    mcp_servers: servers,
    mod_version: MOD_VERSION,
  }
}

async function opData($: Engine, op: Op): Promise<unknown> {
  const args = op.args || {}
  switch (op.op) {
    case 'command': {
      const got = await $.command.run({ command: String(args.command), args: String(args.args ?? '') })
      return { text: got.text }
    }
    case 'context':
      return contextNow($)
    case 'usage':
      return { ...(await $.session.usage()), model: await $.session.model() }
    case 'status':
      return statusNow($)
    case 'config':
      return { rows: await $.config.list() }
    case 'config_set': {
      const got = await $.config.set({ key: String(args.key), value: args.value as never })
      if (got && 'deny' in got && got.deny) throw new Error(String(got.deny))
      return got
    }
    case 'settings':
      return {
        permissions: await $.settings.read({ key: 'permissions' }).catch(() => null),
        hooks: await $.settings.read({ key: 'hooks' }).catch(() => null),
      }
    // Stops one background task - a shell, a subagent, a monitor, a
    // teammate - with Claude Code's own TaskStop, as the model would, but
    // with no turn (2026-12-05, Stop all: docs/research-stop-all.md).
    case 'task_stop': {
      const got = await $.tool.call({ tool: 'TaskStop', task_id: String(args.task_id) } as never) as { text?: string; isError?: boolean }
      if (got && got.isError) throw new Error(got.text || 'TaskStop failed')
      return { text: got && got.text ? got.text : null }
    }
    default:
      throw new Error('unknown op ' + op.op)
  }
}

// Runs one op, once: a command offered again is never run twice.
function runOp($: Engine, op: Op) {
  if (opsSeen.has(op.id)) return
  opsSeen.add(op.id)
  opData($, op).then(
    data => { results.push({ id: op.id, ok: true, data }); void beat($) },
    (error: unknown) => {
      results.push({ id: op.id, ok: false, error: error instanceof Error ? error.message : String(error) })
      void beat($)
    },
  )
}

// Ends the main loop's running turn, once per request: its tools stop, as
// with Esc at the terminal. Nothing running is said, not an error.
function stop($: Engine, id: string, expected?: string | null) {
  if (stopsSeen.has(id)) return
  stopsSeen.add(id)
  if (!busy || !turnId) {
    stopped.push({ id, outcome: 'idle' })
    void beat($)
    return
  }
  // A guarded stop (an expected_turn, a request's own turn) is for that turn
  // only: if another has begun since it was asked for, it is left running.
  if (expected && expected !== turnId) {
    stopped.push({ id, outcome: 'moved_on', reason: 'another turn is running' })
    void beat($)
    return
  }
  $.turn.abort({ turnId }).then(
    () => { stopped.push({ id, outcome: 'aborted' }); void beat($) },
    (error: unknown) => { stopped.push({ id, outcome: 'failed', reason: String(error) }); void beat($) },
  )
}

function deliver($: Engine, offered: Offered) {
  if (seen.has(offered.id)) {
    // Offered again because our acceptance never arrived: say it again.
    acks.push({ id: offered.id, outcome: 'accepted' })
    return
  }
  seen.add(offered.id)
  acks.push({ id: offered.id, outcome: 'accepted' })
  const args = offered.as_user
    ? { text: offered.text, asUser: true as const }
    : { text: offered.text }
  // Not awaited: it resolves when the prompt's turn starts, once the session
  // is idle, which may be long after this beat.
  $.prompt.submit(args).then(
    (result: { drop?: string } | undefined) => {
      acks.push(result && result.drop
        ? { id: offered.id, outcome: 'dropped', reason: result.drop }
        : { id: offered.id, outcome: 'submitted' })
    },
    (error: unknown) => {
      acks.push({ id: offered.id, outcome: 'dropped', reason: String(error) })
    },
  )
}

// The model is read on its own (2026-12-08): before a session's first turn
// it may have no usage to report, and a failed usage read used to take the
// model with it, so the window showed none until the first reply.
async function measure($: Engine) {
  let got: Record<string, unknown> | undefined
  try {
    got = (await $.session.usage()) as unknown as Record<string, unknown>
  } catch {
    // No figures yet: the next measurement brings them.
  }
  const model = await $.session.model().catch(() => undefined)
  if (!got && !model) return
  usage = { ...(got || (usage as Record<string, unknown> | undefined) || {}), model }
  usageDirty = true
}

export const register: Register = (on, options) => {
  const configured = (options as Record<string, unknown>).endpoint
  if (typeof configured === 'string' && LOOPBACK.test(configured.replace(/\/+$/, ''))) {
    endpoint = configured.replace(/\/+$/, '')
  }

  on('session.start', async ($, e, next) => {
    // Whatever fails here, the session's own start goes on (`next`) and the
    // beat loop still begins: a beat finds the id again if it was not read.
    const attempt = async (step: () => unknown) => {
      try {
        await step()
      } catch {
        // This figure is missing for now; the next beat or measurement fills it.
      }
    }
    try {
      // A test dispatcher elsewhere, for this session only.
      const override = await $.env.get('IMPERATORIUM_MOD_ENDPOINT').catch(() => undefined)
      if (override && LOOPBACK.test(override.replace(/\/+$/, ''))) {
        endpoint = override.replace(/\/+$/, '')
        endpointFixed = true
      }
      cwd = e.cwd
      interactive = e.isInteractive
      await attempt(async () => { sessionId = await $.session.id() })
      await attempt(async () => { surfaces = await $.session.surfaces() })
      await attempt(async () => { version = (await $.session.version()).version })
      await attempt(() => measure($))
      await attempt(() => $.ui.status(undefined))
      await attempt(() => $.command.register({
        name: 'imperatorium',
        description: 'Show what the Imperatorium dispatcher knows about this session',
        immediate: true,
      }))
    } catch {
      // Unloading, or the environment cannot be read: start the loop anyway.
    }
    try {
      $.clock.every(BEAT_MS, () => {
        void tick($)
      })
      void beat($)
    } catch {
      // No timer: event-driven beats still go.
    }
    return next(e)
  })

  on('command.run', { command: 'imperatorium' }, async ($, e) => {
    if (!token) token = await readToken($)
    if (!token) {
      return { text: 'Imperatorium: no dispatcher token found - is the dispatcher installed and running?' }
    }
    const lines = [
      'Imperatorium mod ' + MOD_VERSION + ' · dispatcher ' + endpoint,
      failures ? 'not answering (' + failures + ' beats missed)' : 'connected',
      shown ? shown : 'nothing waiting',
    ]
    return { text: lines.join('\n') }
  })

  on('turn.start', async ($, e, next) => {
    if (e.agentId === undefined) {
      busy = true
      turnId = e.turnId
      turnStarted = await $.clock.now()
      const asked = REQUEST_MARK.exec(e.text || '')
      if (asked) {
        requestOfTurn.set(e.turnId, asked[1])
        turnReports.push({ event: 'start', turn_id: e.turnId, request: asked[1] })
      }
      void beat($)
    }
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    const result = await next(e)
    if (e.agentId === undefined) {
      const request = requestOfTurn.get(e.turnId)
      if (request) {
        requestOfTurn.delete(e.turnId)
        turnReports.push({ event: 'end', turn_id: e.turnId, request, reason: e.reason,
                           answer: e.answer, aborted: e.isAborted })
      }
      busy = false
      turnId = null
      turnStarted = null
      // After the turn's own return: reading the figures must not hold it up.
      void measure($).then(() => beat($)).catch(() => {})
    }
    return result
  })

  on('session.measure', async ($, e, next) => {
    // A model that cannot be read keeps the last one; the figures still go.
    const model = await $.session.model().catch(() => (usage ? usage.model : undefined))
    usage = { context: e.context, rateLimits: e.rateLimits, cost: e.cost, model }
    usageDirty = true
    return next(e)
  })

  // The permission policy, for the calls the session would put to the
  // person. Its verdict is the dispatcher's policy.decide, the one the
  // PermissionRequest hook runs, and only where auto-approval is switched on.
  on('tool.check', async ($, e, next) => {
    const base = await next(e)
    if (base.decision !== 'ask' || PERSON_TOOLS.has(e.tool)) return base
    // The id and cwd reads are inside the raced promise too: the cap covers
    // everything on the permission path, not only the request.
    const asked = (async () => post($, '/api/mod/check', {
      session_id: await currentId($),
      cwd: await $.session.cwd(),
      tool_name: e.tool,
      tool_input: e.input,
      agent_id: e.agentId,
      read_only: e.isReadOnly === true,
    }, CHECK_WAIT_MS + 500))().catch(() => null)
    const got = (await Promise.race([
      asked,
      $.clock.sleep(CHECK_WAIT_MS).then(() => null),
    ])) as CheckReply | null
    if (got && (got.verdict === 'allow' || got.verdict === 'deny')) {
      return { decision: got.verdict, reason: 'Imperatorium policy: ' + (got.reason || got.verdict) }
    }
    return base
  }).catch(($, e, next) => next(e))
}
