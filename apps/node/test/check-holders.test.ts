import { EventEmitter } from 'node:events';
import type { ServerResponse } from 'node:http';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CheckClient } from '../src/check-client.js';
import { configureCheckCommands, serveCheckCommand } from '../src/check-command-runner.js';
import { CHECK_IDLE, holdSlot, lookAndSay, lookAtHolders, sweepHolders, type GroupUsage } from '../src/check-holders.js';
import { setCheckClient } from '../src/check-queue.js';
import { eventually } from '../../../test-support/eventually.mjs';

const { assertGroup, clean, processOf, usage } = vi.hoisted(() => ({ assertGroup: vi.fn(), clean: vi.fn(), processOf: vi.fn(), usage: vi.fn() }));
vi.mock('../src/check-group.js', () => ({ assertCheckGroup: assertGroup, checkGroupMembers: vi.fn(), signalCheckGroup: vi.fn(), cleanCheckGroup: clean, checkGroupProcess: processOf, checkGroupUsage: usage }));

const GROUP = { pid: 4242, started: '100' };
const MINUTE = 60_000;
/* What a look finds of a group: the CPU ticks, of 1/100 s, of each live process by its PID and birth. */
const found = (ticks: Record<string, number>) => new Map(Object.entries(ticks));
const forgets: (() => void)[] = [];
afterEach(() => { for (const forget of forgets.splice(0)) forget(); });

/* The slot of one command, freed with the words why. */
function held(group = GROUP) {
  const freed: string[] = [];
  forgets.push(holdSlot('lease-1', group, why => { freed.push(why); }));
  return freed;
}

/* A look every 20 s, as the node looks at its machine, from one minute to another, each finding what at(minute) says. */
async function looks(from: number, to: number, at: (minute: number) => Map<string, number> | null): Promise<void> {
  for (let ms = from * MINUTE; ms <= to * MINUTE; ms += 20_000) {
    const seen: GroupUsage = async () => at(ms / MINUTE);
    await lookAtHolders(ms, seen);
  }
}

describe('a machine check slot goes with the processes that hold it (#2450)', () => {
  it('frees the slot of an owner whose processes are gone, on the second look in a row that finds none of them', async () => {
    const freed = held();
    await lookAtHolders(0, async () => found({}));
    expect(freed, 'one look may fall between two processes of a check').toEqual([]);
    await lookAtHolders(20_000, async () => found({ '4242:100': 5 }));
    await lookAtHolders(40_000, async () => found({}));
    expect(freed, 'a look that found a process starts the count again').toEqual([]);
    await lookAtHolders(60_000, async () => found({}));
    expect(freed).toEqual(['The processes that held this machine check slot are gone, so the slot goes to the next check.']);
  });

  it('says nothing of a slot whose processes it cannot read, and of one it no longer watches', async () => {
    const freed: string[] = [];
    const forget = holdSlot('lease-2', GROUP, why => { freed.push(why); });
    await looks(0, 2, () => null);
    expect(freed).toEqual([]);
    forget();
    await looks(3, 4, () => found({}));
    expect(freed).toEqual([]);
  });

  it("says in the node's log each slot the tick of its load frees, and nothing when the look fails", async () => {
    const freed = held();
    const lines: string[] = [];
    await lookAndSay(line => { lines.push(line); }, async () => { throw new Error('No process table.'); });
    await lookAndSay(line => { lines.push(line); }, async () => found({}));
    expect(lines).toEqual([]);
    await lookAndSay(line => { lines.push(line); }, async () => found({}));
    expect(lines).toEqual([`A machine check slot was freed: ${freed[0]!}`]);
  });
});

describe('a hung check does not keep its slot: under 1% of one core for ten minutes (#2450)', () => {
  it('names the sign once: ten minutes, and one hundredth of one core', () => {
    expect(CHECK_IDLE).toEqual({ windowMs: 10 * MINUTE, coreShare: 0.01 });
  });

  it('stops a check whose processes used under 1% of one core over ten minutes, saying how much they used, as on 0x.local', async () => {
    const freed = held();
    /* 0.4% of one core: 2.4 s of CPU in ten minutes. */
    await looks(0, 9.9, minute => found({ '4242:100': 1000 + Math.round(minute * 24) }));
    expect(freed, 'not before ten minutes').toEqual([]);
    await looks(10, 10, minute => found({ '4242:100': 1000 + Math.round(minute * 24) }));
    expect(freed).toEqual(['The check used 2.4 s of CPU in the last 10 minutes, under 1% of one core, and is taken as hung; its slot goes to the next check.']);
  });

  it('stops a check that keeps making new workers that do next to nothing, whatever workers come and go', async () => {
    const freed = held();
    /* vitest on 0x.local: a parent at rest and a new worker every look, each with 0.1 s of CPU. */
    await looks(0, 10, minute => found({ '4242:100': 500, [`${5000 + Math.round(minute * 3)}:200`]: 10 }));
    expect(freed).toHaveLength(1);
    expect(freed[0]).toMatch(/^The check used [0-9.]+ s of CPU in the last 10 minutes, under 1% of one core, and is taken as hung/);
  });

  it('never stops a long check that computes, however long it runs: this is no time limit on a check (#59)', async () => {
    const freed = held();
    /* Two hours at a tenth of one core, by two processes. */
    await looks(0, 120, minute => found({ '4242:100': Math.round(minute * 300), '4243:101': Math.round(minute * 300) }));
    expect(freed).toEqual([]);
  });

  it('keeps a check that rested for less than ten minutes and computes again', async () => {
    const freed = held();
    await looks(0, 5, minute => found({ '4242:100': Math.round(minute * 6000) }));
    await looks(5.33, 14, () => found({ '4242:100': 30_000 }));
    expect(freed, 'quiet from minute 5 to 14 only').toEqual([]);
    await looks(14.33, 20, minute => found({ '4242:100': 30_000 + Math.round((minute - 14) * 6000) }));
    expect(freed).toEqual([]);
  });
});

describe("a held command's slot, freed while its cleanup still hangs (#2450)", () => {
  const KEY = '10000000-0000-4000-8000-000000000021';
  const WAIT = Buffer.from(JSON.stringify({ command: ['recorded-tool'], cwd: '/tmp', env: {}, wait: true, group: GROUP }));
  beforeEach(() => { configureCheckCommands({ uid: 20000, gid: 20000 }); assertGroup.mockResolvedValue(undefined); processOf.mockResolvedValue(null); });
  afterEach(() => { setCheckClient(null); configureCheckCommands(null); vi.resetAllMocks(); });

  function shell() {
    const frames: { type: string; message?: string; lease?: string }[] = [];
    const res = Object.assign(new EventEmitter(), {
      destroyed: false, writableEnded: false,
      writeHead() { return res; },
      write(text: string) { frames.push(JSON.parse(text) as { type: string }); return true; },
      end() { res.writableEnded = true; },
    });
    return { res: res as unknown as ServerResponse, frames, letGo: () => { res.destroyed = true; res.emit('close'); } };
  }
  function machine() {
    const told: string[] = [];
    const client = new CheckClient(frame => {
      told.push(frame.type);
      if (frame.type === 'check.acquire') queueMicrotask(() => client.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    client.online(true); setCheckClient(client);
    return { told };
  }

  it('gives the slot back to the server once the command and its processes are gone, though removing what it left goes on', async () => {
    clean.mockImplementation(() => new Promise<void>(() => {}));
    const m = machine(), s = shell();
    void serveCheckCommand(KEY, WAIT, new AbortController().signal, s.res, undefined, 42);
    await eventually(() => s.frames.some(frame => frame.type === 'slot'));
    s.letGo();
    await eventually(() => clean.mock.calls.length === 1);
    usage.mockResolvedValue(found({}));
    await lookAtHolders(0);
    await lookAtHolders(20_000);
    expect(m.told).toEqual(['check.acquire', 'check.release']);
  });

  it('stops a hung command with the reason in its output and gives its slot back', async () => {
    clean.mockResolvedValue(undefined);
    const m = machine(), s = shell();
    const served = serveCheckCommand(KEY, WAIT, new AbortController().signal, s.res, undefined, 42);
    await eventually(() => s.frames.some(frame => frame.type === 'slot'));
    usage.mockResolvedValue(found({ '4242:100': 1000 }));
    await lookAtHolders(0);
    await lookAtHolders(CHECK_IDLE.windowMs);
    await eventually(() => s.frames.some(frame => frame.type === 'stop'));
    expect(s.frames.find(frame => frame.type === 'stop')?.message).toBe('The check used 0 s of CPU in the last 10 minutes, under 1% of one core, and is taken as hung; its slot goes to the next check.');
    expect(await served).toBe(true);
    expect(m.told).toEqual(['check.acquire', 'check.release']);
  });

  it('watches no slot a command only borrows from the check it runs inside', async () => {
    const m = machine(), s = shell();
    clean.mockResolvedValue(undefined);
    const parent = serveCheckCommand(KEY, WAIT, new AbortController().signal, s.res, undefined, 42);
    await eventually(() => s.frames.some(frame => frame.type === 'slot'));
    const lease = s.frames.find(frame => frame.type === 'slot')!;
    const inner = shell();
    const nested = Buffer.from(JSON.stringify({ command: ['recorded-tool'], cwd: '/tmp', env: {}, wait: true, group: { pid: 5151, started: '300' }, lease: lease.lease! }));
    void serveCheckCommand(KEY, nested, new AbortController().signal, inner.res, undefined, 43);
    await eventually(() => inner.frames.some(frame => frame.type === 'slot'));
    /* The nested command's group is gone, its parent's lives on and computes. */
    usage.mockImplementation(async (group: { pid: number }) => (group.pid === 5151 ? found({}) : found({ '4242:100': 1 })));
    await lookAtHolders(0);
    await lookAtHolders(20_000);
    expect(m.told).toEqual(['check.acquire']);
    inner.letGo();
    s.letGo();
    await parent;
    expect(m.told).toEqual(['check.acquire', 'check.release']);
  });
});

describe('Operations free the slots whose processes are gone, never a live one (#2450)', () => {
  it('frees at once a slot whose processes are gone in two looks a moment apart, and keeps one whose processes live, though they rest', async () => {
    const freed: string[] = [];
    forgets.push(holdSlot('gone', { pid: 1, started: '1' }, why => { freed.push(`gone: ${why}`); }));
    forgets.push(holdSlot('resting', { pid: 2, started: '2' }, why => { freed.push(`resting: ${why}`); }));
    forgets.push(holdSlot('between', { pid: 3, started: '3' }, why => { freed.push(`between: ${why}`); }));
    let look = 0;
    const seen: GroupUsage = async group => {
      if (group.pid === 3) return found(look++ === 0 ? {} : { '3:3': 1 });
      return group.pid === 1 ? found({}) : found({ '2:2': 5 });
    };
    expect(await sweepHolders(0, seen)).toEqual({ freed: ['gone'], alive: ['resting', 'between'] });
    expect(freed).toEqual(['gone: The processes that held this machine check slot are gone, so the slot goes to the next check.']);
  });
});

describe('a node answers Operations with what it freed and what it keeps (#2450)', () => {
  it('gives back the slots whose processes are gone and names by label what went, what lives and what is its own work', async () => {
    const sent: { type: string; id?: string }[] = [];
    const client: CheckClient = new CheckClient(frame => {
      sent.push(frame);
      if (frame.type === 'check.acquire') queueMicrotask(() => client.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    client.online(true);
    client.answerVia(() => frame => { sent.push(frame); return true; });
    const [gone, alive, own] = await Promise.all([client.acquire({ label: 'vitest' }), client.acquire({ label: 'tsc' }), client.acquire({ label: 'Run part 7b3c' })]);
    forgets.push(holdSlot(gone.id, { pid: 1, started: '1' }, why => { client.free(gone.id, why); }));
    forgets.push(holdSlot(alive.id, { pid: 2, started: '2' }, why => { client.free(alive.id, why); }));
    const request = '10000000-0000-4000-8000-000000000099';
    await client.sweep(request, () => sweepHolders(0, async group => (group.pid === 1 ? found({}) : found({ '2:2': 1 }))));
    expect(sent.filter(frame => frame.type === 'check.release').map(frame => frame.id)).toEqual([gone.id]);
    expect(gone.signal.aborted).toBe(true);
    expect(alive.signal.aborted).toBe(false);
    expect(sent.at(-1)).toEqual({ type: 'check.swept', request, freed: ['vitest'], alive: ['tsc'], own: ['Run part 7b3c'], ids: [alive.id, own.id] });
  });
});
