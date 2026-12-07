import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DISK_BUDGETS, type Admission, type TaskStates } from '@hornhoof/protocol';
import type { ProgramServerMessage } from '@hornhoof/protocol/program-operator';
import { afterEach, describe, expect, it } from 'vitest';
import { CheckClient } from '../src/check-client.js';
import { setCheckClient, withCheckSlot } from '../src/check-queue.js';
import { CHECK_DISK_RESERVE_BYTES, diskReason, isDiskWord, startDiskCare, takeDiskWord, type DiskWord } from '../src/disk/care.js';
import { HOST_DISK_FILE } from '../src/disk/host.js';
import { DiskLedger, type BudgetChange } from '../src/disk/ledger.js';

const GB = 1_000_000_000;
const folders: string[] = [];
const cares: { stop(): void }[] = [];
afterEach(() => {
  for (const care of cares.splice(0)) care.stop();
  setCheckClient(null);
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});

function care(dir: string, free: () => number, extra: { total?: number; env?: Record<string, string>; readTasks?: () => Promise<TaskStates | null>; shared?: string | null; node?: string; reserveRetryMs?: number; renewMs?: number } = {}) {
  const total = extra.total ?? 100 * GB;
  const started = startDiskCare({
    dir,
    owner: { user: null, home: null },
    env: extra.env ?? { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' },
    checking: () => false,
    log: () => {},
    disk: () => ({ total, free: free() }),
    firstMs: 60_000,
    ...(extra.readTasks ? { readTasks: extra.readTasks } : {}),
    ...(extra.shared !== undefined ? { shared: extra.shared } : {}),
    ...(extra.node ? { node: extra.node } : {}),
    ...(extra.reserveRetryMs ? { reserveRetryMs: extra.reserveRetryMs } : {}),
    ...(extra.renewMs ? { renewMs: extra.renewMs } : {}),
  } as Parameters<typeof startDiskCare>[0]);
  cares.push(started);
  return started;
}

const node = () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-care-')));
  folders.push(dir);
  return dir;
};

describe("a node's disk care", () => {
  it('holds new checks and builds back while the disk is short after cleaning, says why, and gives them back once there is room', async () => {
    const checks = new CheckClient(() => true);
    setCheckClient(checks);
    let free = 5 * GB;
    const disk = care(node(), () => free);
    await disk.pass();
    expect(checks.refused()).toMatch(/short of disk space: 5 GB free, and it needs 20 GB for checks and builds/);
    await expect(checks.acquire()).rejects.toThrow(/short of disk space/);
    free = 50 * GB;
    await disk.pass();
    expect(checks.refused()).toBeNull();
  });

  it('uses one decimal GB unit throughout, accepts 21 GB and 20.4 GB free against a 20 GB threshold, names the 22 GB resume mark in hysteresis, and clears a stale hold on acquire once room is back', async () => {
    const checks = new CheckClient(frame => {
      if (frame.type === 'check.acquire') queueMicrotask(() => checks.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    checks.online(true);
    setCheckClient(checks);

    /* Synthetic 126 GB data disk: 21 GB and 20.4 GB decimal are above 20 GB decimal though below 20 GiB (21.47 GB). */
    let free = 21 * GB;
    const disk = care(node(), () => free, { total: 126 * GB, env: { HORNHOOF_DISK_SHARE: '10', HORNHOOF_DISK_GB: '20' } });
    await disk.pass();
    expect(disk.report()?.low).toBeNull();
    expect(diskReason(disk.report() ?? null)).toBeNull();
    expect(checks.refused()).toBeNull();

    free = 20.4 * GB;
    await disk.pass();
    expect(disk.report()?.low).toBeNull();
    expect(checks.refused()).toBeNull();

    /* Fall below 20 GB, then recover into the 10% hysteresis band (20.4 GB < 22 GB): text names 22 GB, never "20.4 GB free, needs 20 GB". */
    free = 18.5 * GB;
    await disk.pass();
    expect(checks.refused()).toContain('18.5 GB free, and it needs 20 GB');

    free = 20.4 * GB;
    await disk.pass();
    expect(disk.report()?.low).not.toBeNull();
    expect(checks.refused()).toContain('20.4 GB free, and it needs 22 GB');

    /* Disk recovers to 26.9 GB between 10-minute passes: acquiring a check slot rechecks live room and clears the hold immediately. */
    free = 26.9 * GB;
    const lease = await checks.acquire({ label: 'vitest' });
    expect(checks.refused()).toBeNull();
    lease.release();
  });

  it('removes finished task copies before reaching the threshold using fresh open-task numbers and lists the largest copies in the report', async () => {
    const dir = node();
    const git = (cwd: string, ...args: string[]) =>
      execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });
    const origin = join(dir, 'origin.git');
    git(dir, 'init', '-q', '--bare', '-b', 'main', origin);
    const agentId = '11111111-1111-4111-8111-111111111111';
    const agentDir = join(dir, 'work', 'agents', agentId);
    mkdirSync(agentDir, { recursive: true });
    const clone = join(agentDir, 'shop');
    git(agentDir, 'clone', '-q', origin, clone);
    writeFileSync(join(clone, '.gitignore'), 'node_modules/\n');
    git(clone, 'add', '.');
    git(clone, 'commit', '-q', '-m', 'init');
    git(clone, 'push', '-q', 'origin', 'HEAD:main');

    const makeWorktree = (folder: string, branch: string, kb: number, push = true) => {
      const path = join(agentDir, folder);
      git(clone, 'worktree', 'add', '-q', '-b', branch, path, 'origin/main');
      writeFileSync(join(path, `${branch}.txt`), 'work\n');
      git(path, 'add', '.');
      git(path, 'commit', '-q', '-m', branch);
      if (push) git(path, 'push', '-q', 'origin', branch);
      mkdirSync(join(path, 'node_modules', 'pkg'), { recursive: true });
      writeFileSync(join(path, 'node_modules', 'pkg', 'bundle.js'), Buffer.alloc(kb * 1024, 1));
      return path;
    };

    const closedPath = makeWorktree('shop-4', 'task-4', 256);
    const openPath = makeWorktree('shop-5', 'task-5', 512);
    const unpushedClosedPath = makeWorktree('shop-6', 'task-6', 128, false);

    /* Roomy disk (80 GB free of 100 GB, threshold 20 GB), no turn has called noteTasks yet, readTasks supplies fresh company tasks. */
    const disk = care(dir, () => 80 * GB, { readTasks: async () => ({ open: [5], upTo: 6 }) });
    await disk.pass();

    expect(existsSync(closedPath)).toBe(false);
    expect(existsSync(openPath)).toBe(true);
    expect(existsSync(unpushedClosedPath)).toBe(true);
    const report = disk.report() as (ReturnType<typeof disk.report> & { copies?: { agent: string; path: string; task: number | null; bytes: number }[] }) | undefined;
    expect(report?.low).toBeNull();
    expect(report?.copies?.[0]).toMatchObject({ agent: agentId, path: 'shop-5', task: 5 });
    expect(report?.copies?.some(c => c.path === 'shop-4')).toBe(false);
  });

  it('gives the last pass as the report of its load, and none before its first pass', async () => {
    const disk = care(node(), () => 50 * GB);
    expect(disk.report()).toBeUndefined();
    await disk.pass();
    expect(disk.report()).toMatchObject({ total: 100 * GB, free: 50 * GB, threshold: 20 * GB, low: null });
    expect(Object.keys(disk.report()!.parts).sort()).toEqual(['checkTemp', 'recordings', 'workingCopies']);
  });

  it('runs one pass at a time', async () => {
    const disk = care(node(), () => 50 * GB);
    expect(disk.pass()).toBe(disk.pass());
  });

  it('keeps the open tasks a turn named across a restart, and a file that is not one counts as none', () => {
    const dir = node();
    care(dir, () => 50 * GB).noteTasks({ open: [3], upTo: 9 });
    expect(care(dir, () => 50 * GB).tasks()).toEqual({ open: [3], upTo: 9 });
    writeFileSync(join(dir, 'disk-tasks.json'), '{"open":"all"}');
    expect(care(dir, () => 50 * GB).tasks()).toBeNull();
  });

  it('lets checks go when it stops', async () => {
    const checks = new CheckClient(() => true);
    setCheckClient(checks);
    const disk = care(node(), () => 1 * GB);
    await disk.pass();
    expect(checks.refused()).not.toBeNull();
    disk.stop();
    expect(checks.refused()).toBeNull();
  });

  it('includes Docker parts and recent removals from docker-disk.json when the updater has delivered one', async () => {
    const dir = node();
    const at = new Date().toISOString();
    writeFileSync(
      join(dir, 'docker-disk.json'),
      JSON.stringify({
        at,
        parts: { images: 2 * GB, containers: 100, volumes: 4 * GB, buildCache: GB },
        cleaned: [{ part: 'images', bytes: GB, at }],
      }),
    );
    const disk = care(dir, () => 50 * GB);
    await disk.pass();
    expect(disk.report()?.parts).toMatchObject({ images: 2 * GB, containers: 100, volumes: 4 * GB, buildCache: GB });
    expect(disk.report()?.cleaned).toEqual([{ part: 'images', bytes: GB, at }]);
  });
});

describe("a node's care of the machine's disk as a whole (#2374)", () => {
  /* The machine's shared volume, with what the updater measured of the computer's own disk a minute ago. */
  const sharedWith = (host: { total: number; free: number } | null) => {
    const dir = node();
    if (host) writeFileSync(join(dir, HOST_DISK_FILE), JSON.stringify({ at: new Date(Date.now() - 60_000).toISOString(), ...host }));
    return dir;
  };
  const connected = () => {
    const checks = new CheckClient(frame => {
      if (frame.type === 'check.acquire') queueMicrotask(() => checks.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    checks.online(true);
    setCheckClient(checks);
    return checks;
  };

  it("holds back new turns and every check while the computer's disk is under its reserve, though Docker's disk has room (#2367)", async () => {
    const checks = connected();
    const disk = care(node(), () => 560 * GB, { total: 960 * GB, shared: sharedWith({ total: 494_384_795_648, free: 21 * GB }) });
    await disk.pass();
    const machine = disk.report()?.machine;
    expect(machine?.measures.dockerVm).toMatchObject({ state: 'measured', freeBytes: 560 * GB });
    expect(machine?.hostReserveBytes).toBe(24_719_239_782);
    for (const weight of ['turn', 'light', 'heavy'] as const) {
      expect(machine?.admission[weight]).toMatchObject({ status: 'stopped', reasons: [{ code: 'host_reserve', scope: 'host', actualBytes: 21 * GB, thresholdBytes: 24_719_239_782 }] });
    }
    expect(checks.refused()).toContain("The computer's own disk is short: 21 GB free after this write, and Hornhoof keeps 24.8 GB free there.");
    await expect(checks.acquire({ weight: 'light' })).rejects.toThrow("computer's own disk is short");
  });

  it('holds back only heavy work while the shared budget is spent, counting what the other nodes of the machine take', async () => {
    const checks = connected();
    const shared = sharedWith({ total: 500 * GB, free: 200 * GB });
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 10 * GB });
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 11 * GB }, () => ({ turn: { status: 'allowed', reasons: [] }, light: { status: 'allowed', reasons: [] }, heavy: { status: 'allowed', reasons: [] } }));
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    await disk.pass();
    /* What node-b said, and the little node-a's own empty folders take. */
    expect(disk.report()?.machine?.budget.usedBytes).toBeGreaterThanOrEqual(11 * GB);
    expect(disk.report()?.machine?.budget.usedBytes).toBeLessThan(11 * GB + 1_000_000);
    expect(disk.report()?.machine).toMatchObject({ budget: { limitBytes: 10 * GB }, admission: { turn: { status: 'warning' }, light: { status: 'warning' }, heavy: { status: 'stopped' } } });
    expect(checks.refused()).toContain("Hornhoof's disk budget on this machine is spent: 11 GB used or let in, of a budget of 10 GB.");
    await expect(checks.acquire()).rejects.toThrow('budget on this machine is spent');
    (await checks.acquire({ weight: 'light' })).release();
  });

  it('warns and holds nothing back where the computer could not be measured, saying how to put it right', async () => {
    const checks = connected();
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared: null });
    await disk.pass();
    expect(disk.report()?.machine?.admission.turn).toMatchObject({ status: 'warning', reasons: [{ code: 'measure_unavailable', scope: 'host', why: expect.stringContaining('run install.sh again') }] });
    expect(checks.refused()).toBeNull();
  });

  it('lets every check go again once the computer has room past the margin', async () => {
    const checks = connected();
    const shared = sharedWith({ total: 500 * GB, free: 20 * GB });
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared });
    await disk.pass();
    expect(checks.refused()).not.toBeNull();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 26 * GB }));
    await disk.pass();
    expect(checks.refused()).toContain('until 27.5 GB is free');
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 28 * GB }));
    await disk.pass();
    expect(checks.refused()).toBeNull();
    expect(disk.report()?.machine?.admission.turn.status).toBe('allowed');
  });
});

describe("the owner's choice of a machine's disk budget (#2374)", () => {
  it('is kept in the machine\'s book for every installation and counts from the next look on', async () => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared });
    await disk.setBudget({ limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    expect(disk.report()?.machine).toMatchObject({ budget: { limitBytes: 10 * GB }, hostReserveBytes: 30 * GB, heldSince: null });
    expect(await new DiskLedger({ dir: shared }).read()).toMatchObject({ limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
  });

  it("never keeps more than half the computer's disk free for the reserve the owner set, so no word holds every installation for good", async () => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 300 * GB }));
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared });
    await disk.setBudget({ hostReserveBytes: 9_007_199_254_740_991 });
    expect(disk.report()?.machine).toMatchObject({ hostReserveBytes: 250 * GB, admission: { turn: { status: 'allowed' }, heavy: { status: 'allowed' } } });
  });

  it("takes the owner's word from Hornhoof: a budget with the fields given, a new look now, and says when a budget was not kept", async () => {
    const asked: (BudgetChange | 'look')[] = [];
    const lines: string[] = [];
    const fake = {
      setBudget: (change: BudgetChange) => {
        asked.push(change);
        return change.limitBytes === DISK_BUDGETS[1] ? Promise.reject(new Error('the book is locked')) : Promise.resolve();
      },
      pass: () => {
        asked.push('look');
        return Promise.resolve();
      },
    };
    const words: DiskWord[] = [{ type: 'disk.budget', limitBytes: DISK_BUDGETS[0] }, { type: 'disk.measure' }, { type: 'disk.budget', limitBytes: DISK_BUDGETS[1], hostReserveBytes: null }];
    for (const word of words) {
      expect(isDiskWord(word)).toBe(true);
      await takeDiskWord(fake, word, line => lines.push(line));
    }
    expect(asked).toEqual([{ limitBytes: DISK_BUDGETS[0] }, 'look', { limitBytes: DISK_BUDGETS[1], hostReserveBytes: null }]);
    expect(lines).toEqual(['The disk budget could not be kept: the book is locked']);
    const other: ProgramServerMessage = { type: 'jobs.check', jobIds: ['00000000-0000-4000-8000-000000002374'] };
    expect(isDiskWord(other)).toBe(false);
  });

  it('says since when new turns wait, the same while they do', async () => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 10 * GB }));
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared });
    await disk.pass();
    const since = disk.report()?.machine?.heldSince;
    expect(since).toEqual(expect.any(String));
    await disk.pass();
    expect(disk.report()?.machine?.heldSince).toBe(since);
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 100 * GB }));
    await disk.pass();
    expect(disk.report()?.machine?.heldSince).toBeNull();
  });
});

describe("a heavy check's room in the machine's budget (#2374)", () => {
  const ALLOWED: Admission = { status: 'allowed', reasons: [] };
  const allowedAll = () => ({ turn: ALLOWED, light: ALLOWED, heavy: ALLOWED });
  /* A budget of 10 GB of which another installation's node takes 6.5 GB: room for one heavy check's 2 GB at a time. */
  const tight = async () => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 10 * GB });
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 6.5 * GB }, allowedAll);
    return shared;
  };
  const gate = () => {
    let open!: () => void;
    const shut = new Promise<void>(resolve => {
      open = resolve;
    });
    return { shut, open };
  };
  const soon = async (done: () => boolean) => {
    for (let i = 0; i < 200 && !done(); i++) await new Promise(resolve => setTimeout(resolve, 10));
    expect(done()).toBe(true);
  };
  const reserved = async (shared: string) => (await new DiskLedger({ dir: shared }).read()).entries.map(e => e.bytes);
  const connected = () => {
    const checks = new CheckClient(frame => {
      if (frame.type === 'check.acquire') queueMicrotask(() => checks.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    checks.online(true);
    setCheckClient(checks);
  };

  it('keeps 2 GB for each heavy check while it runs: a second waits where only one fits, and starts once the first ends', async () => {
    connected();
    const shared = await tight();
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', reserveRetryMs: 10 });
    await disk.pass();
    expect(CHECK_DISK_RESERVE_BYTES).toBe(2 * GB);
    const first = gate();
    const started: string[] = [];
    const one = withCheckSlot(async () => {
      started.push('one');
      await first.shut;
    }, { label: 'part one' });
    await soon(() => started.includes('one'));
    expect(await reserved(shared)).toEqual([2 * GB]);
    const two = withCheckSlot(async () => {
      started.push('two');
    }, { label: 'part two' });
    await new Promise(resolve => setTimeout(resolve, 150));
    expect(started, 'the second heavy check waits for room').toEqual(['one']);
    /* A short check of named files keeps nothing and does not wait. */
    await withCheckSlot(async () => {
      started.push('light');
    }, { label: 'vitest', weight: 'light' });
    expect(started).toEqual(['one', 'light']);
    first.open();
    await one;
    await two;
    expect(started).toEqual(['one', 'light', 'two']);
    expect(await reserved(shared)).toEqual([]);
  });

  it('keeps a second heavy check waiting through a pass of the node, which does not take its wait for a spent budget', async () => {
    connected();
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 10 * GB });
    /* Another installation's node takes 7.5 GB: with one heavy check's 2 GB the book holds 9.5 GB, inside the budget of 10
       but over the 9 that would let a held budget go. */
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 7.5 * GB }, allowedAll);
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', reserveRetryMs: 10 });
    await disk.pass();
    const first = gate();
    const started: string[] = [];
    const one = withCheckSlot(async () => {
      started.push('one');
      await first.shut;
    }, { label: 'part one' });
    await soon(() => started.includes('one'));
    let refused: unknown = null;
    const two = withCheckSlot(async () => {
      started.push('two');
    }, { label: 'part two' }).catch((err: unknown) => {
      refused = err;
    });
    await new Promise(resolve => setTimeout(resolve, 50));
    await disk.pass();
    expect(disk.report()?.machine?.admission.heavy.status, 'the budget is not spent: 9.5 of 10 GB').toBe('allowed');
    await new Promise(resolve => setTimeout(resolve, 50));
    first.open();
    await one;
    await two;
    expect(refused, 'the second heavy check waited for room').toBeNull();
    expect(started).toEqual(['one', 'two']);
    disk.stop();
  });

  it("sees what a node of another installation on the same book keeps, and waits for it", async () => {
    const shared = await tight();
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', reserveRetryMs: 10 });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', reserveRetryMs: 10 });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    let gotB = false;
    const waiting = b.reserve().then(release => {
      gotB = true;
      return release;
    });
    await new Promise(resolve => setTimeout(resolve, 150));
    expect(gotB).toBe(false);
    giveBack();
    (await waiting)();
    expect(gotB).toBe(true);
  });

  it('keeps the room under a lease it renews while the check runs, which gives it back half an hour after a check that was cut off', async () => {
    const shared = await tight();
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', renewMs: 20 });
    await disk.pass();
    await disk.reserve();
    const [entry] = (await new DiskLedger({ dir: shared }).read()).entries;
    await new Promise(resolve => setTimeout(resolve, 120));
    const [renewed] = (await new DiskLedger({ dir: shared }).read()).entries;
    expect(Date.parse(renewed!.leaseUntil)).toBeGreaterThan(Date.parse(entry!.leaseUntil));
    disk.stop();
    /* The node stopped without giving it back: 31 minutes on, the book holds none of it. */
    const later = new DiskLedger({ dir: shared, now: () => new Date(Date.now() + 31 * 60_000) });
    expect((await later.read()).entries).toEqual([]);
  });
});
