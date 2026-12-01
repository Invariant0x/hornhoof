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
});
