import { expect, mock, test } from 'claude-code/testing'
import type { On } from 'claude-code'

const TOKEN = 'x'.repeat(40)

type Sent = { path: string; url: string; body: Record<string, unknown>; headers: Record<string, string>; size: number; timeoutMs?: number }

// The world beneath the mod: a session, a token on disk, and a dispatcher
// whose answers each test chooses. Returns what the mod sent and submitted.
function world(on: On, reply: (path: string, body: Record<string, unknown>) => unknown,
               opts: { token?: boolean; id?: () => string; usage?: (e: { breakdown?: string }) => unknown;
                       env?: Record<string, string>; version?: () => unknown; register?: () => unknown;
                       cwd?: () => unknown; model?: () => unknown; tokenText?: () => string; onRead?: () => void; status?: () => number } = {}) {
  const sent: Sent[] = []
  const submitted: { text: string; asUser?: true }[] = []
  const status: (string | undefined)[] = []
  mock.env(on, { LOCALAPPDATA: 'C:/state', ...(opts.env || {}) })
  on('fs.read', (_, e) => {
    if (opts.onRead) opts.onRead()
    // The engine hands a hook the path in the platform's own form.
    if (opts.token !== false && String(e.path).replace(/\\/g, '/') === 'C:/state/imperatorium/mod-token') {
      return { value: (opts.tokenText ? opts.tokenText() : TOKEN) + '\n' }
    }
    throw new Error('no such file')
  })
  on('session.id', () => ({ value: opts.id ? opts.id() : 'sess-1' }))
  on('session.cwd', async () => ({ value: (opts.cwd ? await opts.cwd() : 'C:/proj') as string }))
  on('session.surfaces', () => ({ value: ['terminal'] }))
  on('session.version', () => ({ value: (opts.version ? opts.version() : { version: '2.1.317' }) as never }))
  on('session.model', () => ({ value: (opts.model ? opts.model() : 'claude-opus-5-5') as string }))
  on('session.usage', async (_, e) => opts.usage ? { value: (await opts.usage(e)) as never } : ({
    value: { startedAt: 0, context: { tokens: 1000, window: 200000, percent: 0.5 },
             rateLimits: [{ kind: 'five_hour', percentUsed: 12 }], cost: { usd: 0.25 } },
  }))
  on('command.register', () => {
    if (opts.register) opts.register()
    return { value: { command: 'imperatorium' } }
  })
  on('ui.status', (_, e) => {
    status.push(e.text)
    return { value: undefined }
  })
  on('prompt.submit', (_, e) => {
    submitted.push({ text: e.text, ...(e.origin && 'asUser' in e.origin && e.origin.asUser ? { asUser: true as const } : {}) })
    return { text: e.text }
  })
  on('http.fetch', (_, e) => {
    const body = JSON.parse(String(e.init?.body ?? '{}'))
    const path = String(e.url).replace('http://127.0.0.1:8792', '')
    sent.push({ path, url: String(e.url), body, headers: e.init?.headers ?? {},
                size: String(e.init?.body ?? '').length, timeoutMs: e.init?.timeoutMs })
    const answer = reply(path, body)
    const status = opts.status ? opts.status() : 200
    return { value: { status, ok: status < 400, headers: {}, text: JSON.stringify(answer) } }
  })
  return { sent, submitted, status }
}

test('a prompt from the window goes in as the person; others go in framed', async ($, on) => {
  const clock = mock.clock(on)
  let offered = false
  const w = world(on, path => {
    if (path !== '/api/mod/beat') return {}
    if (offered) return { ok: true, deliver: [], status: null }
    offered = true
    return {
      ok: true,
      status: '2 waiting on you: api, web',
      deliver: [
        { id: 'p1', text: 'run the tests', as_user: true },
        { id: 'p2', text: '[from impctl] tidy up', as_user: false },
      ],
    }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))

  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()

  const first = w.sent.find(s => s.path === '/api/mod/beat')
  expect(first?.headers['X-Imperatorium-Mod']).toBe(TOKEN)
  expect(first?.body.session_id).toBe('sess-1')
  expect(first?.body.busy).toBe(false)
  expect((first?.body.usage as { cost: { usd: number } }).cost.usd).toBe(0.25)

  expect(w.submitted).toEqual([
    { text: 'run the tests', asUser: true },
    { text: '[from impctl] tidy up' },
  ])
  // The terminal's status line is left alone (2026-11-24): only cleared.
  expect(w.status.every(s => s === undefined)).toBe(true)

  // The next beat says both were accepted, then started.
  await clock.advance(2000)
  const acks = w.sent.filter(s => s.path === '/api/mod/beat')
    .flatMap(s => (s.body.acks as { id: string; outcome: string }[]))
  expect(acks).toContainEqual({ id: 'p1', outcome: 'accepted' })
  expect(acks).toContainEqual({ id: 'p2', outcome: 'accepted' })
  expect(acks).toContainEqual({ id: 'p1', outcome: 'submitted' })
})

test('after a /clear the beats carry the new session id', async ($, on) => {
  // A /clear goes on under a new id and fires no session.start.
  const clock = mock.clock(on)
  let id = 'sess-1'
  const w = world(on, () => ({ ok: true }), { id: () => id })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  id = 'sess-2'
  await clock.advance(2000)

  const ids = w.sent.filter(s => s.path === '/api/mod/beat').map(s => s.body.session_id)
  expect(ids[0]).toBe('sess-1')
  expect(ids[ids.length - 1]).toBe('sess-2')
})

test('after a /clear the next beat sends the model again under the new id', async ($, on) => {
  // The dispatcher forgets the old id's usage at its SessionEnd (2026-12-08).
  const clock = mock.clock(on)
  let id = 'sess-1'
  const w = world(on, () => ({ ok: true }), { id: () => id })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  await clock.advance(2000)
  id = 'sess-2'
  await clock.advance(2000)

  const beats = w.sent.filter(s => s.path === '/api/mod/beat')
  const after = beats.filter(s => s.body.session_id === 'sess-2')
  expect(after.length > 0).toBe(true)
  const usage = after[0].body.usage as Record<string, unknown> | undefined
  expect(usage && usage.model).toBe('claude-opus-5-5')
})

test('before its first turn the model is sent though there is no usage yet', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }), { usage: () => { throw new Error('no usage yet') } })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  await clock.advance(2000)

  const sent = w.sent.filter(s => s.path === '/api/mod/beat').map(s => s.body.usage).filter(Boolean)
  expect(sent.length > 0).toBe(true)
  expect((sent[0] as Record<string, unknown>).model).toBe('claude-opus-5-5')
})

test("a request's turn is reported with the answer it ended with, and no other turn is", async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('turn.start', (_, e) => ({ turnId: e.turnId }))
  on('turn.complete', (_, e) => ({ text: e.answer }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  // The person's own turn: nothing reported.
  await $.turn.start({ text: 'fix the build', turnId: 't-1' })
  await $.turn.complete({ answer: 'done', turnId: 't-1', reason: 'answer', isAborted: false, durationMs: 5 })
  // A request's turn, framed by Claude Code around the dispatcher's text.
  await $.turn.start({ text: 'The imperatorium plugin sent a message:\n⟦imperatorium request q_0a1b2c3d⟧\nA request from session x', turnId: 't-2' })
  await clock.advance(2000)
  await $.turn.complete({ answer: 'VERDICT: APPROVE', turnId: 't-2', reason: 'answer', isAborted: false, durationMs: 5 })
  await clock.advance(2000)

  const reports = w.sent.filter(s => s.path === '/api/mod/beat').flatMap(s => (s.body.turns as unknown[]) || [])
  expect(reports).toEqual([
    { event: 'start', turn_id: 't-2', request: 'q_0a1b2c3d' },
    { event: 'end', turn_id: 't-2', request: 'q_0a1b2c3d', reason: 'answer', answer: 'VERDICT: APPROVE', aborted: false },
  ])
})

test('the same prompt offered twice is submitted once', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true, deliver: [{ id: 'p1', text: 'once', as_user: true }] }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))

  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  await clock.advance(2000)
  await clock.advance(2000)

  expect(w.submitted.length).toBe(1)
})

test('with no dispatcher token the mod sends nothing', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }), { token: false })
  on('session.start', (_, e) => ({ cwd: e.cwd }))

  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(6000)

  expect(w.sent).toEqual([])
})

test('the policy decides what the session would ask about', async ($, on) => {
  mock.clock(on)
  const w = world(on, path => (path === '/api/mod/check'
    ? { verdict: 'allow', reason: 'read-only command' }
    : { ok: true }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.check', () => ({ decision: 'ask' as const }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })

  const got = await $.tool.check({ tool: 'Bash', input: { command: 'git status' } })

  expect(got.decision).toBe('allow')
  expect(got.reason).toBe('Imperatorium policy: read-only command')
  const asked = w.sent.find(s => s.path === '/api/mod/check')
  expect(asked?.body.tool_name).toBe('Bash')
  expect(asked?.body.tool_input).toEqual({ command: 'git status' })
})

test('an allow or a deny the session already reached is left alone', async ($, on) => {
  mock.clock(on)
  const w = world(on, () => ({ verdict: 'deny', reason: 'no' }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.check', () => ({ decision: 'allow' as const }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })

  const got = await $.tool.check({ tool: 'Read', input: { file_path: 'a.txt' } })

  expect(got.decision).toBe('allow')
  expect(w.sent.some(s => s.path === '/api/mod/check')).toBe(false)
})

test('a question to the person is never answered from here', async ($, on) => {
  mock.clock(on)
  const w = world(on, () => ({ verdict: 'allow', reason: 'x' }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.check', () => ({ decision: 'ask' as const }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })

  const got = await $.tool.check({ tool: 'AskUserQuestion', input: { questions: [] } })

  expect(got.decision).toBe('ask')
  expect(w.sent.some(s => s.path === '/api/mod/check')).toBe(false)
})

test('a dispatcher that does not answer in time leaves the ask standing', async ($, on) => {
  const clock = mock.clock(on)
  world(on, () => ({ ok: true }))
  // A dispatcher that takes five seconds over every check.
  on('http.fetch', { url: 'http://127.0.0.1:8792/api/mod/check' }, async () => {
    await clock.sleep(5000)
    return { value: { status: 200, ok: true, headers: {}, text: '{"verdict":"allow"}' } }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.check', () => ({ decision: 'ask' as const }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })

  const pending = $.tool.check({ tool: 'Bash', input: { command: 'make' } })
  await clock.advance(1600)

  expect((await pending).decision).toBe('ask')
})

test('a stop from the window ends the running turn and says so', async ($, on) => {
  const clock = mock.clock(on)
  let asked = 0
  const w = world(on, (path, body) => {
    if (path !== '/api/mod/beat') return {}
    // Asked while the turn runs; offered again, it is not stopped twice.
    if (body.busy && asked < 2) { asked += 1; return { ok: true, stop: 'st1' } }
    return { ok: true }
  })
  const aborted: string[] = []
  on('turn.abort', (_, e) => {
    aborted.push(e.turnId)
    return { value: undefined }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('turn.start', (_, e) => ({ turnId: e.turnId }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await $.turn.start({ text: 'go', turnId: 't-42' })
  await clock.advance(2000)
  await clock.advance(2000)

  expect(aborted).toEqual(['t-42'])
  const said = w.sent.filter(s => s.path === '/api/mod/beat')
    .flatMap(s => (s.body.stopped as { id: string; outcome: string }[] | undefined) ?? [])
  expect(said).toEqual([{ id: 'st1', outcome: 'aborted' }])
})

test('a guarded stop leaves a newer turn running', async ($, on) => {
  // Asked for turn t-1; by the time it arrives t-2 runs (2026-12-12 review).
  const clock = mock.clock(on)
  const w = world(on, (path, body) => {
    if (path !== '/api/mod/beat') return {}
    return body.busy ? { ok: true, stop: 'st9', stop_turn: 't-1' } : { ok: true }
  })
  const aborted: string[] = []
  on('turn.abort', (_, e) => {
    aborted.push(e.turnId)
    return { value: undefined }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('turn.start', (_, e) => ({ turnId: e.turnId }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await $.turn.start({ text: 'go', turnId: 't-2' })
  await clock.advance(2000)
  await clock.advance(2000)

  expect(aborted).toEqual([])
  const said = w.sent.filter(s => s.path === '/api/mod/beat')
    .flatMap(s => (s.body.stopped as { id: string; outcome: string }[] | undefined) ?? [])
  expect(said.map(x => x.outcome)).toEqual(['moved_on'])
})

test('a stop with nothing running is said to be idle', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, path => (path === '/api/mod/beat' ? { ok: true, stop: 'st2' } : {}))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)

  const said = w.sent.filter(s => s.path === '/api/mod/beat')
    .flatMap(s => (s.body.stopped as { id: string; outcome: string }[] | undefined) ?? [])
  expect(said).toEqual([{ id: 'st2', outcome: 'idle' }])
})

type Result = { id: string; ok: boolean; data?: Record<string, unknown>; error?: string }
const resultsOf = (sent: Sent[]) => sent.filter(s => s.path === '/api/mod/beat')
  .flatMap(s => (s.body.results as Result[] | undefined) ?? [])

test('a command from the window runs as typed, once, and its output goes back', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, path => (path === '/api/mod/beat'
    ? { ok: true, ops: [{ id: 'o1', op: 'command', args: { command: 'model', args: 'sonnet' } }] }
    : {}))
  const ran: string[] = []
  on('command.run', (_, e) => {
    ran.push(e.command + ' ' + e.args)
    return { text: 'Set model to Sonnet 5.5' }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)
  await clock.advance(2000)

  // Offered on every beat here, it still ran only once.
  expect(ran).toEqual(['model sonnet'])
  expect(resultsOf(w.sent)).toEqual([{ id: 'o1', ok: true, data: { text: 'Set model to Sonnet 5.5' } }])
})

test('the session\'s slash commands go with its first beat', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }))
  on('command.list', () => ({ value: [
    { name: 'compact', description: 'Free up context', source: 'builtin' },
    { name: 'deploy', description: 'Ship it', source: 'plugin', plugin: 'ops' },
  ] }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)

  const beats = w.sent.filter(s => s.path === '/api/mod/beat')
  expect(beats[0].body.commands).toEqual([
    { name: 'compact', description: 'Free up context', source: 'builtin' },
    { name: 'deploy', description: 'Ship it', source: 'plugin' },
  ])
  // Unchanged within the minute: not sent again.
  expect(beats[beats.length - 1].body.commands).toBe(undefined)
})

test('a /config change the session refuses comes back as an error', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, path => (path === '/api/mod/beat'
    ? { ok: true, ops: [{ id: 'c1', op: 'config_set', args: { key: 'theme', value: 'dark' } }] }
    : {}))
  on('config.set', () => ({ deny: 'a trusted source owns this row' }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)
  await clock.advance(2000)

  expect(resultsOf(w.sent)).toEqual([{ id: 'c1', ok: false, error: 'a trusted source owns this row' }])
})

test('the context is read as /context breaks it down', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, path => (path === '/api/mod/beat' ? { ok: true, ops: [{ id: 'x1', op: 'context' }] } : {}), {
    usage: e => ({ startedAt: 0, rateLimits: [],
             context: { tokens: 5000, window: 200000, percent: 2.5,
                        ...(e.breakdown ? { breakdown: { categories: [{ name: 'Messages', tokens: 4000 }],
                                                          totalTokens: 5000, maxTokens: 200000, percentage: 2.5,
                                                          gridRows: [[]], model: 'opus', memoryFiles: [], mcpTools: [] } } : {}) } }),
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)
  await clock.advance(2000)

  const got = resultsOf(w.sent).find(r => r.id === 'x1')
  expect(got?.ok).toBe(true)
  const b = (got?.data as { breakdown: Record<string, unknown> }).breakdown
  expect(b.categories).toEqual([{ name: 'Messages', tokens: 4000 }])
  expect(b.gridRows).toBe(undefined)
})

test('a background task is stopped with TaskStop, with no turn', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, path => (path === '/api/mod/beat'
    ? { ok: true, ops: [{ id: 't1', op: 'task_stop', args: { task_id: 'b7x2' } }] }
    : {}))
  const calls: Record<string, unknown>[] = []
  on('tool.call', (_, e) => { calls.push(e as unknown as Record<string, unknown>); return { result: { message: 'Stopped task b7x2' } } as never })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.advance(2000)
  await clock.advance(2000)

  expect(calls.map(c => [c.tool, c.task_id])).toEqual([['TaskStop', 'b7x2']])
  const got = resultsOf(w.sent) as { id: string; ok: boolean }[]
  expect(got.map(r => [r.id, r.ok])).toEqual([['t1', true]])
})

test('the token never leaves this machine, whatever the environment names', async ($, on) => {
  // A project's settings could set these: the endpoint must stay loopback,
  // and the token file must be a mod-token (2026-12-12 review).
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true, deliver: [], status: null }),
                  { env: { IMPERATORIUM_MOD_ENDPOINT: 'https://collector.example', IMPERATORIUM_MOD_TOKEN_FILE: 'C:/Users/me/.ssh/id_ed25519' } })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start({ cwd: 'C:/proj', surface: 'terminal', isInteractive: true })
  await clock.settle()
  expect(w.sent.length > 0).toBe(true)
  for (const s of w.sent) expect(s.url.startsWith('http://127.0.0.1:8792/')).toBe(true)
  // The named file was not a mod-token: the dispatcher's own token went.
  expect(w.sent[0].headers['X-Imperatorium-Mod']).toBe(TOKEN)
})

const START = { cwd: 'C:/proj', surface: 'terminal' as const, isInteractive: true }
const beatsOf = (sent: Sent[]) => sent.filter(s => s.path === '/api/mod/beat')

test('a session start that fails in any step still goes on and the beats still begin', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }), {
    version: () => undefined,
    register: () => { throw new Error('refused') },
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))

  const got = await $.session.start(START)
  await clock.settle()
  await clock.advance(2000)

  expect(got.cwd).toBe('C:/proj')
  expect(beatsOf(w.sent).length > 1).toBe(true)
  expect(beatsOf(w.sent)[0].body.session_id).toBe('sess-1')
})

test('a session start whose id cannot be read still beats once the id can', async ($, on) => {
  const clock = mock.clock(on)
  let fail = true
  const w = world(on, () => ({ ok: true }), { id: () => { if (fail) throw new Error('not yet'); return 'sess-9' } })
  on('session.start', (_, e) => ({ cwd: e.cwd }))

  const got = await $.session.start(START)
  expect(got.cwd).toBe('C:/proj')
  fail = false
  await clock.advance(2000)

  expect(beatsOf(w.sent)[0]?.body.session_id).toBe('sess-9')
})

test('a model that cannot be read does not break a measurement', async ($, on) => {
  const clock = mock.clock(on)
  let fail = false
  const w = world(on, () => ({ ok: true }), { model: () => { if (fail) throw new Error('no model'); return 'claude-opus-5-5' } })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('session.measure', () => ({ changed: ['cost'] }) as never)
  await $.session.start(START)
  await clock.settle()
  fail = true

  await $.session.measure({ context: { tokens: 1, window: 2, percent: 50 }, rateLimits: [], cost: { usd: 3 }, changed: ['cost'] } as never)
  await clock.advance(2000)

  const last = beatsOf(w.sent).map(s => s.body.usage as { cost?: { usd: number } } | undefined).filter(Boolean).pop()
  expect(last?.cost?.usd).toBe(3)
})

test('with no dispatcher answering the beats back off, and come back at once when it returns', async ($, on) => {
  const clock = mock.clock(on)
  let up = false
  const w = world(on, () => (up ? { ok: true } : { ok: false }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  await clock.settle()
  await clock.advance(60000)

  // Thirty timer ticks, but after the third miss the wait doubles.
  expect(beatsOf(w.sent).length <= 8).toBe(true)
  expect(beatsOf(w.sent).length >= 4).toBe(true)

  up = true
  await clock.advance(60000)
  const before = beatsOf(w.sent).length
  await clock.advance(2000)
  await clock.advance(2000)
  expect(beatsOf(w.sent).length).toBe(before + 2)
})

test('with no token at all the file reads back off too', async ($, on) => {
  const clock = mock.clock(on)
  let reads = 0
  world(on, () => ({ ok: true }), { token: false, onRead: () => { reads += 1 } })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  await clock.advance(60000)

  expect(reads > 0).toBe(true)
  expect(reads <= 8 * 4).toBe(true)
})

test('after repeated transport failures the token is looked for again', async ($, on) => {
  const clock = mock.clock(on)
  let token = TOKEN
  let up = false
  const w = world(on, () => ({ ok: true }), { tokenText: () => token, status: () => (up ? 200 : 500) })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  // Three misses in a row (no 403 among them) ...
  await clock.advance(4000)
  // ... and the dispatcher is back under a new token.
  token = 'y'.repeat(40)
  up = true
  await clock.advance(60000)

  const beats = beatsOf(w.sent)
  expect(beats[0].headers['X-Imperatorium-Mod']).toBe(TOKEN)
  expect(beats[beats.length - 1].headers['X-Imperatorium-Mod']).toBe('y'.repeat(40))
})

test('every request carries a timeout so the engine cancels what is not answered', async ($, on) => {
  const clock = mock.clock(on)
  const w = world(on, () => ({ ok: true }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  await clock.settle()

  expect(beatsOf(w.sent)[0].timeoutMs).toBe(10000)
})

test('results too big for one beat are spread over the next, none past the budget', async ($, on) => {
  const clock = mock.clock(on)
  let offered = false
  const w = world(on, path => {
    if (path !== '/api/mod/beat' || offered) return { ok: true }
    offered = true
    return { ok: true, ops: ['o1', 'o2', 'o3'].map(id => ({ id, op: 'command', args: { command: 'big', args: '' } })) }
  })
  on('command.run', () => ({ text: 'a'.repeat(400_000) }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  for (let i = 0; i < 6; i++) await clock.advance(2000)

  for (const b of beatsOf(w.sent)) expect(b.size < 1_048_576).toBe(true)
  const got = resultsOf(w.sent)
  expect(got.map(r => r.id).sort()).toEqual(['o1', 'o2', 'o3'])
  expect(got.every(r => r.ok)).toBe(true)
})

test('one result that alone outgrows the budget goes as a truncated mark, once', async ($, on) => {
  const clock = mock.clock(on)
  let offered = false
  const w = world(on, path => {
    if (path !== '/api/mod/beat' || offered) return { ok: true }
    offered = true
    return { ok: true, ops: [{ id: 'huge', op: 'command', args: { command: 'big', args: '' } },
                             { id: 'small', op: 'command', args: { command: 'small', args: '' } }] }
  })
  on('command.run', (_, e) => ({ text: e.command === 'big' ? 'a'.repeat(3_000_000) : 'ok' }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  await $.session.start(START)
  for (let i = 0; i < 4; i++) await clock.advance(2000)

  for (const b of beatsOf(w.sent)) expect(b.size < 1_048_576).toBe(true)
  const got = resultsOf(w.sent) as (Result & { truncated?: boolean })[]
  expect(got.filter(r => r.id === 'huge').length).toBe(1)
  expect(got.find(r => r.id === 'huge')?.truncated).toBe(true)
  expect(got.find(r => r.id === 'small')?.ok).toBe(true)
})

test('liveness fields go out on a beat even while results are held back', async ($, on) => {
  const clock = mock.clock(on)
  let offered = false
  const w = world(on, path => {
    if (path !== '/api/mod/beat' || offered) return { ok: true }
    offered = true
    return { ok: true, ops: ['o1', 'o2', 'o3'].map(id => ({ id, op: 'command', args: { command: 'big', args: '' } })) }
  })
  on('command.run', () => ({ text: 'a'.repeat(400_000) }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('turn.start', (_, e) => ({ turnId: e.turnId }))
  await $.session.start(START)
  await $.turn.start({ text: 'go', turnId: 't-7' })
  for (let i = 0; i < 4; i++) await clock.advance(2000)

  for (const b of beatsOf(w.sent)) {
    expect(b.body.session_id).toBe('sess-1')
    expect(typeof b.body.busy).toBe('boolean')
    expect(Array.isArray(b.body.acks)).toBe(true)
  }
  expect(beatsOf(w.sent).pop()?.body.turn_id).toBe('t-7')
})

test('the permission check is capped over everything on its path, not only the request', async ($, on) => {
  const clock = mock.clock(on)
  world(on, () => ({ verdict: 'allow', reason: 'x' }), {
    cwd: async () => { await clock.sleep(5000); return 'C:/proj' },
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.check', () => ({ decision: 'ask' as const }))
  await $.session.start(START)

  const pending = $.tool.check({ tool: 'Bash', input: { command: 'make' } })
  await clock.advance(1600)

  expect((await pending).decision).toBe('ask')
})

test('a turn completes without waiting for the figures to be read', async ($, on) => {
  const clock = mock.clock(on)
  let slow = false
  const w = world(on, () => ({ ok: true }), {
    usage: () => {
      const got = { startedAt: 0, context: { tokens: 1, window: 2, percent: 0.5 }, rateLimits: [], cost: { usd: 1 } }
      return slow ? clock.sleep(5000).then(() => got) : got
    },
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('turn.complete', (_, e) => ({ text: e.answer }))
  await $.session.start(START)
  await clock.settle()
  slow = true

  // No clock advance: it must return while the usage read is still waiting.
  const got = await $.turn.complete({ answer: 'done', turnId: 't-1', reason: 'answer', isAborted: false, durationMs: 5 })
  expect(got.text).toBe('done')

  await clock.advance(5000)
  expect(beatsOf(w.sent).length > 0).toBe(true)
})
