import type { CheckQueueRequest } from '@hornhoof/protocol';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { CheckClient, SlotFreed, type CheckLease } from '../src/check-client.js';

describe('node machine check leases', () => {
  it('reports positions, waits for a grant, then retains the lease until release', async () => {
    const requests: CheckQueueRequest[] = [], positions: number[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const pending = client.acquire({ label: 'coverage', agentId: '10000000-0000-4000-8000-000000000001', onPosition: p => positions.push(p) });
    const id = requests[0]!.id;
    client.receive({ type: 'check.state', id, state: 'queued', position: 2 });
    expect(positions).toEqual([2]);
    expect(client.waiting('10000000-0000-4000-8000-000000000001')).toBe(true);
    client.receive({ type: 'check.state', id, state: 'running', position: 0 });
    const lease = await pending;
    expect(client.waiting('10000000-0000-4000-8000-000000000001')).toBe(false);
    expect(requests).toHaveLength(1);
    lease.release();
    expect(requests[1]).toEqual({ type: 'check.release', id });
  });

  it('rejects cancelled waiters with the original reason and stops work on a connection lost past a lease', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const cancel = new AbortController(), reason = { deadline: true };
    const pending = client.acquire({ signal: cancel.signal });
    cancel.abort(reason);
    await expect(pending).rejects.toBe(reason);
    const active = client.acquire();
    const id = requests[2]!.id;
    client.receive({ type: 'check.state', id, state: 'running', position: 0 });
    const lease = await active;
    client.online(false);
    expect(lease.signal.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(90_000);
    expect(lease.signal.aborted).toBe(true);
    lease.release();
    await expect(client.acquire()).rejects.toThrow('offline');
  });

  it('ends every lease at once when the node stops', async () => {
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const active = client.acquire();
    client.receive({ type: 'check.state', id: requests[0]!.id, state: 'running', position: 0 });
    const lease = await active;
    const waiting = client.acquire();
    client.stop();
    expect(lease.signal.aborted).toBe(true);
    await expect(waiting).rejects.toThrow('Machine check queue lease was lost.');
  });

  it('rejects an invalid request before sending or retaining it', async () => {
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return false; });
    client.online(true);
    await expect(client.acquire({ label: 'x'.repeat(101) })).rejects.toThrow(/label/);
    expect(requests).toEqual([]);
  });

  it('does not retain a waiter when the transport throws', async () => {
    const client = new CheckClient(() => { throw new Error('transport failed'); });
    client.online(true);
    const agentId = '10000000-0000-4000-8000-000000000003';
    await expect(client.acquire({ agentId })).rejects.toThrow('transport failed');
    expect(client.waiting(agentId)).toBe(false);
  });
});

/* #1060: a connection that drops for a moment takes no lease with it. The node holds its leases for 90 s and claims them
   again once it is back; one that stays away longer loses them, and what runs under them stops. */
describe('node machine check leases across a reconnect', () => {
  const lease = async (client: CheckClient, requests: CheckQueueRequest[]) => {
    const pending = client.acquire({ label: 'part 4' });
    const id = requests.at(-1)!.id;
    client.receive({ type: 'check.state', id, state: 'running', position: 0 });
    return { id, lease: await pending };
  };

  it('keeps a lease through a drop of 10 s and claims it again once back', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const { id, lease: held } = await lease(client, requests);
    client.online(false);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(held.signal.aborted).toBe(false);
    client.online(true);
    expect(requests.at(-1)).toEqual({ type: 'check.acquire', id, label: 'part 4', resume: true });
    client.receive({ type: 'check.state', id, state: 'running', position: 0 });
    await vi.advanceTimersByTimeAsync(120_000);
    expect(held.signal.aborted).toBe(false);
    held.release();
    expect(requests.at(-1)).toEqual({ type: 'check.release', id });
  });

  it('frees on return a lease released while away', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const { id, lease: held } = await lease(client, requests);
    client.online(false);
    held.release();
    expect(requests.at(-1)).not.toEqual({ type: 'check.release', id });
    client.online(true);
    expect(requests.at(-1)).toEqual({ type: 'check.release', id });
    expect(requests.filter(r => r.type === 'check.acquire')).toHaveLength(1);
  });

  it('loses a lease, and stops what runs under it, when the node stays away 90 s', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const { lease: held } = await lease(client, requests);
    client.online(false);
    await vi.advanceTimersByTimeAsync(89_999);
    expect(held.signal.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(held.signal.aborted).toBe(true);
    expect((held.signal.reason as Error).message).toBe('Machine check queue lease was lost.');
  });

  /* #2295: the server restarts for its update, for minutes. A place in its queue holds nothing on the machine, so it is not
     lost with the server: it waits, and is claimed again as a new place once the server is back, as the server that
     comes back knows no lease to resume. */
  it('keeps a place in the queue through a server away for minutes, and claims it again as a new place', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const outcome = { granted: false, failed: null as unknown };
    const pending = client.acquire({ label: 'part 2' }).then(held => { outcome.granted = true; return held; }, error => { outcome.failed = error; });
    const id = requests.at(-1)!.id;
    client.receive({ type: 'check.state', id, state: 'queued', position: 3 });
    client.online(false);
    await vi.advanceTimersByTimeAsync(6 * 60_000);
    expect(outcome).toEqual({ granted: false, failed: null });
    client.online(true);
    expect(requests.at(-1)).toEqual({ type: 'check.acquire', id, label: 'part 2' });
    client.receive({ type: 'check.state', id, state: 'running', position: 0 });
    const held = await pending;
    expect(outcome.granted).toBe(true);
    (held as Awaited<ReturnType<CheckClient['acquire']>>).release();
    expect(requests.at(-1)).toEqual({ type: 'check.release', id });
  });

  it('claims a place again under a new name when the server ended the one it claimed again', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const outcome = { failed: null as unknown };
    const pending = client.acquire({ label: 'part 2' }).catch(error => { outcome.failed = error; });
    const id = requests.at(-1)!.id;
    client.online(false);
    await vi.advanceTimersByTimeAsync(10_000);
    client.online(true);
    expect(requests.at(-1)).toEqual({ type: 'check.acquire', id, label: 'part 2' });
    /* The server had ended that place while the node was away. */
    client.receive({ type: 'check.state', id, state: 'ended', position: 0 });
    expect(outcome.failed).toBeNull();
    const again = requests.at(-1)!;
    expect(again).toMatchObject({ type: 'check.acquire', label: 'part 2' });
    expect(again.id).not.toBe(id);
    expect(client.leaseIds()).toEqual([again.id]);
    client.receive({ type: 'check.state', id: again.id, state: 'running', position: 0 });
    expect(await pending).toMatchObject({ id: again.id });
    /* A place the server ends otherwise, as when its part ended, is lost as before. */
    const other = client.acquire({ label: 'part 3' });
    client.receive({ type: 'check.state', id: requests.at(-1)!.id, state: 'ended', position: 0 });
    await expect(other).rejects.toThrow('Machine check queue lease was lost.');
  });

  it('loses the lease the server ends when the node claims it again', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const { id, lease: held } = await lease(client, requests);
    client.online(false);
    client.online(true);
    client.receive({ type: 'check.state', id, state: 'ended', position: 0 });
    expect(held.signal.aborted).toBe(true);
  });
});

it('retains the active lease, refuses queued and new checks, then recovers after group cleanup', async () => {
  const requests: CheckQueueRequest[] = [];
  const client = new CheckClient(frame => { requests.push(frame); return true; });
  const changed = vi.fn(); client.refusalChanged = changed;
  client.online(true);
  const running = client.acquire();
  const active = requests[0]!.id;
  client.receive({ type: 'check.state', id: active, state: 'running', position: 0 });
  const lease = await running;
  const queued = client.acquire();
  const rejected = expect(queued).rejects.toThrow('still alive');
  client.refuse('Check group 4242 is still alive');
  await rejected;
  await expect(client.acquire()).rejects.toThrow('still alive');
  expect(lease.signal.aborted).toBe(false);
  expect(requests.filter(frame => frame.type === 'check.release').map(frame => frame.id)).not.toContain(active);
  expect(client.refused()).toBe('Check group 4242 is still alive');
  client.refuse(null);
  const next = client.acquire();
  client.receive({ type: 'check.state', id: requests.at(-1)!.id, state: 'running', position: 0 });
  (await next).release(); lease.release();
  expect(changed).toHaveBeenCalledTimes(2);
});

it('keeps checks in line and new ones waiting, none refused, while a check group is still being stopped, and starts them once it is gone (#2450)', async () => {
  const requests: CheckQueueRequest[] = [];
  const client = new CheckClient(frame => { requests.push(frame); return true; });
  client.online(true);
  const running = client.acquire();
  client.receive({ type: 'check.state', id: requests[0]!.id, state: 'running', position: 0 });
  const lease = await running;
  let inLine: CheckLease | null = null, fresh: CheckLease | null = null, refusedWith: unknown = null;
  void client.acquire({ label: 'in line' }).then(got => { inLine = got; }, (err: unknown) => { refusedWith = err; });
  const lined = requests[1]!.id;
  client.receive({ type: 'check.state', id: lined, state: 'queued', position: 1 });
  client.hold([{ reason: 'Check group 4242 has not stopped. New checks wait until its processes are gone.', holds: 'all', wait: true }]);
  void client.acquire({ label: 'new' }).then(got => { fresh = got; }, (err: unknown) => { refusedWith = err; });
  await Promise.resolve();
  expect(requests.map(frame => frame.type), 'the new check waits before it joins the line').toEqual(['check.acquire', 'check.acquire']);
  expect(client.refused(), 'a hold that waits refuses nothing').toBeNull();
  /* The slot comes to the check in line while the group is still being stopped: it keeps the slot and waits to start. */
  lease.release();
  client.receive({ type: 'check.state', id: lined, state: 'running', position: 0 });
  await Promise.resolve();
  expect(inLine).toBeNull();
  expect(client.leaseIds()).toContain(lined);
  client.hold([]);
  await vi.waitFor(() => { expect(inLine).not.toBeNull(); });
  expect(requests.at(-1)).toMatchObject({ type: 'check.acquire', label: 'new' });
  client.receive({ type: 'check.state', id: requests.at(-1)!.id, state: 'running', position: 0 });
  await vi.waitFor(() => { expect(fresh).not.toBeNull(); });
  expect(refusedWith).toBeNull();
});

it('gives up a check waiting for a check group to stop once it is called off, and frees a slot it was granted meanwhile (#2450)', async () => {
  const requests: CheckQueueRequest[] = [];
  const client = new CheckClient(frame => { requests.push(frame); return true; });
  client.online(true);
  const lined = new AbortController(), fresh = new AbortController();
  const inLine = client.acquire({ label: 'in line', signal: lined.signal });
  client.hold([{ reason: 'Check group 4242 has not stopped.', holds: 'all', wait: true }]);
  const waiting = client.acquire({ label: 'new', signal: fresh.signal });
  client.receive({ type: 'check.state', id: requests[0]!.id, state: 'running', position: 0 });
  const gaveUp = expect(inLine).rejects.toThrow('enough');
  lined.abort(new Error('enough'));
  await gaveUp;
  expect(requests.map(frame => frame.type)).toEqual(['check.acquire', 'check.release']);
  const stopped = expect(waiting).rejects.toThrow('no more');
  fresh.abort(new Error('no more'));
  await stopped;
  expect(client.leaseIds()).toEqual([]);
});

/* A slot given back at once while what ran under it still cleans up: its processes are gone, or rest (#2450). */
it('frees a held slot now with why, and finds nothing to give back when what ran under it ends', async () => {
  const requests: CheckQueueRequest[] = [];
  const client = new CheckClient(frame => { requests.push(frame); return true; });
  client.online(true);
  const running = client.acquire();
  client.receive({ type: 'check.state', id: requests[0]!.id, state: 'running', position: 0 });
  const lease = await running;
  client.free(lease.id, 'The processes that held this machine check slot are gone.');
  expect(lease.signal.aborted).toBe(true);
  expect(lease.signal.reason).toBeInstanceOf(SlotFreed);
  expect((lease.signal.reason as Error).message).toBe('The processes that held this machine check slot are gone.');
  expect(client.leaseIds()).toEqual([]);
  lease.release();
  expect(requests.map(frame => frame.type)).toEqual(['check.acquire', 'check.release']);
});

it('lists a pending grant and keeps an aborted running lease listed through cleanup', async () => {
  vi.useFakeTimers();
  onTestFinished(() => { vi.useRealTimers(); });
  const requests: CheckQueueRequest[] = [];
  const failure = new Error('resume failed');
  const client = new CheckClient(frame => {
    requests.push(frame);
    if (frame.type === 'check.acquire' && frame.resume) throw failure;
    return true;
  });
  client.online(true);
  const pending = client.acquire();
  const id = requests[0]!.id;
  expect(client.leaseIds()).toEqual([id]);
  client.receive({ type: 'check.state', id, state: 'running', position: 0 });
  const lease = await pending;
  client.online(false);
  client.online(true);
  expect(lease.signal.reason).toBe(failure);
  expect(client.leaseIds()).toEqual([id]);
  lease.release();
  expect(client.leaseIds()).toEqual([]);
  expect(requests.at(-1)).toEqual({ type: 'check.release', id });
});

it('retries a release on reconnect after its send failed and the offline grace elapsed', async () => {
  vi.useFakeTimers();
  onTestFinished(() => { vi.useRealTimers(); });
  const requests: CheckQueueRequest[] = [];
  let transportReady = true;
  const client = new CheckClient(frame => {
    requests.push(frame);
    if (!transportReady) throw new Error('socket closed before sending');
    return true;
  });
  client.online(true);
  const pending = client.acquire();
  const id = requests[0]!.id;
  client.receive({ type: 'check.state', id, state: 'running', position: 0 });
  const lease = await pending;
  transportReady = false;
  lease.release();
  client.online(false);
  await vi.advanceTimersByTimeAsync(90_000);
  transportReady = true;
  client.online(true);
  expect(requests).toEqual([
    { type: 'check.acquire', id, label: 'Heavy check' },
    { type: 'check.release', id },
    { type: 'check.release', id },
  ]);
  expect(client.leaseIds()).toEqual([]);
});

it('holds back heavy checks alone while only heavy work waits, and lets short checks of named files through (#2374)', async () => {
  const requests: CheckQueueRequest[] = [];
  const client = new CheckClient(frame => { requests.push(frame); return true; });
  client.online(true);
  const heavyQueued = client.acquire({ label: 'run_tests part' });
  const lightQueued = client.acquire({ label: 'vitest', weight: 'light' });
  const rejected = expect(heavyQueued).rejects.toThrow('budget on this machine is spent');
  client.refuse(null, "Hornhoof's disk budget on this machine is spent.");
  await rejected;
  expect(client.refused()).toBe("Hornhoof's disk budget on this machine is spent.");
  await expect(client.acquire()).rejects.toThrow('budget on this machine is spent');
  const light = requests.filter(frame => frame.type === 'check.acquire').at(1)!;
  client.receive({ type: 'check.state', id: light.id, state: 'running', position: 0 });
  (await lightQueued).release();
  client.refuse('The computer\'s own disk is short.', "Hornhoof's disk budget on this machine is spent.");
  await expect(client.acquire({ weight: 'light' })).rejects.toThrow("computer's own disk is short");
  client.refuse(null, null);
  expect(client.refused()).toBeNull();
});

describe('a refusal for one class of check', () => {
  /* A client whose server grants a slot as soon as it is asked, so a check that is not refused never waits for one. */
  const granting = () => {
    const client: CheckClient = new CheckClient(frame => {
      if (frame.type === 'check.acquire') queueMicrotask(() => client.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    client.online(true);
    return client;
  };
  /* What a check came to: the words it was refused with, that it was granted, or that it still waits. */
  const outcome = (check: Promise<{ release(): void }>) => Promise.race([
    check.then(lease => { lease.release(); return 'granted'; }, (error: Error) => error.message),
    new Promise<string>(resolve => setTimeout(() => resolve('waiting'), 100)),
  ]);

  it('holds heavy work and lets a light check go on, while a refusal of every check holds both', async () => {
    const client = granting();
    client.refuse(null, 'Builds wait for disk space.');
    expect(client.refused()).toBe('Builds wait for disk space.');
    expect(client.refused(true)).toBeNull();
    expect(await outcome(client.acquire())).toBe('Builds wait for disk space.');
    expect(await outcome(client.acquire({ light: false }))).toBe('Builds wait for disk space.');
    expect(await outcome(client.acquire({ light: true }))).toBe('granted');
    client.refuse('No check starts now.', 'No check starts now.');
    expect(client.refused(true)).toBe('No check starts now.');
    expect(await outcome(client.acquire({ light: true }))).toBe('No check starts now.');
    expect(await outcome(client.acquire())).toBe('No check starts now.');
  });

  it('refuses with the same words for both when it is given one', () => {
    const client = new CheckClient(() => true);
    client.refuse('Group 7 is alive.');
    expect(client.refused()).toBe('Group 7 is alive.');
    expect(client.refused(true)).toBe('Group 7 is alive.');
  });

  it('rejects queued heavy work when only heavy work is refused, and keeps a queued light check', async () => {
    const requests: CheckQueueRequest[] = [];
    const client = new CheckClient(frame => { requests.push(frame); return true; });
    client.online(true);
    const heavy = outcome(client.acquire()), light = client.acquire({ light: true });
    client.refuse(null, 'Builds wait.');
    expect(await heavy).toBe('Builds wait.');
    client.receive({ type: 'check.state', id: requests.find(frame => frame.type === 'check.acquire' && frame.id !== requests[0]!.id)!.id, state: 'running', position: 0 });
    (await light).release();
  });

  it("keeps a light check apart from one of light weight: a spent budget holds a light check of types that keeps room, and a short disk lets it through, and the other way round for a short check that keeps none (#2083, #2374)", async () => {
    const client = granting();
    client.hold([{ reason: 'The budget is spent.', holds: 'budget' }]);
    expect(await outcome(client.acquire({ light: true, weight: 'heavy' }))).toBe('The budget is spent.');
    expect(await outcome(client.acquire({ light: false, weight: 'light' }))).toBe('granted');
    client.hold([{ reason: 'Builds wait.', holds: 'heavy' }]);
    expect(await outcome(client.acquire({ light: true, weight: 'heavy' }))).toBe('granted');
    expect(await outcome(client.acquire({ light: false, weight: 'light' }))).toBe('Builds wait.');
    client.hold([{ reason: 'Builds wait.', holds: 'heavy' }, { reason: 'The budget is spent.', holds: 'budget' }, { reason: 'Nothing starts.', holds: 'all' }]);
    expect(await outcome(client.acquire({ light: true, weight: 'light' })), 'a check is refused with the first hold that holds it').toBe('Nothing starts.');
    expect(await outcome(client.acquire({ light: true }))).toBe('The budget is spent.');
    expect(client.refused()).toBe('Builds wait.');
    expect(client.refused(true)).toBe('Nothing starts.');
  });

  it('tells a change of either refusal, and none when nothing changed', () => {
    const client = new CheckClient(() => true);
    const changed = vi.fn(); client.refusalChanged = changed;
    client.refuse(null, 'Builds wait.');
    client.refuse(null, 'Builds wait.');
    client.refuse('Nothing starts.', 'Builds wait.');
    client.refuse(null, null);
    expect(changed).toHaveBeenCalledTimes(3);
  });

  it('asks the one that looks after the disk to look again before it refuses, and goes on when that lifted the refusal', async () => {
    const client = granting();
    client.refuse(null, 'Builds wait.');
    const again = vi.fn(async () => { client.refuse(null, null); });
    client.recheckRefusal = again;
    expect(await outcome(client.acquire())).toBe('granted');
    expect(again).toHaveBeenCalledTimes(1);
    expect(await outcome(client.acquire())).toBe('granted');
    expect(again).toHaveBeenCalledTimes(1);
  });

  it('does not ask it for a check that is not refused', async () => {
    const client = granting();
    client.refuse(null, 'Builds wait.');
    const again = vi.fn(async () => {});
    client.recheckRefusal = again;
    expect(await outcome(client.acquire({ light: true }))).toBe('granted');
    expect(again).not.toHaveBeenCalled();
  });

  it('still refuses when looking again changed nothing, and when looking again fails', async () => {
    const client = granting();
    client.refuse(null, 'Builds wait.');
    client.recheckRefusal = async () => {};
    expect(await outcome(client.acquire())).toBe('Builds wait.');
    client.recheckRefusal = async () => { throw new Error('du failed'); };
    expect(await outcome(client.acquire())).toBe('Builds wait.');
  });

  it('refuses all the same once looking again takes longer than it may, and at once when the check is called off', async () => {
    const client = granting();
    client.refuse(null, 'Builds wait.');
    client.recheckRefusal = () => new Promise(() => {});
    client.lookAgainMs = 20;
    expect(await outcome(client.acquire())).toBe('Builds wait.');
    client.lookAgainMs = 60_000;
    const stop = new AbortController();
    const check = outcome(client.acquire({ signal: stop.signal }));
    stop.abort(new Error('Called off.'));
    expect(await check).toBe('Called off.');
  });
});
