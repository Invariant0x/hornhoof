import type { NodeMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { job } from './terminal-host-helpers.js';
import { atTypedWork, atWork, cleanups, SESSION } from './terminal-host-receipts-helpers.js';

/* #2293: Claude Code took words of its own after Hornhoof's turn had ended, and Hornhoof opened no turn for them, as it
   opens none while the agent's next turn runs. The program then worked on with no sign of life, and Hornhoof's next turn
   waited behind it on the node for its whole time: the node typed nothing and started no program for an hour. The clock
   is virtual. */
const MIN = 60_000;
const NEXT = 'From Hornhoof: the next message.';

type Open = Extract<NodeMessage, { type: 'turn.open' }>;
/* Each test calls its waiting turn off as it ends, so a turn that still waits never holds the cleanup, as on a node from
   before the fix, where it would wait its whole time. */
const calls: AbortController[] = [];

/* Hornhoof's next turn comes to the node, which waits to type it. */
function nextTurn(c: Awaited<ReturnType<typeof atWork>>) {
  const outcome: { result: Awaited<ReturnType<typeof c.host.run>> | null } = { result: null };
  const call = new AbortController();
  calls.push(call);
  const next = job('receipt', NEXT, { jobId: 'job-next', workDir: c.workDir, sessionId: SESSION, timeoutMs: 2 * 3_600_000, signal: call.signal });
  const turn = c.host.run({ ...next, home: c.home });
  void turn.then(result => { outcome.result = result; });
  /* What the turn tells Hornhoof of its work. */
  const said = () => next.events.flatMap(e => (e.kind === 'text' ? [e.text] : [])).join('\n');
  return { turn, outcome, said };
}

/* The program's turn ended, then it took words of its own, for which Hornhoof opened no turn: it is busy outside any turn. */
async function busyUnbound() {
  const c = await atWork('claude', 'hook');
  c.finish();
  await c.on(c.running);
  const took = c.host['hook']('receipt', 'prompt', { prompt: 'Words it took after its turn ended.' });
  await c.until(() => c.sent.some(m => m.type === 'turn.open'));
  const open = c.sent.find((m): m is Open => m.type === 'turn.open')!;
  c.host.opened({ type: 'turn.opened', agentKey: 'receipt', jobId: null, toolToken: null, ref: open.ref });
  await c.on(took);
  const a = c.host['agents'].get('receipt')!;
  const launches = vi.mocked(c.tmux.launch).mock.calls.length;
  const next = nextTurn(c);
  await c.pass(1_000);
  return { ...c, a, ...next, launched: () => vi.mocked(c.tmux.launch).mock.calls.length - launches };
}

/* The virtual clock jumps; the node's own loops then run a moment on it. */
async function later(c: { pass(ms: number): Promise<void> }, ms: number) {
  vi.setSystemTime(Date.now() + ms);
  await c.pass(1_000);
}

describe('a turn of Hornhoof that waits behind a program at work on words no turn was opened for', () => {
  afterEach(async () => {
    for (const call of calls.splice(0)) call.abort();
    for (const cleanup of cleanups.splice(0)) await cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('starts the program again in its session once it gave no sign of life for 3 minutes, and the turn goes in', async () => {
    const c = await busyUnbound();
    expect(c.a.turn, 'no turn of Hornhoof runs in the program').toBeNull();
    expect(c.a.busy).toBe(true);
    await later(c, 2 * MIN);
    expect(c.launched(), 'not before 3 minutes without a sign').toBe(0);

    await later(c, MIN);
    expect(c.launched(), 'the program starts again for the turn').toBe(1);
    await c.until(() => c.a.turn?.jobId === 'job-next' && c.a.took === true);
    c.finish();
    expect(await c.on(c.turn)).toMatchObject({ ok: true });
    expect(c.said(), 'the turn says why').toMatch(/no sign of life for 3 minutes/);
  });

  it('leaves the program at work while it gives signs of life, however long', async () => {
    const c = await busyUnbound();
    for (let i = 0; i < 6; i++) {
      await later(c, MIN);
      await c.on(c.host['hook']('receipt', 'tool', { tool_name: 'Bash', tool_input: { command: 'true' } }));
    }
    expect(c.launched()).toBe(0);
    expect(c.outcome.result).toBeNull();
  });

  it("leaves a person's turn at work alone, however quiet", async () => {
    const c = await atTypedWork('claude', 'hook');
    const launches = vi.mocked(c.tmux.launch).mock.calls.length;
    const next = nextTurn(c);
    await c.pass(1_000);
    await later(c, 10 * MIN);
    expect(vi.mocked(c.tmux.launch).mock.calls.length - launches).toBe(0);
    expect(next.outcome.result).toBeNull();
    await c.end();
    await c.until(() => next.outcome.result !== null || c.host['agents'].get('receipt')?.turn?.jobId === 'job-next');
  });
});
