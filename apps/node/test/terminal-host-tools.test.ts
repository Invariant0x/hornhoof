import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import type { NodeMessage } from '@hornhoof/protocol';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { listenIn } from '../../../test-support/ports.mjs';
import { agyProgram, agyTranscript } from '../src/providers/antigravity-terminal.js';
import { TerminalHost } from '../src/terminal/host.js';
import { Tmux } from '../src/terminal/tmux.js';
import { onClock, until, untilOnClock } from './terminal-host-helpers.js';
import { cleanups, liveTerminal } from './terminal-host-live-helpers.js';

/* How an agent's program gets Hornhoof's tools through the node. Claude Code and Codex connect to their tools on their own
   time after they start, and a program that got an error while it connected has no tools for the rest of its session.
   tmux and the program never run: the test makes the program's calls to the node's bridge, and Hornhoof is a stand-in
   that answers each call and keeps the token it came with. The host runs on the fake clock, which moves only as the test
   moves it. A program stays up between turns while someone has its terminal open, and only then connects between them. */
afterEach(async () => {
  try {
    for (const cleanup of cleanups.splice(0)) await cleanup();
  } finally {
    vi.useRealTimers();
  }
});
/* A node its owner started with MCP_TIMEOUT hands the program that limit, and its launch then names none: these tests are
   of the node's own limit, whatever the machine that runs them was started with. */
beforeEach(() => vi.stubEnv('MCP_TIMEOUT', ''));
afterEach(() => vi.unstubAllEnvs());

type Heard = { method: string; auth: string };
const servers: Server[] = [];
afterEach(() => servers.splice(0).forEach(server => server.close()));

/* busy: a busy Hornhoof, which answers that call of a program connecting only once the test lets it. */
async function hornhoof(busy: 'server/discover' | 'initialize' | 'tools/list' | null = null, refuseList = false): Promise<{ url: string; heard: Heard[]; waiting: () => number; answer: () => void }> {
  const heard: Heard[] = [];
  const waiting: (() => void)[] = [];
  let holds = busy !== null;
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', chunk => (body += chunk));
    req.on('end', () => {
      const msg = JSON.parse(body) as { id?: number; method: string };
      heard.push({ method: msg.method, auth: req.headers.authorization ?? '' });
      const answer = () => {
        res.writeHead(200, { 'content-type': 'application/json', connection: 'close' });
        if (refuseList && msg.method === 'tools/list') {
          res.end(JSON.stringify({ jsonrpc: '2.0', id: msg.id, error: { code: -32001, message: 'Tools unavailable' } }));
          return;
        }
        res.end(JSON.stringify({ jsonrpc: '2.0', id: msg.id ?? null, result: msg.method === 'tools/list' ? { tools: [{ name: 'task' }] } : {} }));
      };
      if (holds && msg.method === busy) waiting.push(answer);
      else answer();
    });
  });
  await listenIn(server);
  servers.push(server);
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, heard, waiting: () => waiting.length,
    answer: () => { holds = false; waiting.splice(0).forEach(answer => answer()); },
  };
}

type Terminal = Awaited<ReturnType<typeof liveTerminal>>;

/* A call of the program to its tools, on its way while the clock moves as far as the bridge holds it for a turn. */
function calling(c: Terminal, id: number, method: string): Promise<{ result?: unknown; error?: { code: number } }> {
  return c.carry(async () => {
    const res = await fetch(c.host['bridge'].agent('receipt').mcpUrl, { method: 'POST', headers: { 'content-type': 'application/json', connection: 'close' }, body: JSON.stringify({ jsonrpc: '2.0', id, method }) });
    return res.json() as Promise<{ result?: unknown; error?: { code: number } }>;
  });
}
const call = (c: Terminal, id: number, method: string) => c.on(calling(c, id, method));

/* Hornhoof as the node's link reaches it with no turn running: what the program sent, and its answer as /mcp's. */
function overLink() {
  const asked: { key: string; method: string }[] = [];
  const outside = async (key: string, body: string) => {
    const msg = JSON.parse(body) as { id?: number; method: string };
    asked.push({ key, method: msg.method });
    return { status: 200, body: JSON.stringify({ jsonrpc: '2.0', id: msg.id ?? null, result: msg.method === 'tools/list' ? { tools: [{ name: 'company' }] } : { overLink: msg.method } }) };
  };
  return { asked, outside };
}

/* What an MCP client sends to connect: it asks the server what it is, then lists its tools. */
const connect = async (c: Terminal) => [await call(c, 1, 'initialize'), await call(c, 2, 'tools/list')];

/* Claude Code 2.1.329 waits for an MCP server to connect as many milliseconds as MCP_TIMEOUT says, or 30 seconds, and then
   gives up on it for the rest of its session. The stand-in reads the env its launch was given and does the same, on the
   test's clock, while its calls go on real sockets; stop gives up on them earlier. */
async function connectsAsClaude(c: Terminal, stop = new AbortController()): Promise<'listed' | 'gave up'> {
  const env = readFileSync(c.launch.mock.calls.at(-1)![1].envFile!, 'utf8');
  const limit = setTimeout(() => stop.abort(), Number(/^MCP_TIMEOUT='(\d+)'$/m.exec(env)?.[1]) || 30_000);
  try {
    for (const [id, method] of [[1, 'initialize'], [2, 'tools/list']] as const) {
      const res = await fetch(c.host['bridge'].agent('receipt').mcpUrl, { method: 'POST', headers: { 'content-type': 'application/json', connection: 'close' }, body: JSON.stringify({ jsonrpc: '2.0', id, method }), signal: stop.signal });
      await res.json();
    }
    return 'listed';
  } catch {
    return 'gave up';
  } finally {
    clearTimeout(limit);
  }
}

describe("a program's connection to Hornhoof's tools", () => {
  it("gives Claude Code two minutes to connect to them, so its turn gets them from a busy Hornhoof that answers after 30 seconds", async () => {
    const up = await hornhoof('initialize');
    /* Hornhoof gives a turn far more than the 31 seconds it waits here. */
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url }, connects: true, timeoutMs: 600_000 });
    /* While its calls are on their way the clock stands still: only the test moves it. */
    const connecting = c.carry(() => connectsAsClaude(c));
    /* Hornhoof has the program's first call, and answers it 31 seconds later. */
    await until(() => up.waiting() === 1);
    for (let second = 0; second < 31; second++) await vi.advanceTimersByTimeAsync(1000);
    const beforeConnection = [...c.submitted];
    up.answer();
    expect(await c.on(connecting)).toBe('listed');
    expect(beforeConnection).toEqual([]);
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.state === 'thinking'));
    expect(c.submitted).toEqual(['HANG']);
    /* With them its turn does its work. */
    expect(await call(c, 3, 'tools/call')).toEqual({ jsonrpc: '2.0', id: 3, result: {} });
    c.finish();
    expect(await c.on(c.running)).toMatchObject({ ok: true, result: 'Done.' });
  });

  it('returns a tools failure without submitting the assignment when Claude never lists its tools', async () => {
    const c = await liveTerminal('claude', 'queued', { connects: true, timeoutMs: 1500 });
    expect(await c.on(c.running)).toMatchObject({ ok: false, failure: { kind: 'tools' } });
    expect(c.submitted).toEqual([]);
  });

  /* 07.12: after its node was replaced, a Claude Code did not list Hornhoof's tools in time; the turn failed and stood as a
     failure. Its words never went in, and the node says so, so Hornhoof sends the turn again (#2426). */
  it('says the words never went in when Claude never lists its tools (#2426)', async () => {
    const c = await liveTerminal('claude', 'queued', { connects: true, timeoutMs: 1500 });
    expect(await c.on(c.running)).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools' }, notSent: true });
    expect(c.submitted).toEqual([]);
  });

  it('holds a Codex assignment past toolsMs while Hornhoof answers initialize slowly, and says the words never went in when Codex never lists its tools (#2426)', async () => {
    const up = await hornhoof('initialize');
    const operatorFrames: unknown[] = [];
    const key = '22222222-2222-4222-8222-222222222222';
    const jobId = '33333333-3333-4333-8333-333333333333';
    const opDir = mkdtempSync(join(tmpdir(), 'hh-op-2426-'));
    cleanups.push(async () => rmSync(opDir, { recursive: true, force: true }));
    const c = await liveTerminal('codex', 'queued', {
      key,
      jobId,
      prompt: '',
      connects: true,
      host: { hornhoof: up.url, toolsMs: 500 },
      operator: { dir: opDir, send: frame => { operatorFrames.push(frame); return true; }, connected: () => true },
      operatorDelivery: { id: '11111111-1111-4111-8111-111111111111', ordinal: 1 },
    });
    const turn = c.run('HANG', jobId, { timeoutMs: 2500 });
    const urls = c.host['bridge'].agent(key);
    const stop = new AbortController();
    const connecting = fetch(urls.mcpAddress, {
      method: 'POST',
      headers: { 'content-type': 'application/json', authorization: `Bearer ${urls.secret}`, connection: 'close' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize' }),
      signal: stop.signal,
    }).catch(() => null);
    await until(() => up.waiting() === 1);
    for (let step = 0; step < 10; step++) await vi.advanceTimersByTimeAsync(100);
    expect(c.submitted).toEqual([]);
    for (let step = 0; step < 20; step++) await vi.advanceTimersByTimeAsync(100);
    expect(await c.on(turn)).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools' }, notSent: true });
    expect(c.submitted).toEqual([]);
    expect(operatorFrames.filter(f => (f as { type?: string }).type === 'program.delivery')).toEqual([]);
    expect(c.host['agent'](key).retainedAssignments ?? []).toEqual([]);
    stop.abort();
    up.answer();
    await connecting;
  });

  it('keeps the assignment when the HTTP request succeeds but listing the tools fails', async () => {
    const up = await hornhoof(null, true);
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url }, connects: true, timeoutMs: 1500 });
    expect(await call(c, 2, 'tools/list')).toMatchObject({ error: { code: -32001 } });
    await c.pass(1800);
    expect(c.submitted).toEqual([]);
    expect(await c.on(c.running)).toMatchObject({ ok: false, failure: { kind: 'tools', retryable: true } });
  });

  it.each(['initialize', 'tools/list'] as const)('ends the turn of a program that gave up on %s before Hornhoof answered as one without tools, and starts it again in its session for the next turn', async method => {
    const up = await hornhoof(method);
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url }, connects: true, watched: true });
    const kept = vi.spyOn(c.host['bridge'] as unknown as { keepTools: (key: string, body: Buffer, answer: Buffer) => void }, 'keepTools');
    const stop = new AbortController();
    const connecting = connectsAsClaude(c, stop);
    await until(() => up.waiting() === 1);
    /* Hornhoof did not answer in the time the program waits. */
    stop.abort();
    expect(await connecting).toBe('gave up');
    /* No test here has a time limit: give the bridge a bounded while to hear the connection close, and say so if it never does. */
    for (let turn = 0; turn < 1000 && !c.log.mock.calls.some(([line]) => String(line).includes('gave up')); turn++) await new Promise(resolve => setImmediate(resolve));
    expect(c.log).toHaveBeenCalledWith(`Agent receipt's program gave up on ${method} of Hornhoof's tools before Hornhoof answered: it has no tools until it starts again.`);
    /* Hornhoof's answer comes after all, to a program that no longer waits for it: it gave the program no tools. */
    up.answer();
    await until(() => kept.mock.calls.some(([, body]) => String(body).includes(method)));
    expect(c.submitted).toEqual([]);
    expect(await c.on(c.running)).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools' } });
    expect(c.launch).toHaveBeenCalledTimes(1);
    const next = c.run('NEXT', 'job-next');
    await c.until(() => c.launch.mock.calls.length === 2);
    expect(c.log).toHaveBeenCalledWith("Agent receipt (claude) could not reach Hornhoof's tools when its program connected, so the program starts again in its session.");
    await c.until(() => c.host['agent']('receipt').up);
    expect(await c.on(c.carry(() => connectsAsClaude(c)))).toBe('listed');
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.jobId === 'job-next' && m.state === 'thinking'));
    c.finish();
    expect(await c.on(next)).toMatchObject({ ok: true });
  });

  /* Claude Code 2.1.325 probes with server/discover and goes on to initialize whether the probe was answered or not (the
     fixture claude-mcp-connect.jsonl). On a node that reaches Hornhoof through a slow relay it dropped the probe some 5 s
     after it started, then connected with initialize: dropping the probe is not giving up on Hornhoof's tools. */
  it('keeps the turn of a Claude Code that dropped its server/discover probe unanswered and then connected with initialize', async () => {
    const up = await hornhoof('server/discover');
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url }, connects: true });
    const probe = new AbortController();
    const probing = c.carry(() => fetch(c.host['bridge'].agent('receipt').mcpUrl, { method: 'POST', headers: { 'content-type': 'application/json', connection: 'close' }, body: '{"jsonrpc":"2.0","id":"server-discover-probe-1","method":"server/discover"}', signal: probe.signal }).then(() => 'answered', () => 'dropped'));
    await until(() => up.waiting() === 1);
    probe.abort();
    expect(await probing).toBe('dropped');
    /* Give the bridge a bounded while to hear the probe close, and the turn a look at the program's tools meanwhile. */
    for (let turn = 0; turn < 1000 && !c.log.mock.calls.some(([line]) => String(line).includes('gave up')); turn++) await new Promise(resolve => setImmediate(resolve));
    /* Before any wait without an end: a bridge that took the dropped probe for a client giving up fails here at once. */
    expect(c.log).not.toHaveBeenCalledWith(expect.stringContaining('gave up'));
    await c.pass(1000);
    expect(await c.on(c.carry(() => connectsAsClaude(c)))).toBe('listed');
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.state === 'thinking'));
    expect(c.submitted).toEqual(['HANG']);
    expect(c.log).not.toHaveBeenCalledWith(expect.stringContaining('gave up'));
    up.answer();
    c.finish();
    expect(await c.on(c.running)).toMatchObject({ ok: true, result: 'Done.' });
    expect(c.launch).toHaveBeenCalledTimes(1);
  });

  it('keeps the turn that started a program until the program has its tools, so one that connects after its short turn still gets them', async () => {
    const up = await hornhoof();
    let over = false;
    let connecting = null as Promise<unknown[]> | null;
    const c = await liveTerminal('codex', 'queued', {
      host: { hornhoof: up.url }, connects: true,
      /* The node reads the plan's limits once the program ended its turn. On a busy machine Codex may connect to its
         tools only after that, as it did after a turn of under 6 s that had started it. */
      limits: async () => {
        if (over && !connecting) connecting = new Promise(resolve => setImmediate(resolve)).then(async () => [await calling(c, 1, 'initialize'), await calling(c, 2, 'tools/list')]);
        return null;
      },
    });
    over = true;
    c.finish();
    await c.until(() => connecting !== null);
    expect(await c.on(connecting!)).toEqual([{ jsonrpc: '2.0', id: 1, result: {} }, { jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'task' }] } }]);
    expect(up.heard).toEqual([{ method: 'initialize', auth: 'Bearer tok-turn' }, { method: 'tools/list', auth: 'Bearer tok-turn' }]);
    expect(await c.on(c.running)).toMatchObject({ ok: true, result: 'Done.' });
  });

  it('answers a program that connects again between turns with what Hornhoof said before, and still refuses its tool calls', async () => {
    const up = await hornhoof();
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url }, connects: true, watched: true });
    await connect(c);
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.state === 'thinking'));
    c.finish();
    await c.on(c.running);
    /* A program started again between turns, as a person's window or a restart does, connects with no turn open. */
    expect(await connect(c)).toEqual([{ jsonrpc: '2.0', id: 1, result: {} }, { jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'task' }] } }]);
    expect(await call(c, 3, 'tools/call')).toMatchObject({ id: 3, error: { code: -32001 } });
    expect(up.heard).toHaveLength(2);
    expect(c.log).toHaveBeenCalledWith("Hornhoof's tools refused tools/call of agent receipt: no Hornhoof turn is running.");
  });

  it('lets the first program of an agent connect between two turns once the next turn opens, rather than fail its tools for good', async () => {
    const up = await hornhoof();
    const c = await liveTerminal('codex', 'queued', { prompt: '', host: { hornhoof: up.url, toolsMs: 1000 }, connects: true, watched: true });
    /* The program connects only now, as one does whose turn was called off as it started, and the node knows no answer. */
    const late = calling(c, 1, 'initialize');
    await c.pass(50);
    expect(up.heard).toEqual([]);
    const next = c.run('NEXT', 'job-next');
    expect(await c.on(late)).toEqual({ jsonrpc: '2.0', id: 1, result: {} });
    expect(up.heard).toEqual([{ method: 'initialize', auth: 'Bearer tok-turn' }]);
    expect(await call(c, 2, 'tools/list')).toEqual({ jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'task' }] } });
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.jobId === 'job-next' && m.state === 'thinking'));
    c.finish();
    expect(await c.on(next)).toMatchObject({ ok: true });
  });

  it('starts a program that was turned away as it connected again in its session, and says so, as it has no tools until then', async () => {
    const up = await hornhoof();
    const c = await liveTerminal('codex', 'queued', { prompt: '', host: { hornhoof: up.url, toolsMs: 100 }, connects: true, watched: true });
    /* The program connects only now, long after its turn, no turn opens while it waits, and the node knows no answer. */
    expect(await call(c, 1, 'initialize')).toMatchObject({ id: 1, error: { code: -32001 } });
    expect(c.log).toHaveBeenCalledWith("Hornhoof's tools refused initialize of agent receipt: no Hornhoof turn is running.");
    expect(c.launch).toHaveBeenCalledTimes(1);
    const next = c.run('NEXT', 'job-next');
    await c.until(() => c.launch.mock.calls.length === 2);
    expect(c.log).toHaveBeenCalledWith("Agent receipt (codex) could not reach Hornhoof's tools when its program connected, so the program starts again in its session.");
    expect(await connect(c)).toEqual([{ jsonrpc: '2.0', id: 1, result: {} }, { jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'task' }] } }]);
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.jobId === 'job-next' && m.state === 'thinking'));
    c.finish();
    expect(await c.on(next)).toMatchObject({ ok: true });
    expect(up.heard).toEqual([{ method: 'initialize', auth: 'Bearer tok-turn' }, { method: 'tools/list', auth: 'Bearer tok-turn' }]);
  });

  it("asks Hornhoof over the node's link for a program that connects or calls a tool between turns, and refuses none of it", async () => {
    const up = await hornhoof();
    const link = overLink();
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url, toolsOutside: link.outside }, connects: true, watched: true });
    await connect(c);
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.state === 'thinking'));
    c.finish();
    await c.on(c.running);
    /* The turn's own calls went with its token. */
    expect(up.heard).toEqual([{ method: 'initialize', auth: 'Bearer tok-turn' }, { method: 'tools/list', auth: 'Bearer tok-turn' }]);
    /* Started again between turns, it connects and calls a tool, as Claude Code does on what a person typed. */
    expect(await connect(c)).toEqual([{ jsonrpc: '2.0', id: 1, result: { overLink: 'initialize' } }, { jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'company' }] } }]);
    expect(await call(c, 3, 'tools/call')).toEqual({ jsonrpc: '2.0', id: 3, result: { overLink: 'tools/call' } });
    expect(link.asked).toEqual([{ key: 'receipt', method: 'initialize' }, { key: 'receipt', method: 'tools/list' }, { key: 'receipt', method: 'tools/call' }]);
    expect(up.heard).toHaveLength(2);
    expect(c.log.mock.calls.filter(([line]) => String(line).startsWith("Hornhoof's tools refused"))).toEqual([]);
  });

  it("lets a tool call made as a person's words open a turn wait for that turn, and go with its token", async () => {
    const up = await hornhoof();
    const link = overLink();
    const c = await liveTerminal('claude', 'queued', { host: { hornhoof: up.url, toolsOutside: link.outside }, connects: true, watched: true });
    await connect(c);
    await c.until(() => c.sent.some(m => m.type === 'job.program' && m.state === 'thinking'));
    c.finish();
    await c.on(c.running);
    /* A person types into the agent's terminal: Claude Code says so in its hook and waits there while Hornhoof opens a turn. */
    const opening = vi.spyOn(c.host as unknown as { openingTurn: (key: string) => Promise<unknown> | null }, 'openingTurn');
    const prompt = c.hook('prompt', { prompt: 'what is on my desk' });
    await c.until(() => c.sent.some(m => m.type === 'turn.open'));
    const open = c.sent.find(m => m.type === 'turn.open') as Extract<NodeMessage, { type: 'turn.open' }>;
    /* The program goes on at once and calls a tool, before Hornhoof answered. */
    const called = calling(c, 3, 'tools/call');
    /* While the program's call is on its way the clock stands still, so the turn's wait does not run out meanwhile. */
    await until(() => opening.mock.results.some(r => r.value !== null));
    c.host.opened({ type: 'turn.opened', agentKey: 'receipt', jobId: 'job-typed', toolToken: 'tok-typed', ref: open.ref });
    expect(await c.on(called)).toEqual({ jsonrpc: '2.0', id: 3, result: {} });
    expect(up.heard.at(-1)).toEqual({ method: 'tools/call', auth: 'Bearer tok-typed' });
    expect(link.asked).toEqual([]);
    await c.on(prompt);
  });

  /* A new Kimi session connects to its tools only with its first message, and Antigravity once it takes one, so the node
     cannot tell before a turn that such a program lost them. Its turn ends as one without tools, which the server repeats
     later and does not remind, and the next turn starts it anew. */
  it.each(['initialize', 'server/discover'])('ends the turn of a program with no session yet that was turned away as it connected (%s) as one without tools, and starts it anew once', async method => {
    const up = await hornhoof();
    /* A turn with nothing to type started the program for someone who opened its terminal, and it waits for its first
       message to begin a session. */
    const c = await liveTerminal('kimi', 'queued', { host: { hornhoof: up.url }, connects: true, sessionId: null, prompt: '', watched: true });
    expect(await c.on(c.running)).toMatchObject({ ok: true, sessionId: null });
    /* It connects with no turn open, no turn opens while it waits, and the node knows no answer. */
    expect(await call(c, 1, method)).toMatchObject({ id: 1, error: { code: -32001 } });
    const turn = async (prompt: string, jobId: string) => {
      const running = c.run(prompt, jobId);
      await c.until(() => c.sent.some(m => m.type === 'job.program' && m.jobId === jobId && m.state === 'thinking'));
      c.finish();
      return await c.on(running);
    };
    expect(await turn('NEXT', 'job-next')).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools' } });
    expect(c.launch).toHaveBeenCalledTimes(1);
    expect(await turn('AGAIN', 'job-again')).toMatchObject({ ok: true });
    expect(c.launch).toHaveBeenCalledTimes(2);
    expect(c.log.mock.calls.filter(([line]) => String(line).startsWith("Hornhoof's tools refused"))).toHaveLength(1);
  });

  it("waits past 15 seconds while Antigravity 1.5.19's MCP panel shows hornhoof initializing..., then closes the panel back to the mode-hint prompt and delivers the turn", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    const up = await hornhoof('initialize');
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-mcp-1519-'));
    const workDir = join(home, 'work');
    mkdirSync(workDir, { recursive: true });
    const idleBase = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const busyBase = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const modeHint = '\x1b[90mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[39m';
    const promptScreen = (typed = '') => {
      const shown = typed === '/mcp' ? '/mcp\x1b[90m (add, remove, list)\x1b[39m' : typed || modeHint;
      return idleBase.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m ${shown}\n`);
    };
    let panel = false;
    let panelStatus = 'initializing...';
    let working = false;
    let input = '';
    let transit = 0;
    const clocked = { held: () => transit > 0 };
    const submitted: string[] = [];
    const panelEscapes: number[] = [];
    const mainId = 'agy-mcp-1519';
    const stop = new AbortController();
    let abortListeners = 0;
    const origAdd = stop.signal.addEventListener.bind(stop.signal);
    vi.spyOn(stop.signal, 'addEventListener').mockImplementation(((type: string, ...rest: [EventListenerOrEventListenerObject, (boolean | AddEventListenerOptions)?]) => {
      if (type === 'abort') abortListeners++;
      return origAdd(type, ...rest);
    }) as typeof stop.signal.addEventListener);
    const tmux = new Tmux({ env: { HOME: home } });
    vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
    vi.spyOn(tmux, 'scratch').mockReturnValue(home);
    vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(tmux, 'stop').mockResolvedValue();
    vi.spyOn(tmux, 'stopAll').mockResolvedValue();
    vi.spyOn(tmux, 'exitSnapshot').mockResolvedValue(null);
    vi.spyOn(tmux, 'launch').mockResolvedValue();
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      const raw = panel
        ? `\n\n  \x1b[1mManage MCP servers\x1b[0m\n\n  hornhoof  \x1b[90m${panelStatus}\x1b[39m\n  extra-mcp  \x1b[90mconnected (1 tool)\x1b[39m\n\n  \x1b[90mesc to close\x1b[39m`
        : working ? busyBase : promptScreen(input);
      return styled ? raw : raw.replace(/\x1b\[[0-9;]*m/g, '');
    });
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      input += text;
    });
    let connecting: Promise<void> | null = null;
    const host = new TerminalHost({
      tmux, hornhoof: up.url, send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' }, pollMs: 50,
    });
    await host.start();
    const mcpConnect = async () => {
      const mcpUrl = host['bridge'].agent('agy-mcp').mcpUrl;
      const init = await fetch(mcpUrl, { method: 'POST', headers: { 'content-type': 'application/json', connection: 'close' }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize' }) });
      await init.json();
      panelStatus = 'connected';
      await new Promise<void>(resolve => setTimeout(resolve, 1000));
      const list = await fetch(mcpUrl, { method: 'POST', headers: { 'content-type': 'application/json', connection: 'close' }, body: JSON.stringify({ jsonrpc: '2.0', id: 2, method: 'tools/list' }) });
      await list.json();
      panelStatus = 'connected (2 tools)';
    };
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...pressed) => {
      if (pressed[0] === '-l') {
        input += pressed.slice(1).join('');
        return;
      }
      for (const key of pressed) {
        if (key === 'Escape') {
          if (panel) {
            panelEscapes.push(Date.now());
            panel = false;
          }
          continue;
        }
        if (key !== 'Enter' || !input) continue;
        const line = input;
        input = '';
        if (line === '/mcp') {
          panel = true;
          connecting ??= mcpConnect();
          continue;
        }
        working = true;
        submitted.push(line);
        transit++;
        try {
          await host['hook']('agy-mcp', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: line });
          const file = agyTranscript(home, mainId)!;
          mkdirSync(dirname(file), { recursive: true });
          appendFileSync(file, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'MCP ready.' }) + '\n');
          working = false;
          await host['hook']('agy-mcp', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
        } finally {
          transit--;
        }
      }
    });
    let settled = false;
    const running = host.run({
      key: 'agy-mcp', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-mcp', prompt: 'Deliver after slow MCP init', workDir, sessionId: null, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 0, signal: stop.signal },
    });
    void running.then(() => { settled = true; }, () => { settled = true; });
    cleanups.push(async () => {
      stop.abort();
      vi.spyOn(tmux, 'alive').mockResolvedValue(false);
      up.answer();
      if (connecting) await onClock(connecting.catch(() => {}), { held: () => transit > 0 || up.waiting() > 0 });
      await onClock(running, clocked);
      await host.stop();
      vi.useRealTimers();
      rmSync(home, { recursive: true, force: true });
    });

    await untilOnClock(() => panel || settled, clocked);
    expect(panel).toBe(true);
    await until(() => up.waiting() === 1);
    for (let second = 0; second < 31; second++) await vi.advanceTimersByTimeAsync(1000);
    expect(panel).toBe(true);
    expect(panelEscapes).toEqual([]);
    expect(submitted).toEqual([]);
    expect(abortListeners).toBeLessThanOrEqual(4);

    up.answer();
    await until(() => panelStatus === 'connected');
    await onClock(connecting!);
    const result = await onClock(running, clocked);
    expect(result).toMatchObject({ ok: true, sessionId: mainId, result: 'MCP ready.' });
    expect(submitted).toEqual(['Deliver after slow MCP init']);
    expect(panelEscapes).toHaveLength(1);
  });

  it("opens Antigravity's MCP panel and delivers on a resumed session whose last reply ends in a card that Escape does not take off", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-mcp-card-'));
    const workDir = join(home, 'work');
    mkdirSync(workDir, { recursive: true });
    /* The resumed session shows its last reply, which ends in a card of its own words above the input. */
    const resumed = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19')
      .replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, '\n  \x1b[90m│\x1b[39m Tip · esc to dismiss\n');
    const mainId = 'agy-mcp-card';
    let panel = false;
    let input = '';
    let transit = 0;
    const submitted: string[] = [];
    const escapes: boolean[] = [];
    const tmux = new Tmux({ env: { HOME: home } });
    vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
    vi.spyOn(tmux, 'scratch').mockReturnValue(home);
    vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(tmux, 'stop').mockResolvedValue();
    vi.spyOn(tmux, 'stopAll').mockResolvedValue();
    vi.spyOn(tmux, 'exitSnapshot').mockResolvedValue(null);
    vi.spyOn(tmux, 'launch').mockResolvedValue();
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      const raw = panel
        ? '\n\n  \x1b[1mManage MCP servers\x1b[0m\n\n  hornhoof  \x1b[90mconnected (2 tools)\x1b[39m\n\n  \x1b[90mesc to close\x1b[39m'
        : resumed.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m${input ? ` ${input}` : ''}\n`);
      return styled ? raw : raw.replace(/\x1b\[[0-9;]*m/g, '');
    });
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      input += text;
    });
    const host = new TerminalHost({
      tmux, hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' }, pollMs: 50,
    });
    await host.start();
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...pressed) => {
      if (pressed[0] === '-l') {
        input += pressed.slice(1).join('');
        return;
      }
      for (const key of pressed) {
        if (key === 'Escape') {
          escapes.push(panel);
          panel = false;
          continue;
        }
        if (key !== 'Enter' || !input) continue;
        const line = input;
        input = '';
        if (line === '/mcp') {
          /* The panel lists Hornhoof's tools as it opens. */
          panel = true;
          host['bridge']['heardList']('agy-mcp-card', host['agent']('agy-mcp-card').startedAt);
          continue;
        }
        submitted.push(line);
        transit++;
        try {
          await host['hook']('agy-mcp-card', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: line });
          const file = agyTranscript(home, mainId)!;
          mkdirSync(dirname(file), { recursive: true });
          appendFileSync(file, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'Resumed.' }) + '\n');
          await host['hook']('agy-mcp-card', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
        } finally {
          transit--;
        }
      }
    });
    const stop = new AbortController();
    let running: Promise<unknown> | null = null;
    cleanups.push(async () => {
      stop.abort();
      vi.spyOn(tmux, 'alive').mockResolvedValue(false);
      if (running) await onClock(Promise.allSettled([running]), { held: () => transit > 0 });
      await host.stop();
      vi.useRealTimers();
      rmSync(home, { recursive: true, force: true });
    });
    running = host.run({
      key: 'agy-mcp-card', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-mcp-card', prompt: 'Deliver after the card', workDir, sessionId: mainId, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 60_000, signal: stop.signal },
    });
    const result = await onClock(running, { held: () => transit > 0 });
    expect(result).toMatchObject({ ok: true, sessionId: mainId, result: 'Resumed.' });
    expect(submitted).toEqual(['Deliver after the card']);
    /* Its Escapes at the card are three, and the one closing the panel is the last. */
    expect(escapes).toEqual([false, false, false, true]);
  });

  it("closes Antigravity's MCP panel and fails with tools when hornhoof initializing... never finishes within the turn's startup limit", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-mcp-timeout-'));
    const workDir = join(home, 'work');
    mkdirSync(workDir, { recursive: true });
    const idleBase = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    let panel = false;
    let panelState = 'initializing...';
    let input = '';
    const historyAbove = `${'Earlier message mentioning initializing...\n'.repeat(30)}\n`;
    const tmux = new Tmux({ env: { HOME: home } });
    vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
    vi.spyOn(tmux, 'scratch').mockReturnValue(home);
    vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(tmux, 'stop').mockResolvedValue();
    vi.spyOn(tmux, 'stopAll').mockResolvedValue();
    vi.spyOn(tmux, 'exitSnapshot').mockResolvedValue(null);
    vi.spyOn(tmux, 'launch').mockResolvedValue();
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      const raw = panel
        ? `${historyAbove}\n\n  \x1b[1mManage MCP servers\x1b[0m\n\n  hornhoof  \x1b[2m${panelState}\x1b[22m\n\n  \x1b[90mesc to close\x1b[39m`
        : idleBase.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m${input ? ` ${input}` : ''}\n`);
      return styled ? raw : raw.replace(/\x1b\[[0-9;]*m/g, '');
    });
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...pressed) => {
      if (pressed[0] === '-l') {
        input += pressed.slice(1).join('');
        return;
      }
      for (const key of pressed) {
        if (key === 'Escape') panel = false;
        if (key === 'Enter' && input === '/mcp') {
          input = '';
          panel = true;
        }
      }
    });
    const host = new TerminalHost({
      tmux, hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' }, pollMs: 50,
    });
    await host.start();
    const stop = new AbortController();
    const inFlight: Promise<unknown>[] = [];
    cleanups.push(async () => {
      stop.abort();
      vi.spyOn(tmux, 'alive').mockResolvedValue(false);
      if (inFlight.length) await onClock(Promise.allSettled(inFlight));
      await host.stop();
      vi.useRealTimers();
      rmSync(home, { recursive: true, force: true });
    });
    const running = host.run({
      key: 'agy-mcp-stuck', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-stuck', prompt: 'Should not submit', workDir, sessionId: null, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 25_000, signal: stop.signal },
    });
    inFlight.push(running);
    await untilOnClock(() => panel);
    for (let second = 0; second < 20; second++) await vi.advanceTimersByTimeAsync(1000);
    expect(panel).toBe(true);
    const result = await onClock(running);
    expect(result).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools', text: expect.stringContaining('25 s') }, notSent: true });
    expect(panel).toBe(false);

    /* Stale chat history mentioning initializing above a failed MCP panel does not extend the 15 s list budget to 120 s. */
    panelState = 'disconnected';
    const failedPanel = host.run({
      key: 'agy-mcp-disconnected', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-disconnected', prompt: 'Should fail in 15 s', workDir, sessionId: null, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 0, signal: stop.signal },
    });
    inFlight.push(failedPanel);
    await untilOnClock(() => panel);
    for (let second = 0; second < 16; second++) await vi.advanceTimersByTimeAsync(1000);
    expect(await onClock(failedPanel)).toMatchObject({ ok: false, error: 'agent_failed', failure: { kind: 'tools', text: expect.stringContaining('15 s') } });
  });

  it("waits out typing quiet on an empty prompt before dismissing a startup banner and opening Antigravity's MCP panel", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-mcp-typing-'));
    const workDir = join(home, 'work');
    mkdirSync(workDir, { recursive: true });
    const idleBase = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const modeHint = '\x1b[90mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[39m';
    const withBanner = (base: string, showBanner: boolean) =>
      showBanner
        ? base.replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, '\n  \x1b[90m│\x1b[39m \x1b[1mIntroducing Gemini 4 Neon\x1b[0m\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m\n')
        : base;
    let bannerUp = true;
    let panel = false;
    let input = '';
    let transit = 0;
    const submitted: string[] = [];
    const escapes: { panel: boolean; at: number }[] = [];
    const mainId = 'agy-mcp-typing';
    const stop = new AbortController();
    const tmux = new Tmux({ env: { HOME: home } });
    vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
    vi.spyOn(tmux, 'scratch').mockReturnValue(home);
    vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(tmux, 'stop').mockResolvedValue();
    vi.spyOn(tmux, 'stopAll').mockResolvedValue();
    vi.spyOn(tmux, 'exitSnapshot').mockResolvedValue(null);
    vi.spyOn(tmux, 'launch').mockResolvedValue();
    let onScreen = () => {};
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      onScreen();
      const shown = input === '/mcp' ? '/mcp\x1b[90m (add, remove, list)\x1b[39m' : input || modeHint;
      const raw = panel
        ? '\n\n  \x1b[1mManage MCP servers\x1b[0m\n\n  hornhoof  \x1b[90mconnected (2 tools)\x1b[39m\n\n  \x1b[90mesc to close\x1b[39m'
        : withBanner(idleBase, bannerUp).replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m ${shown}\n`);
      return styled ? raw : raw.replace(/\x1b\[[0-9;]*m/g, '');
    });
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      input += text;
    });
    const host = new TerminalHost({
      tmux, hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' }, pollMs: 50,
    });
    await host.start();
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...pressed) => {
      if (pressed[0] === '-l') {
        input += pressed.slice(1).join('');
        return;
      }
      for (const key of pressed) {
        if (key === 'Escape') {
          escapes.push({ panel, at: Date.now() });
          if (panel) panel = false;
          else bannerUp = false;
          continue;
        }
        if (key !== 'Enter' || !input) continue;
        const line = input;
        input = '';
        if (line === '/mcp') {
          panel = true;
          host['bridge']['heardList']('agy-mcp-typing', host['agent']('agy-mcp-typing').startedAt);
          continue;
        }
        submitted.push(line);
        transit++;
        try {
          await host['hook']('agy-mcp-typing', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: line });
          const file = agyTranscript(home, mainId)!;
          mkdirSync(dirname(file), { recursive: true });
          appendFileSync(file, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: submitted.length, status: 'DONE', content: 'Banner waited out.' }) + '\n');
          await host['hook']('agy-mcp-typing', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
        } finally {
          transit--;
        }
      }
    });
    let running: Promise<unknown> | null = null;
    cleanups.push(async () => {
      stop.abort();
      vi.spyOn(tmux, 'alive').mockResolvedValue(false);
      if (running) await onClock(Promise.allSettled([running]), { held: () => transit > 0 });
      await host.stop();
      vi.useRealTimers();
      rmSync(home, { recursive: true, force: true });
    });
    /* A person typed and cleared their character right before launch, and also on a live pane before /mcp listed tools. */
    const typedAt = Date.now();
    const agent = host['agent']('agy-mcp-typing');
    agent.typedAt = typedAt;
    running = host.run({
      key: 'agy-mcp-typing', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-typing-1', prompt: 'Deliver after quiet', workDir, sessionId: null, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 60_000, signal: stop.signal },
    });
    for (let second = 0; second < 14; second++) await vi.advanceTimersByTimeAsync(1000);
    expect(escapes).toEqual([]);
    expect(panel).toBe(false);
    const first = await onClock(running, { held: () => transit > 0 });
    expect(first).toMatchObject({ ok: true, sessionId: mainId, result: 'Banner waited out.' });
    expect(escapes[0]!.panel).toBe(false);
    expect(escapes[0]!.at - typedAt).toBeGreaterThanOrEqual(15_000);
    expect(submitted).toEqual(['Deliver after quiet']);

    /* Live session (goesOn === true) with an unprosed card and recent keystroke in dismissAgyBanners when toolsMs === typingQuietMs. */
    bannerUp = true;
    escapes.length = 0;
    host['bridge']['listedAt'].delete('agy-mcp-typing');
    const liveTypedAt = Date.now() + 20;
    let bumped = false;
    onScreen = () => {
      if (bumped) return;
      bumped = true;
      agent.typedAt = liveTypedAt;
    };
    const second = host.run({
      key: 'agy-mcp-typing', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'job-agy-typing-2', prompt: 'Deliver on live pane', workDir, sessionId: mainId, model: null, secret: null, instructions: null, tools: { url: 'http://x/mcp', token: 'tok-agy' }, timeoutMs: 60_000, signal: stop.signal },
    });
    running = second;
    expect(await onClock(second, { held: () => transit > 0 })).toMatchObject({ ok: true, sessionId: mainId, result: 'Banner waited out.' });
    expect(escapes[0]!.at - liveTypedAt).toBeGreaterThanOrEqual(15_000);
    expect(submitted).toEqual(['Deliver after quiet', 'Deliver on live pane']);
  });
});
