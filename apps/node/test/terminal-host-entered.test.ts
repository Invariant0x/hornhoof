import { EventEmitter } from 'node:events';
import type { NodeMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { job } from './terminal-host-helpers.js';
import { atWork, cleanups, SESSION } from './terminal-host-receipts-helpers.js';

/* #2300: Hornhoof calls off a turn whose words never went into its agent's program and whose program gives no sign of
   life, and says them again. Only the node knows whether they went in: it says so with each report of the program. The
   clock is virtual. */
type Report = Extract<NodeMessage, { type: 'job.program' }>;
type Open = Extract<NodeMessage, { type: 'turn.open' }>;
const NEXT = 'From Hornhoof: the next message.';
const MINE = 'what about the limits';
/* Each test calls its waiting turn off as it ends, so a turn that still waits never holds the cleanup. */
const calls: AbortController[] = [];

const reportsOf = (sent: NodeMessage[], jobId: string) => sent.filter((m): m is Report => m.type === 'job.program' && m.jobId === jobId);

/* The program's turn ended, then it took words of its own, for which Hornhoof opened no turn; Hornhoof's next turn comes
   and waits behind that work. */
async function waitingBehindWork() {
  const c = await atWork('claude', 'hook');
  c.finish();
  await c.on(c.running);
  const took = c.host['hook']('receipt', 'prompt', { prompt: 'Words it took after its turn ended.' });
  await c.until(() => c.sent.some(m => m.type === 'turn.open'));
  const open = c.sent.find((m): m is Open => m.type === 'turn.open')!;
  c.host.opened({ type: 'turn.opened', agentKey: 'receipt', jobId: null, toolToken: null, ref: open.ref });
  await c.on(took);
  const call = new AbortController();
  calls.push(call);
  const turn = c.host.run({ ...job('receipt', NEXT, { jobId: 'job-next', workDir: c.workDir, sessionId: SESSION, timeoutMs: 2 * 3_600_000, signal: call.signal }), home: c.home });
  await c.pass(1_000);
  return { ...c, turn };
}

/* A person sends words while the node, which opened Hornhoof's next turn, waits to type its prompt: the program answers
   them first. Calling the turn off now would press Escape into that answer. */
async function personAnswered() {
  const c = await atWork('claude', 'queued');
  const child = Object.assign(new EventEmitter(), { stdin: { write: () => {} }, stdout: new EventEmitter(), kill: () => {} });
  vi.spyOn(c.tmux, 'attach').mockReturnValue(child as never);
  vi.spyOn(c.tmux, 'run').mockResolvedValue('');
  await c.on(c.host.open({ type: 'term.open', termId: 'view', agentKey: 'receipt', cols: 80, rows: 24, write: true }));
  const press = (data: string, pressedIn?: string) => c.host.input({ type: 'term.input', termId: 'view', data, ...(pressedIn ? { pressedIn } : {}) });
  c.finish();
  await c.on(c.running);
  const a = c.host['agents'].get('receipt')!;
  press(MINE);
  await c.tmux.paste('a-receipt', MINE);
  const call = new AbortController();
  calls.push(call);
  const turn = c.host.run({ ...job('receipt', NEXT, { jobId: 'job-2', workDir: c.workDir, sessionId: SESSION, timeoutMs: 3_600_000, signal: call.signal }), home: c.home });
  await c.until(() => a.promptWaits === true);
  press('\r', 'job-2');
  await c.tmux.keys('a-receipt', 'C-u');
  await c.on(c.host['hook']('receipt', 'prompt', { prompt: MINE }));
  return { ...c, a, turn };
}

describe("the node's report of a turn's program says whether the turn's words went in", () => {
  afterEach(async () => {
    for (const call of calls.splice(0)) call.abort();
    for (const cleanup of cleanups.splice(0)) await cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('they went in once the program took them', async () => {
    const c = await atWork('claude', 'hook');
    await c.pass(1_000);
    expect(reportsOf(c.sent, 'job-receipt').at(-1)).toMatchObject({ entered: true });
  });

  it('they did not while the turn waits behind work of the program no turn was opened for, and did once it took them', async () => {
    const c = await waitingBehindWork();
    const waiting = reportsOf(c.sent, 'job-next');
    expect(waiting.length, 'the waiting turn reports the program').toBeGreaterThan(0);
    expect(waiting.every(r => r.entered === false)).toBe(true);

    c.finish();
    await c.until(() => c.host['agents'].get('receipt')?.turn?.jobId === 'job-next' && c.host['agents'].get('receipt')?.took === true);
    await c.pass(1_000);
    expect(reportsOf(c.sent, 'job-next').at(-1), 'told at once, not a minute later').toMatchObject({ entered: true });
  });

  it('are no more said not to have gone in once the turn waits no more', async () => {
    const c = await waitingBehindWork();
    c.finish();
    await c.until(() => c.host['agents'].get('receipt')?.turn?.jobId === 'job-next' && c.host['agents'].get('receipt')?.took === true);
    await c.pass(1_000);
    const said = reportsOf(c.sent, 'job-next').map(r => r.entered);
    const left = said.lastIndexOf(false) + 1;
    expect(left, 'the turn waited').toBeGreaterThan(0);
    expect(said.length, 'reports came after the wait').toBeGreaterThan(left + 1);
    expect(said[left], 'the end of the wait is told at once').toBeUndefined();
    expect(said.slice(left), 'and no report after it says the words did not go in').not.toContain(false);
    expect(said.at(-1)).toBe(true);
  });

  it("say nothing of them while a turn the node opened waits for the program's answer to a person, which calling it off would stop", async () => {
    const c = await personAnswered();
    await c.pass(10_000);
    expect(c.a.turn?.jobId, 'the node opened the turn').toBe('job-2');
    expect(c.a.personWords, 'the program answers the person').toBe(true);
    const reports = reportsOf(c.sent, 'job-2');
    expect(reports.length, 'the turn reports the program').toBeGreaterThan(0);
    expect(reports.filter(r => r.entered === false)).toEqual([]);
  });
});
