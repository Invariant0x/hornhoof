import { randomUUID } from 'node:crypto';
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { AgentEvent, NodeMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TerminalHost } from '../src/terminal/host.js';
import { agyProgram, agyTranscript } from '../src/providers/antigravity-terminal.js';
import { claudeProgram } from '../src/providers/claude-terminal.js';
import { TurnWords } from '../src/terminal/program-restart.js';
import { agySteps, LineTail } from '../src/terminal/transcripts.js';
import { Tmux } from '../src/terminal/tmux.js';
import { ownFs, type AgentFs } from '../src/agent-fs.js';

const realSetTimeout = setTimeout;
const realMoment = () => new Promise<void>(resolve => { realSetTimeout(resolve, 1); });
/* Moves the fake clock until the work ends, at most limitTicks ticks of 50 ms. The code under test also waits on real file
   reads, which land in real time and later on a loaded machine, so every tick leaves a real moment for them: before
   bec48c75c the helpers moved the clock 60 to 200 ticks with no real moment, and on a loaded runner the reads landed after
   the last tick, leaving the work waiting for a timer that no one moved any more. An Antigravity turn has no deadline of its
   own and these tests have no time limit, so the tick bound ends the wait for work that never settles: the test then fails
   by name instead of holding the run for ever. The bound counts ticks, not real time, so a slow machine makes the loop
   take longer but never fails it. */
async function untilSettled<T>(work: Promise<T>, limitTicks = 1200): Promise<T> {
  let settled = false;
  const mark = () => { settled = true; };
  work.then(mark, mark);
  for (let tick = 0; tick < limitTicks && !settled; tick++) {
    await vi.advanceTimersByTimeAsync(50);
    await realMoment();
  }
  expect(settled, `the work did not settle within ${limitTicks} ticks of the fake clock`).toBe(true);
  return work;
}

const folders: string[] = [];
const stops: (() => Promise<void>)[] = [];
const realTmux: { mock: { calls: unknown[][] } }[] = [];

/* A Tmux that starts no process: every real tmux command goes through run, which here rejects, and afterEach checks that
   nothing called it. A real tmux command answers in real time, later on a loaded machine, while these tests move only the
   fake clock (#2054). */
function standInTmux(home: string): Tmux {
  const tmux = new Tmux({ env: { HOME: home }, recordingsDir: join(home, 'recordings') });
  realTmux.push(vi.spyOn(tmux, 'run').mockRejectedValue(new Error('A real tmux command must not run in these tests.')));
  vi.spyOn(tmux, 'scratch').mockReturnValue(home);
  vi.spyOn(tmux, 'alive').mockResolvedValue(false);
  vi.spyOn(tmux, 'screen').mockResolvedValue('');
  vi.spyOn(tmux, 'programCursor').mockResolvedValue(null);
  vi.spyOn(tmux, 'exitSnapshot').mockResolvedValue(null);
  vi.spyOn(tmux, 'stop').mockResolvedValue();
  vi.spyOn(tmux, 'stopAll').mockResolvedValue();
  return tmux;
}

function fixture(withOperator = false) {
  const home = mkdtempSync(join(tmpdir(), 'hh-agy-signals-'));
  folders.push(home);
  const sent: NodeMessage[] = [];
  const events: AgentEvent[] = [];
  const tmux = new Tmux({ env: { HOME: home } });
  vi.spyOn(tmux, 'stopAll').mockResolvedValue();
  vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
  const host = new TerminalHost({ tmux, hornhoof: 'http://127.0.0.1:9', send: m => sent.push(m), secrets: () => [], env: { VITEST_MAX_WORKERS: '2' }, pollMs: 100, lookMs: 100, reportMs: 1000, ...(withOperator ? { operator: { dir: join(home, 'operator'), connected: () => true, send: () => true } } : {}) });
  stops.push(() => host.stop());
  const agent = host['agent']('agy');
  Object.assign(agent, { home, workDir: home, program: agyProgram, sessionId: 'session', busy: true, took: true, agyRead: agySteps() });
  agent.turn = { jobId: 'job', typed: false, seq: 0, words: new TurnWords(), onEvent: e => events.push(e) };
  agent.ends.started();
  const file = agyTranscript(home, 'session')!;
  mkdirSync(join(file, '..'), { recursive: true });
  writeFileSync(file, '');
  agent.tail = new LineTail(file);
  return { host, agent, tmux, sent, events };
}
afterEach(async () => {
  const runs = realTmux.splice(0);
  try {
    for (const cleanup of stops.splice(0)) await cleanup();
    for (const run of runs) expect(run, 'a real tmux command ran').not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
    vi.restoreAllMocks();
    for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
  }
});

/* An Antigravity pane whose screen can end in a card above its input, as its startup cards and the words of a reply do. Escape
   takes a card off, unless pane.sticky says its words are the reply's own, which stay. A turn ends as it is delivered, and
   the screen it leaves is the one of a finished reply. onScreen runs as each screen is read. */
function cardPane(opts: { typingQuietMs?: number } = {}) {
  vi.useFakeTimers();
  const home = mkdtempSync(join(tmpdir(), 'hh-agy-card-'));
  folders.push(home);
  const workDir = join(home, 'work');
  mkdirSync(workDir);
  const agentKey = randomUUID();
  const mainId = 'session-card';
  const [idleBase, busyBase, doneBase] = ['screen-idle', 'screen-busy', 'screen-done'].map(name => readFileSync(new URL(`./fixtures/agy-tui/${name}.ansi`, import.meta.url), 'utf8').replace('1.4.12', '1.5.19'));
  const tmux = standInTmux(home);
  const host = new TerminalHost({
    tmux, hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' },
    pollMs: 50, lookMs: 50, readyMs: 5000, toolsMs: 2000, typingQuietMs: opts.typingQuietMs ?? 500,
  });
  stops.push(() => host.stop());
  const pane = {
    card: '', sticky: false, typed: '', working: false, completed: false, alive: false, onScreen: () => {},
    escapes: [] as { card: string; at: number }[], pastedOver: [] as string[], submitted: [] as string[],
  };
  const transcript = agyTranscript(home, mainId)!;
  mkdirSync(join(transcript, '..'), { recursive: true });
  writeFileSync(transcript, '');
  vi.spyOn(tmux, 'alive').mockImplementation(async () => pane.alive);
  vi.spyOn(tmux, 'launch').mockImplementation(async () => {
    Object.assign(pane, { alive: true, completed: false });
  });
  vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
    pane.onScreen();
    const shown = pane.working ? busyBase : pane.completed ? doneBase : idleBase;
    const rows = pane.card ? pane.card.split('\n').map(row => `\n  \x1b[90m│\x1b[39m ${row}`).join('') + '\n' : '';
    const full = pane.working ? shown : shown.replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, rows).replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m${pane.typed ? ` ${pane.typed}` : ''}\n`);
    return styled ? full : full.replace(/\x1b\[[0-9;]*m/g, '');
  });
  vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
    pane.pastedOver.push(pane.card);
    pane.typed += text;
  });
  vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...keys) => {
    for (const key of keys) {
      if (key === 'Escape') {
        pane.escapes.push({ card: pane.card, at: Date.now() });
        if (!pane.sticky && !pane.typed && !pane.working) pane.card = '';
      }
      if (key !== 'Enter' || !pane.typed) continue;
      const prompt = pane.typed;
      pane.typed = '';
      pane.working = true;
      pane.submitted.push(prompt);
      await host['hook'](agentKey, 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: prompt });
      appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: pane.submitted.length, status: 'DONE', content: `Turn ${pane.submitted.length} complete.` }) + '\n');
      pane.working = false;
      pane.completed = true;
      await host['hook'](agentKey, 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    }
  });
  const turn = (prompt: string, sessionId: string | null, limitTicks?: number) => untilSettled(host.run({
    key: agentKey, program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
    input: { jobId: randomUUID(), prompt, workDir, sessionId, model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000 },
  }), limitTicks);
  return { host, agentKey, mainId, pane, turn };
}

describe('the fake clock of these tests', () => {
  it('keeps moving while work waits on real time and then on the fake clock, as a turn reading a transcript does', async () => {
    vi.useFakeTimers();
    const work = (async () => {
      await new Promise<void>(resolve => { realSetTimeout(resolve, 150); });
      await new Promise<void>(resolve => { setTimeout(resolve, 1000); });
      return 'done';
    })();
    expect(await untilSettled(work)).toBe('done');
  });

  it('fails by name when the work never settles, as a turn whose end never comes, instead of waiting for ever', async () => {
    vi.useFakeTimers();
    const never = new Promise<never>(() => {});
    const start = Date.now();
    await expect(untilSettled(never, 5)).rejects.toThrow('the work did not settle within 5 ticks of the fake clock');
    expect(Date.now() - start).toBe(250);
  });
});

describe('Antigravity execution boundaries', () => {
  it('keeps an execution Stop open while the conversation is not fully idle', async () => {
    const c = fixture();
    vi.useFakeTimers();
    c.host['agyNews'](c.agent, { type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'Using dev-security-review.' });
    await c.host['hook']('agy', 'stop', { fullyIdle: false, terminationReason: 'NO_TOOL_CALL', error: '' });
    await vi.advanceTimersByTimeAsync(4000);
    expect(c.agent.busy).toBe(true);
    expect(c.agent.turn!.ending).toBeUndefined();
    c.host['agyNews'](c.agent, { type: 'PLANNER_RESPONSE', step_index: 2, status: 'DONE', tool_calls: [{ name: 'view_file', args: { path: 'file.ts' } }] });
    expect(c.agent.calls.size).toBe(1);
    c.host['agyNews'](c.agent, { type: 'GENERIC', step_index: 3, status: 'DONE', content: 'file contents' });
    c.host['agyNews'](c.agent, { type: 'PLANNER_RESPONSE', step_index: 4, status: 'DONE', content: 'Review complete.' });
    await c.host['hook']('agy', 'stop', { fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    await vi.advanceTimersByTimeAsync(100);
    expect(c.agent.turn!.ending).toEqual({ status: 'done', message: 'Review complete.' });
    expect(c.events.filter(e => e.kind === 'text')).toEqual([{ kind: 'text', text: 'Using dev-security-review.' }, { kind: 'text', text: 'Review complete.' }]);
  });

  it('reports activity beyond 120 seconds and delivers the waiting prompt once agy is ready', async () => {
    const c = fixture();
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    const idle = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8');
    vi.useFakeTimers();
    c.agent.took = false;
    let ready = false;
    let ended = false;
    const delivered: string[] = [];
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.tmux, 'screen').mockImplementation(async () => ready ? idle : busy);
    vi.spyOn(c.tmux, 'programCursor').mockResolvedValue(null);
    vi.spyOn(c.tmux, 'paste').mockImplementation(async (_name, text) => { delivered.push(text); });
    vi.spyOn(c.tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (ready && delivered.length && keys.includes('Enter')) await c.host['hook']('agy', 'invocation', { invocationNum: 0, lastUserInput: 'Please submit the review.' });
    });
    const job = { key: 'agy', program: agyProgram, bin: 'agy', home: c.agent.home, signedOut: /signed out/, input: { jobId: 'job', prompt: 'Please submit the review.', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 120_000 } };
    const sending = c.host['typePrompt'](c.agent, job, job.input.prompt).then(result => { ended = true; return result; });
    await vi.advanceTimersByTimeAsync(121_000);
    expect(ended).toBe(false);
    expect(delivered).toEqual([]);
    const reports = c.sent.filter(m => m.type === 'job.program');
    expect(reports.at(-1)).toMatchObject({ jobId: 'job', state: 'thinking' });
    ready = true;
    await vi.advanceTimersByTimeAsync(5000);
    expect(await sending).toBeNull();
    expect(delivered).toEqual(['Please submit the review.']);
    expect(c.agent.took).toBe(true);
  });


  it('keeps an already queued prompt alive beyond the receipt timeout without another Enter', async () => {
    const c = fixture();
    vi.useFakeTimers();
    c.agent.took = false;
    c.agent.typing = 'Queued review reminder';
    c.agent.turn!.observed = c.host['observeProgram'](c.agent, 'job');
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(busy);
    const keys = vi.spyOn(c.tmux, 'keys').mockResolvedValue();
    const job = { key: 'agy', program: agyProgram, bin: 'agy', home: c.agent.home, signedOut: /signed out/, input: { jobId: 'job', prompt: 'Queued review reminder', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 120_000 } };
    let ended = false;
    const sending = c.host['waitAgyReceipt'](c.agent, job, job.input.prompt).then(result => { ended = true; return result; });
    await vi.advanceTimersByTimeAsync(130_000);
    expect(ended).toBe(false);
    expect(keys).not.toHaveBeenCalled();
    expect(c.sent.filter(m => m.type === 'job.program').at(-1)).toMatchObject({ state: 'thinking', jobId: 'job' });
    c.agent.took = true;
    await vi.advanceTimersByTimeAsync(100);
    expect(await sending).toBeNull();
  });


  it('keeps the next job waiting past its timeout while the previous agy turn is active', async () => {
    const c = fixture();
    vi.useFakeTimers();
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(busy);
    const job = { key: 'agy', program: agyProgram, bin: 'agy', home: c.agent.home, signedOut: /signed out/, input: { jobId: 'next-job', prompt: 'Next review', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 120_000 } };
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    let waiting = true;
    const wait = c.host['waitForTurn'](c.agent, job).then(() => { waiting = false; });
    await vi.advanceTimersByTimeAsync(130_000);
    expect(waiting).toBe(true);
    expect(c.agent.turn!.jobId).toBe('job');
    expect(c.sent.filter(m => m.type === 'job.program').at(-1)).toMatchObject({ jobId: 'next-job', state: 'thinking' });
    c.agent.busy = false;
    await vi.advanceTimersByTimeAsync(100);
    await wait;
    expect(waiting).toBe(false);
  });

  it('uses the same waiting delivery with the program operator enabled', async () => {
    const c = fixture();
    vi.useFakeTimers();
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    const stop = new AbortController();
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(busy);
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.host as unknown as { operatorEnabled: () => boolean }, 'operatorEnabled').mockReturnValue(true);
    const paste = vi.spyOn(c.tmux, 'paste').mockResolvedValue();
    const job = { key: 'agy', program: agyProgram, bin: 'agy', home: c.agent.home, signedOut: /signed out/, operatorDelivery: { id: '197503fd-4dc9-40ab-a124-713813d9d865', ordinal: 1 }, input: { jobId: 'job', prompt: 'Next review', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 120_000, signal: stop.signal } };
    const sending = c.host['typePrompt'](c.agent, job, job.input.prompt);
    await vi.advanceTimersByTimeAsync(130_000);
    expect(paste).not.toHaveBeenCalled();
    expect(c.sent.filter(m => m.type === 'job.program').at(-1)).toMatchObject({ jobId: 'job', state: 'thinking' });
    stop.abort();
    await vi.advanceTimersByTimeAsync(100);
    expect(await sending).toMatchObject({ ok: false, error: 'cancelled' });
  });


  it('waits for the final transcript after a non-idle execution and a later idle Stop', async () => {
    const c = fixture();
    vi.useFakeTimers();
    c.host['agyNews'](c.agent, { type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'Using dev-security-review.' });
    await c.host['hook']('agy', 'stop', { fullyIdle: false });
    await c.host['hook']('agy', 'stop', { fullyIdle: true });
    await vi.advanceTimersByTimeAsync(100);
    expect(c.agent.turn!.ending).toBeUndefined();
    c.host['agyNews'](c.agent, { type: 'PLANNER_RESPONSE', step_index: 2, status: 'DONE', content: 'Review complete.' });
    await vi.advanceTimersByTimeAsync(100);
    expect(c.agent.turn!.ending).toEqual({ status: 'done', message: 'Review complete.' });
  });


  it('waits in the input lane and rechecks readiness before pasting', async () => {
    const c = fixture(true);
    vi.useFakeTimers();
    c.agent.took = false;
    let screen = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8');
    vi.spyOn(c.tmux, 'screen').mockImplementation(async () => screen);
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    const paste = vi.spyOn(c.tmux, 'paste').mockResolvedValue();
    vi.spyOn(c.tmux, 'keys').mockResolvedValue();
    let release!: () => void;
    const lane = c.host['operator']!.serial('agy', () => new Promise<void>(resolve => { release = resolve; }));
    await vi.advanceTimersByTimeAsync(1);
    const stop = new AbortController();
    const job = { key: 'agy', program: agyProgram, bin: 'agy', home: c.agent.home, signedOut: /signed out/, input: { jobId: 'job', prompt: 'Review reminder', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 120_000, signal: stop.signal } };
    const sending = c.host['typePrompt'](c.agent, job, job.input.prompt);
    await vi.advanceTimersByTimeAsync(1000);
    expect(paste).not.toHaveBeenCalled();
    screen = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    release();
    await lane;
    await vi.advanceTimersByTimeAsync(1000);
    expect(paste).not.toHaveBeenCalled();
    stop.abort();
    await vi.advanceTimersByTimeAsync(100);
    expect(await sending).toMatchObject({ ok: false, error: 'cancelled' });
  });


  it('does not submit a canceled prompt when the retry screen arrives late', async () => {
    const c = fixture();
    c.agent.took = false;
    let show!: (screen: string) => void;
    vi.spyOn(c.tmux, 'screen').mockImplementation(() => new Promise<string>(resolve => { show = resolve; }));
    const keys = vi.spyOn(c.tmux, 'keys').mockResolvedValue();
    const stop = new AbortController();
    const retry = c.host['retryAgyEnter'](c.agent, 'Reminder', stop.signal);
    stop.abort();
    show('────\n> Reminder\n────\n? for shortcuts');
    await retry;
    expect(keys).not.toHaveBeenCalled();
  });


  it('retries Enter only for the same prompt at an idle input', async () => {
    const c = fixture();
    c.agent.took = false;
    const screen = vi.spyOn(c.tmux, 'screen').mockResolvedValue('────\n> Reminder\n────\n? for shortcuts');
    const keys = vi.spyOn(c.tmux, 'keys').mockResolvedValue();
    await c.host['retryAgyEnter'](c.agent, 'Reminder');
    expect(keys.mock.calls).toEqual([['a-agy', 'Enter']]);
    screen.mockResolvedValue("────\n> A person's draft\n────\n? for shortcuts");
    await c.host['retryAgyEnter'](c.agent, 'Reminder');
    expect(keys.mock.calls).toEqual([['a-agy', 'Enter']]);
  });

  it.each(['deadline', 'cancelled', 'ended'])("preserves the other programs' waiting rule: %s", async reason => {
    const c = fixture();
    c.agent.program = claudeProgram;
    vi.useFakeTimers();
    const stop = new AbortController();
    const job = { key: 'agy', program: claudeProgram, bin: 'claude', home: c.agent.home, signedOut: /signed out/, input: { jobId: 'next-job', prompt: 'Next review', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 300, signal: stop.signal } };
    let ended = false;
    const waiting = c.host['waitForTurn'](c.agent, job).then(() => { ended = true; });
    await vi.advanceTimersByTimeAsync(100);
    expect(ended).toBe(false);
    if (reason === 'cancelled') stop.abort();
    if (reason === 'ended') c.agent.busy = false;
    await vi.advanceTimersByTimeAsync(300);
    await waiting;
    expect(ended).toBe(true);
    expect(c.agent.turn!.jobId).toBe('job');
  });
});

describe('Antigravity subagent conversations', () => {
  function subagentHost(options: { fs?: AgentFs; onStop?: () => Promise<void> } = {}) {
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-subagent-'));
    folders.push(home);
    const workDir = join(home, 'work');
    mkdirSync(workDir);
    const remembered: string[] = [];
    const launches: string[][] = [];
    const idle = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8');
    const tmux = standInTmux(home);
    const host = new TerminalHost({
      tmux, ...(options.fs ? { fs: options.fs } : {}), hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' },
      remember: sessionId => { remembered.push(sessionId); }, pollMs: 50, lookMs: 50, readyMs: 1000, toolsMs: 1000,
    });
    stops.push(() => host.stop());
    vi.useFakeTimers();
    let alive = false;
    let promptText = '';
    vi.spyOn(tmux, 'launch').mockImplementation(async (_name, opts) => {
      launches.push(opts.command);
      alive = true;
    });
    vi.spyOn(tmux, 'alive').mockImplementation(async () => alive);
    vi.spyOn(tmux, 'stop').mockImplementation(async () => {
      await options.onStop?.();
      alive = false;
    });
    vi.spyOn(tmux, 'screen').mockResolvedValue(idle);
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => { promptText = text; });
    const job = (jobId: string, prompt: string, sessionId: string | null) => ({
      key: 'designer', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId, prompt, workDir, sessionId, model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000 },
    });
    return { home, tmux, host, remembered, launches, job, setAlive: (next: boolean) => { alive = next; }, prompt: () => promptText };
  }

  it('keeps the main session and open turn when a subagent runs, and resumes the main session on the next turn', async () => {
    const s = subagentHost();
    vi.spyOn(s.tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (!keys.includes('Enter')) return;
      const agent = s.host['agent']('designer');
      const mainId = 'main-conversation-1';
      await s.host['hook']('designer', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: s.prompt() });
      const transcript = agyTranscript(s.home, mainId)!;
      mkdirSync(join(transcript, '..'), { recursive: true });
      if (s.prompt().includes('first turn')) {
        appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', tool_calls: [{ name: 'invoke_subagent', args: { TypeName: 'image-generator' } }] }) + '\n');
        await s.host['hook']('designer', 'invocation', { conversationId: 'subagent-conversation-1', invocationNum: 0, lastUserInput: 'Generate a banner' });
        await s.host['hook']('designer', 'invocation', { conversationId: 'subagent-conversation-1', invocationNum: 1, lastUserInput: 'Generate a banner' });
        await s.host['hook']('designer', 'stop', { conversationId: 'subagent-conversation-1', fullyIdle: false, terminationReason: 'NO_TOOL_CALL', error: '' });
        await s.host['hook']('designer', 'stop', { conversationId: 'subagent-conversation-1', fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
        await s.host['hook']('designer', 'stop', { conversationId: 'subagent-conversation-2', fullyIdle: true, terminationReason: 'ERROR', error: 'image failed' });
        expect(agent.sessionId).toBe(mainId);
        expect(agent.turn!.ending).toBeUndefined();
        expect([...agent.cleared]).toEqual([]);
        expect([...agent.left]).toEqual([]);
        await s.host['hook']('designer', 'invocation', { conversationId: mainId, invocationNum: 1, lastUserInput: s.prompt() });
        appendFileSync(transcript, JSON.stringify({ type: 'GENERIC', step_index: 2, status: 'DONE', content: 'banner.png' }) + '\n');
        appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 3, status: 'DONE', content: 'Banner ready.' }) + '\n');
        await s.host['hook']('designer', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
      } else {
        appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 4, status: 'DONE', content: 'Resumed with tools.' }) + '\n');
        await s.host['hook']('designer', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
      }
    });

    const res1 = await untilSettled(s.host.run(s.job('job-1', 'Run first turn with subagent', null)));
    expect(res1).toMatchObject({ ok: true, sessionId: 'main-conversation-1', result: 'Banner ready.' });
    expect(s.remembered).not.toContain('subagent-conversation-1');
    expect(s.launches[0]).not.toContain('--conversation');

    /* Simulate program exit so the next turn must relaunch Antigravity with the saved session id. */
    s.setAlive(false);
    const res2 = await untilSettled(s.host.run(s.job('job-2', 'Run second turn after restart', res1.sessionId)));
    expect(s.launches[1]).toEqual(expect.arrayContaining(['--conversation', 'main-conversation-1']));
    expect(res2).toMatchObject({ ok: true, sessionId: 'main-conversation-1', result: 'Resumed with tools.' });
  });

  /* In run 727 this file's subagent test hung for 35 minutes on a loaded runner: setup and the idle stop outlasted the
     helper's 200 ticks, and the turn then waited on a fake timer nobody moved (#2054). Here both wait 11 s of the fake clock,
     longer than those 200 ticks of 50 ms, and the turns still end. */
  it('finishes starting and resuming on the fake clock when setup and the idle stop each wait past 10 seconds, as on a loaded machine', async () => {
    const onFakeClock = (ms: number) => new Promise<void>(resolve => { setTimeout(resolve, ms); });
    let setupWaited = false;
    let stopWaited = false;
    let stopBegan!: () => void;
    const stopping = new Promise<void>(resolve => { stopBegan = resolve; });
    const slowFs: AgentFs = {
      ...ownFs,
      async mkdir(dir: string) {
        if (!setupWaited) {
          setupWaited = true;
          await onFakeClock(11_000);
        }
        return ownFs.mkdir(dir);
      },
    };
    const s = subagentHost({
      fs: slowFs,
      async onStop() {
        if (stopWaited) return;
        stopWaited = true;
        stopBegan();
        await onFakeClock(11_000);
      },
    });
    vi.spyOn(s.tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (!keys.includes('Enter')) return;
      const mainId = 'main-conversation-load';
      await s.host['hook']('designer', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: s.prompt() });
      const transcript = agyTranscript(s.home, mainId)!;
      mkdirSync(join(transcript, '..'), { recursive: true });
      const step = s.prompt().includes('first') ? { step_index: 1, content: 'First loaded turn ready.' } : { step_index: 2, content: 'Second loaded turn ready.' };
      appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', status: 'DONE', ...step }) + '\n');
      await s.host['hook']('designer', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    });

    const res1 = await untilSettled(s.host.run(s.job('job-load-1', 'Run first turn under load', null)));
    expect(res1).toMatchObject({ ok: true, sessionId: 'main-conversation-load', result: 'First loaded turn ready.' });
    expect(setupWaited).toBe(true);
    await untilSettled(stopping);

    const res2 = await untilSettled(s.host.run(s.job('job-load-2', 'Run second turn under load', res1.sessionId)));
    expect(s.launches[1]).toEqual(expect.arrayContaining(['--conversation', 'main-conversation-load']));
    expect(res2).toMatchObject({ ok: true, sessionId: 'main-conversation-load', result: 'Second loaded turn ready.' });
  });

  it('keeps a resumed main session and transcript intact when a subagent fires hooks', async () => {
    const c = fixture();
    vi.useFakeTimers();
    const file = agyTranscript(c.agent.home, 'session')!;
    await c.host['hook']('agy', 'invocation', { conversationId: 'child-subagent', invocationNum: 0, lastUserInput: 'Draw mockup' });
    await c.host['hook']('agy', 'invocation', { conversationId: 'child-subagent', invocationNum: 1, lastUserInput: 'Draw mockup' });
    await c.host['hook']('agy', 'stop', { conversationId: 'child-subagent', fullyIdle: false, error: '' });
    await c.host['hook']('agy', 'stop', { conversationId: 'child-subagent', fullyIdle: true, error: '' });
    await c.host['hook']('agy', 'stop', { session_id: 'child-subagent', fullyIdle: true, error: 'boom' });
    await vi.advanceTimersByTimeAsync(4000);
    expect(c.agent.sessionId).toBe('session');
    expect([...c.agent.cleared]).toEqual([]);
    expect([...c.agent.left]).toEqual([]);
    expect(c.agent.turn!.ending).toBeUndefined();
    appendFileSync(file, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'Main done.' }) + '\n');
    await c.host['hook']('agy', 'stop', { conversationId: 'session', fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    await vi.advanceTimersByTimeAsync(200);
    expect(c.agent.turn!.ending).toEqual({ status: 'done', message: 'Main done.' });
    expect(c.agent.sessionId).toBe('session');
  });

  it('ignores a background subagent between turns and while the next prompt waits', async () => {
    const c = fixture();
    c.agent.turn = null;
    c.agent.busy = false;
    c.agent.took = false;
    c.agent.promptWaits = true;
    await c.host['hook']('agy', 'invocation', { conversationId: 'bg-subagent', invocationNum: 0, lastUserInput: 'Background work' });
    await c.host['hook']('agy', 'stop', { conversationId: 'bg-subagent', fullyIdle: true, error: '' });
    expect(c.agent.sessionId).toBe('session');
    expect(c.agent.busy).toBe(false);
    expect(c.agent.personWords).toBeFalsy();
    expect(c.agent.turn).toBeNull();
    expect(c.sent).toEqual([]);
  });

  it('ignores a stale hook from a left Antigravity session before a fresh run names its own', async () => {
    const c = fixture();
    c.agent.sessionId = null;
    c.agent.left.add('previous-main');
    c.agent.busy = false;
    await c.host['hook']('agy', 'invocation', { conversationId: 'previous-main', invocationNum: 1 });
    expect(c.agent.sessionId).toBeNull();
    expect(c.agent.busy).toBe(false);
    await c.host['hook']('agy', 'invocation', { conversationId: 'fresh-main', invocationNum: 1 });
    expect(c.agent.sessionId).toBe('fresh-main');
    expect(c.agent.busy).toBe(true);
  });

  it('closes a finished Antigravity turn whose last tool call had no end and whose Stop hook was lost, then types the next queued turn', async () => {
    vi.useFakeTimers();
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-lost-stop-'));
    folders.push(home);
    const workDir = join(home, 'work');
    mkdirSync(workDir);
    const idle = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8');
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    const done = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8');
    const delivered: string[] = [];
    const tmux = new Tmux({ env: { HOME: home } });
    vi.spyOn(tmux, 'stopAll').mockResolvedValue();
    vi.spyOn(tmux, 'stop').mockResolvedValue();
    vi.spyOn(tmux, 'run').mockResolvedValue('120 40');
    const host = new TerminalHost({
      tmux,
      hornhoof: 'http://127.0.0.1:9',
      send: () => {},
      secrets: () => [],
      env: { VITEST_MAX_WORKERS: '2' },
      pollMs: 50,
      lookMs: 50,
      readyMs: 1000,
      toolsMs: 1000,
    });
    const stop = new AbortController();
    const runs: Promise<unknown>[] = [];
    stops.push(async () => {
      stop.abort();
      for (let i = 0; i < 140; i++) await vi.advanceTimersByTimeAsync(50);
      await Promise.allSettled(runs);
      await host.stop();
    });
    const settleRun = untilSettled;
    let currentScreen = idle;
    let promptText = '';
    const entered: string[] = [];
    const mainId = 'main-conversation-1';
    const transcript = agyTranscript(home, mainId)!;
    mkdirSync(join(transcript, '..'), { recursive: true });
    writeFileSync(transcript, '');
    vi.spyOn(tmux, 'launch').mockResolvedValue();
    vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(tmux, 'screen').mockImplementation(async () => currentScreen);
    vi.spyOn(tmux, 'programCursor').mockResolvedValue(null);
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      promptText = text;
      delivered.push(text);
    });
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (!keys.includes('Enter')) return;
      entered.push(promptText);
      currentScreen = busy;
      await host['hook']('worker', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: promptText });
      if (promptText === 'First turn') {
        appendFileSync(
          transcript,
          JSON.stringify({
            type: 'PLANNER_RESPONSE',
            step_index: 1,
            status: 'DONE',
            content: 'Recording progress.',
            tool_calls: [{ name: 'call_mcp_tool', args: { ServerName: 'hornhoof', ToolName: 'track_work' } }],
          }) + '\n',
        );
      } else {
        appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 2, status: 'DONE', content: 'Second turn done.' }) + '\n');
        await host['hook']('worker', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
      }
    });
    const job = (jobId: string, prompt: string, sessionId: string | null) => ({
      key: 'worker',
      program: agyProgram,
      bin: 'agy',
      home,
      signedOut: /signed out/,
      input: { jobId, prompt, workDir, sessionId, model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000, signal: stop.signal },
    });

    const first = host.run(job('turn-1', 'First turn', null));
    const second = host.run(job('turn-2', 'Second turn', mainId));
    runs.push(first, second);
    for (let i = 0; i < 40 && entered.length === 0; i++) await vi.advanceTimersByTimeAsync(50);
    expect(entered).toEqual(['First turn']);
    for (let i = 0; i < 20 && host['agent']('worker').calls.size === 0; i++) await vi.advanceTimersByTimeAsync(50);
    expect(host['agent']('worker').calls.size).toBe(1);

    /* Tool end and Stop hook are both lost; Antigravity finishes and shows its completed idle prompt. */
    currentScreen = done;
    for (let i = 0; i < 140 && entered.length < 2; i++) await vi.advanceTimersByTimeAsync(50);
    expect(entered).toEqual(['First turn', 'Second turn']);
    expect(delivered).toEqual(['First turn', 'Second turn']);
    expect(await settleRun(first)).toMatchObject({ ok: true, sessionId: mainId, result: 'Recording progress.' });
    expect(await settleRun(second)).toMatchObject({ ok: true, sessionId: mainId, result: 'Second turn done.' });
    expect(host['agent']('worker').calls.size).toBe(0);
  });

  it('clears a stale tool state when the input line is idle and empty with no job and delivers the queued turn by itself', async () => {
    vi.useFakeTimers();
    const c = fixture(true);
    const stop = new AbortController();
    let running: Promise<unknown> | null = null;
    stops.unshift(async () => {
      stop.abort();
      if (running) {
        for (let i = 0; i < 140; i++) await vi.advanceTimersByTimeAsync(50);
        await Promise.allSettled([running]);
      }
    });
    const done = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8');
    const delivered: string[] = [];
    c.agent.instance = 'instance-1';
    c.agent.hash = null;
    c.agent.turn = null;
    c.agent.busy = true;
    c.agent.took = true;
    c.agent.calls.set('1:0', { name: 'call_mcp_tool', at: 1000 });
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.tmux, 'stop').mockResolvedValue();
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(done);
    vi.spyOn(c.tmux, 'launch').mockResolvedValue();
    vi.spyOn(c.tmux, 'programCursor').mockResolvedValue(null);
    vi.spyOn(c.tmux, 'paste').mockImplementation(async (_name, text) => {
      delivered.push(text);
    });
    vi.spyOn(c.tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (!keys.includes('Enter')) return;
      await c.host['hook']('agy', 'invocation', { conversationId: 'session', invocationNum: 0, lastUserInput: delivered.at(-1) });
      appendFileSync(
        agyTranscript(c.agent.home, 'session')!,
        JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 9, status: 'DONE', content: 'Delivered.' }) + '\n',
      );
      await c.host['hook']('agy', 'stop', { conversationId: 'session', fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    });

    expect(await c.host['programFacts']('agy')).toMatchObject({
      jobId: null,
      working: true,
      tool: 'call_mcp_tool',
      input: 'empty',
    });
    expect(await c.host['programFacts']('agy')).toMatchObject({
      jobId: null,
      working: false,
      tool: null,
      input: 'empty',
    });

    /* Re-arm the frozen state without calling programFacts first so waitForAgyTurn clears it on its own. */
    c.agent.busy = true;
    c.agent.calls.set('1:0', { name: 'call_mcp_tool', at: 1000 });
    const run = c.host.run({
      key: 'agy',
      program: agyProgram,
      bin: 'agy',
      home: c.agent.home,
      signedOut: /signed out/,
      input: { jobId: 'queued-turn', prompt: 'Resume queued work', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000, signal: stop.signal },
    });
    running = run;
    for (let i = 0; i < 60 && delivered.length === 0; i++) await vi.advanceTimersByTimeAsync(50);
    expect(delivered).toEqual(['Resume queued work']);
    expect(await untilSettled(run)).toMatchObject({ ok: true, result: 'Delivered.' });
    expect(c.agent.calls.size).toBe(0);
  });

  it('releases a stale unbound busy state over a reply that ends in a card asking for Escape and delivers the queued turn', async () => {
    vi.useFakeTimers();
    const c = fixture(true);
    const stop = new AbortController();
    let running: Promise<unknown> | null = null;
    stops.unshift(async () => {
      stop.abort();
      if (running) {
        for (let i = 0; i < 140; i++) await vi.advanceTimersByTimeAsync(50);
        await Promise.allSettled([running]);
      }
    });
    const done = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8').replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, '\n  \x1b[90m│\x1b[39m Tip · esc to dismiss\n');
    const delivered: string[] = [];
    c.agent.instance = 'instance-1';
    c.agent.hash = null;
    c.agent.turn = null;
    c.agent.busy = true;
    c.agent.took = true;
    c.agent.calls.set('1:0', { name: 'call_mcp_tool', at: 1000 });
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.tmux, 'stop').mockResolvedValue();
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(done);
    vi.spyOn(c.tmux, 'launch').mockResolvedValue();
    vi.spyOn(c.tmux, 'programCursor').mockResolvedValue(null);
    vi.spyOn(c.tmux, 'paste').mockImplementation(async (_name, text) => {
      delivered.push(text);
    });
    vi.spyOn(c.tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      if (!keys.includes('Enter')) return;
      await c.host['hook']('agy', 'invocation', { conversationId: 'session', invocationNum: 0, lastUserInput: delivered.at(-1) });
      appendFileSync(
        agyTranscript(c.agent.home, 'session')!,
        JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 9, status: 'DONE', content: 'Delivered.' }) + '\n',
      );
      await c.host['hook']('agy', 'stop', { conversationId: 'session', fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
    });

    /* A lost Stop hook left the pane busy with no turn; no Escape goes while it is busy, so the card stays on the screen. */
    const run = c.host.run({
      key: 'agy',
      program: agyProgram,
      bin: 'agy',
      home: c.agent.home,
      signedOut: /signed out/,
      input: { jobId: 'queued-turn', prompt: 'Resume queued work', workDir: c.agent.home, sessionId: 'session', model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000, signal: stop.signal },
    });
    running = run;
    /* The card gets its Escapes, a second apart, before the reply's words count as the conversation's. */
    const settled = await untilSettled(run);
    expect(delivered).toEqual(['Resume queued work']);
    expect(settled).toMatchObject({ ok: true, result: 'Delivered.' });
    expect(c.agent.calls.size).toBe(0);
  });

  it('clears pending tool calls on cancel and lets restart recover a turn waiting behind job=null', async () => {
    vi.useFakeTimers();
    const c = fixture();
    const busy = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8');
    vi.spyOn(c.tmux, 'alive').mockResolvedValue(true);
    vi.spyOn(c.tmux, 'screen').mockResolvedValue(busy);
    vi.spyOn(c.tmux, 'keys').mockResolvedValue();
    const stop = vi.spyOn(c.tmux, 'stop').mockResolvedValue();
    c.agent.calls.set('1:0', { name: 'call_mcp_tool', at: 1000 });
    await c.host.cancel('job');
    expect(c.agent.calls.size).toBe(0);
    expect(c.agent.busy).toBe(false);

    /* A turn waiting behind an unbound busy state (job=null) can be restarted to clear the freeze. */
    c.agent.turn = null;
    c.agent.busy = true;
    c.agent.calls.set('2:0', { name: 'call_mcp_tool', at: 2000 });
    c.agent.sinceRun = new Set(['waiting-job']);
    c.agent.queuedTurns = 1;
    expect(await c.host.restart('agy', 'waiting-job', 'Continue.')).toEqual({ ok: true, reason: null });
    expect(stop).toHaveBeenCalledWith('a-agy');
    expect(c.agent.calls.size).toBe(0);
    expect(c.agent.busy).toBe(false);
  });

  it('dismisses Antigravity 1.5.19 startup banners with Escape and delivers consecutive turns across returning mode hints', async () => {
    vi.useFakeTimers();
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-1519-'));
    folders.push(home);
    const workDir = join(home, 'work');
    mkdirSync(workDir);
    const agentKey = randomUUID();
    const job1 = randomUUID();
    const job2 = randomUUID();
    const idleBase = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const busyBase = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const doneBase = readFileSync(new URL('./fixtures/agy-tui/screen-done.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const modeHint = '\x1b[90mAuto mode: edits & safe commands auto-approved (shift+tab to cycle)\x1b[39m';
    const withHint = (base: string, typed = '') =>
      base.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m ${typed || modeHint}\n`);
    const withBanner = (base: string, title: string) =>
      base.replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, `\n  \x1b[90m│\x1b[39m \x1b[1m${title}\x1b[0m\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m\n`);

    const tmux = standInTmux(home);
    const operatorSent: unknown[] = [];
    const host = new TerminalHost({
      tmux, hornhoof: 'http://127.0.0.1:9', send: () => {}, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' },
      operator: { dir: join(home, 'operator'), connected: () => true, send: frame => { operatorSent.push(frame); return true; } },
      pollMs: 50, lookMs: 50, readyMs: 5000, toolsMs: 2000,
    });
    stops.push(() => host.stop());
    let banners = ['Introducing Gemini 4 Neon', 'Auto is now the default agent mode'];
    let deafFirst = true;
    let typed = '';
    let working = false;
    let completed = false;
    const escapes: string[] = [];
    const submitted: string[] = [];
    const mainId = 'session-1519';
    const transcript = agyTranscript(home, mainId)!;
    mkdirSync(join(transcript, '..'), { recursive: true });
    writeFileSync(transcript, '');
    vi.spyOn(tmux, 'launch').mockImplementation(async () => {
      vi.spyOn(tmux, 'alive').mockResolvedValue(true);
    });
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      const base = working ? busyBase : completed ? withHint(doneBase, typed) : withHint(idleBase, typed);
      const full = !working && banners.length ? withBanner(base, banners[0]!) : base;
      return styled ? full : full.replace(/\x1b\[[0-9;]*m/g, '');
    });
    vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      typed += text;
    });
    vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...keys) => {
      for (const key of keys) {
        if (key === 'Escape') {
          escapes.push(banners[0] ?? 'none');
          if (deafFirst) {
            deafFirst = false;
            continue;
          }
          if (!typed && !working && banners.length) banners = banners.slice(1);
          continue;
        }
        if (key !== 'Enter' || !typed) continue;
        const prompt = typed;
        typed = '';
        working = true;
        submitted.push(prompt);
        await host['hook'](agentKey, 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: prompt });
        const step = submitted.length;
        appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: step, status: 'DONE', content: `Turn ${step} complete.` }) + '\n');
        working = false;
        completed = true;
        await host['hook'](agentKey, 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
      }
    });
    const job = (jobId: string, ordinal: number, prompt: string, sessionId: string | null) => ({
      key: agentKey, program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      operatorDelivery: { id: jobId, ordinal },
      input: { jobId, prompt, workDir, sessionId, model: null, secret: null, instructions: null, tools: null, timeoutMs: 60_000 },
    });

    const first = await untilSettled(host.run(job(job1, 1, 'First 1.5.19 assignment', null)));
    expect(first).toMatchObject({ ok: true, sessionId: mainId, result: 'Turn 1 complete.' });
    expect(escapes).toEqual(['Introducing Gemini 4 Neon', 'Introducing Gemini 4 Neon', 'Auto is now the default agent mode']);
    expect(await host['programFacts'](agentKey)).toMatchObject({ input: 'empty' });
    const reqId = randomUUID();
    await host.operatorMessage({ type: 'program.recovery_state_get', agentKey, jobId: job1, instance: job1, request: reqId, case: reqId });
    expect(operatorSent).toContainEqual(expect.objectContaining({ type: 'program.recovery_state', request: reqId, program: 'here', input: 'empty' }));
    /* #2401: program_screen asks the same program and sees it, with its input as empty, where the recovery state sees it. */
    const state = operatorSent.find(frame => (frame as { request?: string }).request === reqId) as { current: string };
    vi.spyOn(host as unknown as { operatorPane(key: string): Promise<{ cols: number; rows: number; cells: string }> }, 'operatorPane').mockResolvedValue({ cols: 120, rows: 40, cells: withHint(doneBase) });
    const look = randomUUID();
    await host.operatorMessage({ type: 'program.view_get', agentKey, request: look });
    expect(operatorSent).toContainEqual(expect.objectContaining({ type: 'program.view', request: look, result: 'ok', instance: state.current, input: 'empty' }));

    const second = await untilSettled(host.run(job(job2, 2, 'Second 1.5.19 assignment', mainId)));
    expect(second).toMatchObject({ ok: true, sessionId: mainId, result: 'Turn 2 complete.' });
    expect(submitted).toEqual(['First 1.5.19 assignment', 'Second 1.5.19 assignment']);
    expect(escapes).toHaveLength(3);
  });

  it.each([
    ['one row', 'Tip · esc to dismiss'],
    ['two rows', 'Heads up\nesc to dismiss'],
  ])('delivers the next turn after a reply that ends in a card of %s asking for Escape, pressing it no more than three times', async (_shape, card) => {
    const { pane, mainId, turn } = cardPane();
    expect(await turn('First assignment', null)).toMatchObject({ ok: true, result: 'Turn 1 complete.' });
    expect(pane.escapes).toEqual([]);
    /* The reply itself ends in the card's words, so no Escape takes them off the screen. */
    Object.assign(pane, { card, sticky: true });
    expect(await turn('Second assignment', mainId, 400)).toMatchObject({ ok: true, result: 'Turn 2 complete.' });
    expect(pane.submitted).toEqual(['First assignment', 'Second assignment']);
    expect(pane.escapes.length).toBeGreaterThan(0);
    expect(pane.escapes.length).toBeLessThanOrEqual(3);
  });

  it('presses Escape on a startup card of other words after the words of a reply stayed through their Escapes', async () => {
    const { pane, mainId, turn } = cardPane();
    await turn('First assignment', null);
    Object.assign(pane, { card: 'Tip · esc to dismiss', sticky: true });
    await turn('Second assignment', mainId);
    expect(pane.escapes).toHaveLength(3);
    /* A card of other words comes up next, and goes with its Escape: the reply's words hide no other card. */
    const startup = 'Introducing Gemini 4 Neon\nesc to dismiss';
    Object.assign(pane, { card: startup, sticky: false });
    expect(await turn('Third assignment', mainId)).toMatchObject({ ok: true, result: 'Turn 3 complete.' });
    expect(pane.escapes.at(-1)).toMatchObject({ card: startup });
    expect(pane.pastedOver).toEqual(['', 'Tip · esc to dismiss', '']);
  });

  it('presses Escape again on the same words of a startup card once the program starts anew, after they stayed as the words of a reply', async () => {
    const { pane, mainId, turn } = cardPane();
    await turn('First assignment', null);
    const words = 'Tip · esc to dismiss';
    Object.assign(pane, { card: words, sticky: true });
    await turn('Second assignment', mainId);
    expect(pane.escapes).toHaveLength(3);
    /* Its pane is gone: the program that starts anew shows the card as one of its own start, which an Escape takes off. */
    Object.assign(pane, { alive: false, sticky: false });
    expect(await turn('Third assignment', mainId)).toMatchObject({ ok: true, result: 'Turn 3 complete.' });
    expect(pane.escapes).toHaveLength(4);
    expect(pane.pastedOver.at(-1)).toBe('');
  });

  it('remembers every reply card of a launch and clears them again when restart resumes the session', async () => {
    const { host, agentKey, pane, mainId, turn } = cardPane({ typingQuietMs: 1500 });
    await turn('First assignment', null);
    const cardA = 'Tip · esc to dismiss';
    const cardB = 'Heads up\nesc to dismiss';
    Object.assign(pane, { card: cardA, sticky: true });
    await turn('Second assignment', mainId);
    expect(pane.escapes).toHaveLength(3);
    Object.assign(pane, { card: cardB, sticky: true });
    await turn('Third assignment', mainId);
    expect(pane.escapes).toHaveLength(6);
    /* Returning to an earlier reply card in the same launch spends no more Escapes. */
    Object.assign(pane, { card: cardA, sticky: true });
    await turn('Fourth assignment', mainId);
    expect(pane.escapes).toHaveLength(6);

    /* When resumeSession launches a fresh process in the session, a startup banner of those words is dismissed after typing quiet. */
    const agent = host['agent'](agentKey);
    Object.assign(pane, { card: cardA, sticky: false });
    agent.typedAt = Date.now();
    await untilSettled(host['resumeSession'](agent, agent.launch!.job, agent.launch!.spec, 'resumed-job'));
    expect(pane.escapes).toHaveLength(7);
    expect(pane.card).toBe('');
  });

  it('presses no Escape on a startup card while someone starts typing as its screen is read, and presses it once they are quiet', async () => {
    const { host, agentKey, pane, turn } = cardPane({ typingQuietMs: 1500 });
    pane.card = 'Introducing Gemini 4 Neon\nesc to dismiss';
    /* No one typed when the node checked, and someone does as the screen it reads in its input lane comes back. */
    const lane = host['inputLane'].bind(host);
    let reading = false;
    vi.spyOn(host as unknown as { inputLane: typeof lane }, 'inputLane').mockImplementation((a, run) => lane(a, async () => {
      reading = true;
      try {
        return await run();
      } finally {
        reading = false;
      }
    }));
    const person = { typedAt: null as number | null };
    pane.onScreen = () => {
      if (!reading || person.typedAt !== null) return;
      person.typedAt = Date.now();
      host['agent'](agentKey).typedAt = person.typedAt;
    };
    expect(await turn('First assignment', null)).toMatchObject({ ok: true, result: 'Turn 1 complete.' });
    expect(person.typedAt).not.toBeNull();
    expect(pane.escapes.length).toBeGreaterThan(0);
    for (const press of pane.escapes) expect(press.at - person.typedAt!).toBeGreaterThanOrEqual(1500);
    expect(pane.pastedOver).toEqual(['']);
  });

  it('never presses Escape over an unkept person draft, dismisses the banner once kept, and dismisses banners after an unbound pane died', async () => {
    vi.useFakeTimers();
    const home = mkdtempSync(join(tmpdir(), 'hh-agy-draft-'));
    folders.push(home);
    const workDir = join(home, 'work');
    mkdirSync(workDir);
    const idleBase = readFileSync(new URL('./fixtures/agy-tui/screen-idle.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    const busyBase = readFileSync(new URL('./fixtures/agy-tui/screen-busy.ansi', import.meta.url), 'utf8').replace('1.4.12', '1.5.19');
    let bannerUp = true;
    let typed = 'Unsent operator draft';
    let working = false;
    const sent: NodeMessage[] = [];
    const events: string[] = [];
    const mainId = 'draft-session';
    const transcript = agyTranscript(home, mainId)!;
    mkdirSync(join(transcript, '..'), { recursive: true });
    writeFileSync(transcript, '');
    const tmux = standInTmux(home);
    const host = new TerminalHost({
      tmux, hornhoof: 'http://127.0.0.1:9', send: frame => { sent.push(frame); }, secrets: () => [], env: { VITEST_MAX_WORKERS: '2' },
      pollMs: 50, lookMs: 50, readyMs: 2000, toolsMs: 1000, keptWaitMs: 200, typingQuietMs: 500,
    });
    stops.push(() => host.stop());
    /* Stale unbound busy state from a dead pane must not block banner dismissal on the fresh launch. */
    const prior = host['agent']('worker');
    prior.busy = true;
    let alive = false;
    vi.spyOn(tmux, 'launch').mockImplementation(async () => {
      alive = true;
    });
    vi.spyOn(tmux, 'alive').mockImplementation(async () => alive);
    vi.spyOn(tmux, 'screen').mockImplementation(async (_name, _history, styled = false) => {
      if (working) return styled ? busyBase : busyBase.replace(/\x1b\[[0-9;]*m/g, '');
      const withInput = idleBase.replace(/\x1b\[94m>\x1b\[39m\n/, `\x1b[94m>\x1b[39m${typed ? ` ${typed}` : ''}\n`);
      const full = bannerUp
        ? withInput.replace(/\n(?=\x1b\[90m─{20,}\n\x1b\[94m>)/, '\n  \x1b[90m│\x1b[39m Introducing Gemini 4 Neon\n  \x1b[90m│\x1b[39m \x1b[90mesc to dismiss\x1b[39m\n')
        : withInput;
      return styled ? full : full.replace(/\x1b\[[0-9;]*m/g, '');
    });
    const paste = vi.spyOn(tmux, 'paste').mockImplementation(async (_name, text) => {
      events.push(`paste:${text}:${bannerUp ? 'banner' : 'clean'}`);
      typed += text;
    });
    const keys = vi.spyOn(tmux, 'keys').mockImplementation(async (_name, ...pressed) => {
      for (const key of pressed) {
        if (key === 'Escape') {
          events.push(`esc:${typed ? 'draft' : 'empty'}`);
          if (!typed) bannerUp = false;
        } else if (key === 'C-u' || key === 'C-k' || key === 'BSpace') {
          typed = '';
        } else if (key === 'Enter' && typed) {
          const prompt = typed;
          typed = '';
          working = true;
          events.push(`enter:${prompt}:${bannerUp ? 'banner' : 'clean'}`);
          await host['hook']('worker', 'invocation', { conversationId: mainId, invocationNum: 0, lastUserInput: prompt });
          appendFileSync(transcript, JSON.stringify({ type: 'PLANNER_RESPONSE', step_index: 1, status: 'DONE', content: 'After draft.' }) + '\n');
          working = false;
          await host['hook']('worker', 'stop', { conversationId: mainId, fullyIdle: true, terminationReason: 'NO_TOOL_CALL', error: '' });
        }
      }
    });

    const running = host.run({
      key: 'worker', program: agyProgram, bin: 'agy', home, signedOut: /signed out/,
      input: { jobId: 'turn-draft', prompt: 'Assignment', workDir, sessionId: null, model: null, secret: null, instructions: null, tools: null, timeoutMs: 5000 },
    });
    await vi.advanceTimersByTimeAsync(1200);
    expect(paste).not.toHaveBeenCalled();
    expect(keys).not.toHaveBeenCalled();
    const left = sent.find((m): m is Extract<NodeMessage, { type: 'agent.input_left' }> => m.type === 'agent.input_left');
    expect(left).toMatchObject({ text: 'Unsent operator draft' });

    /* While a person is still typing on an empty box, Escape also waits until typingQuietMs elapses. */
    prior.typedAt = Date.now();
    host.inputKept({ type: 'agent.input_kept', agentKey: 'worker', ref: left!.ref });
    await vi.advanceTimersByTimeAsync(200);
    expect(events).not.toContain('esc:empty');
    expect(await untilSettled(running)).toMatchObject({ ok: true, result: 'After draft.' });
    expect(events).toEqual(['esc:empty', 'paste:Assignment:clean', 'enter:Assignment:clean']);
  });
});
