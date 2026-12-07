import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DISK_BUDGETS, DISK_MEASURE_VALID_MS, type Admission, type CheckQueueRequest, type TaskStates } from '@hornhoof/protocol';
import type { ProgramServerMessage } from '@hornhoof/protocol/program-operator';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { WebSocketServer } from 'ws';
import { CheckClient } from '../src/check-client.js';
import { setCheckClient, suspendCheckSlots, withCheckSlot } from '../src/check-queue.js';
import { CHECK_DISK_RESERVE_BYTES, DISK_PASS_MS, diskReason, isDiskWord, startDiskCare, takeDiskWord, type DiskWord } from '../src/disk/care.js';
import { HOST_DISK_FILE } from '../src/disk/host.js';
import { DiskLedger, type BudgetChange, type LedgerState } from '../src/disk/ledger.js';
import { OWNER_FILE } from '../src/disk/leftovers.js';
import { nodeIdentity } from '../src/keys.js';
import { runNode } from '../src/main.js';
import type { ProviderAdapter } from '../src/runner.js';
import { writeState } from '../src/state.js';
import { eventually } from '../../../test-support/eventually.mjs';
import { testPort } from '../../../test-support/ports.mjs';

const GB = 1_000_000_000;
const folders: string[] = [];
const cares: { stop(): void }[] = [];
afterEach(() => {
  for (const care of cares.splice(0)) care.stop();
  setCheckClient(null);
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});

/* The temporary folder of a care is a folder of its own, never the machine's. */
function care(dir: string, free: () => number, extra: { total?: number; env?: Record<string, string>; readTasks?: () => Promise<TaskStates | null> } & Partial<Parameters<typeof startDiskCare>[0]> = {}) {
  const { total = 100 * GB, env = { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' }, ...more } = extra;
  const started = startDiskCare({ dir, tmp: join(dir, 'os-tmp'), owner: { user: null, home: null }, env, checking: () => false, log: () => {}, disk: () => ({ total, free: free() }), firstMs: 60_000, ...more });
  cares.push(started);
  return started;
}

/* A client whose server grants every slot at once, as the checks of an agent's turn get theirs. */
function granting(): CheckClient {
  const checks: CheckClient = new CheckClient((frame: CheckQueueRequest) => {
    if (frame.type === 'check.acquire') queueMicrotask(() => checks.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
    return true;
  });
  checks.online(true);
  setCheckClient(checks);
  return checks;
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
    expect(checks.refused()).toMatch(/short of disk space: it has 5 of the 22 GB free that builds and browser runs wait for/);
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
    expect(checks.refused()).toContain('it has 18.5 of the 22 GB free');

    free = 20.4 * GB;
    await disk.pass();
    expect(disk.report()?.low).not.toBeNull();
    expect(checks.refused()).toContain('it has 20.4 of the 22 GB free');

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

  it('holds the checks of types, style and tests back below a few GB only, and builds and browser runs below their level', async () => {
    const checks = granting();
    let free = 19 * GB;
    const disk = care(node(), () => free);
    await disk.pass();
    (await checks.acquire({ light: true })).release();
    await expect(checks.acquire()).rejects.toThrow(/short of disk space/);
    await expect(checks.acquire({ light: false })).rejects.toThrow(/short of disk space/);
    free = 2 * GB;
    await disk.pass();
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out of disk space/);
    await expect(checks.acquire()).rejects.toThrow(/nearly out of disk space|short of disk space/);
    free = 50 * GB;
    await disk.pass();
    (await checks.acquire({ light: true })).release();
    (await checks.acquire()).release();
  });

  it('takes a light check at 21.8 GB free on a disk that waits for 22 for heavy work, and says what heavy work waits for', async () => {
    const checks = granting();
    let free = 19 * GB;
    const disk = care(node(), () => free);
    await disk.pass();
    free = 21.8 * GB;
    await disk.pass();
    (await checks.acquire({ light: true })).release();
    await expect(checks.acquire()).rejects.toThrow('it has 21.8 of the 22 GB free that builds and browser runs wait for');
    free = 22 * GB;
    await disk.pass();
    expect(checks.refused()).toBeNull();
    (await checks.acquire()).release();
  });

  it('refuses a light check only below its floor, keeps refusing until a tenth above it, and names that level and the space it has', async () => {
    const checks = granting();
    let free = 5 * GB;
    const disk = care(node(), () => free);
    await disk.pass();
    expect(checks.refused(true)).toBeNull();
    free = 2.9 * GB;
    await disk.pass();
    /* It waits for a tenth above its floor, and says so from the first: 3.3 GB, not the 3 GB it fell under. */
    expect(checks.refused(true)).toBe('This machine is nearly out of disk space: it has 2.9 of the 3.3 GB free that types, style and test checks wait for. It takes no check until it has room again; turns go on.');
    free = 3.2 * GB;
    await disk.pass();
    expect(checks.refused(true)).toMatch(/it has 3\.2 of the 3\.3 GB free that types, style and test checks wait for/);
    await expect(checks.acquire({ light: true })).rejects.toThrow(/it has 3\.2 of the 3\.3 GB free/);
    free = 3.4 * GB;
    await disk.pass();
    expect(checks.refused(true)).toBeNull();
    (await checks.acquire({ light: true })).release();
  });

  it('names the space it has and the level it waits for in decimal GB alone, the unit said once, for a light check and for heavy work', async () => {
    const checks = granting();
    const disk = care(node(), () => 1.5 * GB);
    await disk.pass();
    for (const words of [checks.refused(true), checks.refused()]) {
      expect(words).toMatch(/it has 1\.5 of the \d+(\.\d)? GB free that /);
      expect(words!.match(/\bGB\b/g)).toHaveLength(1);
      expect(words).not.toMatch(/GiB/);
    }
  });

  it('says, once not even a light check has room, that types, style and test checks wait too, and not that they go on', async () => {
    const checks = granting();
    const disk = care(node(), () => 2 * GB);
    await disk.pass();
    expect(checks.refused()).toMatch(/short of disk space: it has 2 of the 22 GB free that builds and browser runs wait for/);
    expect(checks.refused()).toMatch(/types, style and test checks wait for room too/);
    expect(checks.refused()).not.toMatch(/checks and turns go on/);
    expect(diskReason(disk.report() ?? null)).toMatch(/types, style and test checks and turns go on/);
  });

  it('keeps what a stuck check group refuses for every class, beside what the disk holds', async () => {
    const checks = granting();
    const disk = care(node(), () => 19 * GB);
    await disk.pass();
    suspendCheckSlots(777, 'Check group 777 has not stopped.');
    await expect(checks.acquire({ light: true })).rejects.toThrow('Check group 777 has not stopped.');
    suspendCheckSlots(777, null);
    (await checks.acquire({ light: true })).release();
    await expect(checks.acquire()).rejects.toThrow(/short of disk space/);
  });

  it('reads the disk again and goes on with a refusal it lifted, once a pass ends or a check meets it', async () => {
    const checks = granting();
    let free = 2 * GB;
    const disk = care(node(), () => free, { settleMs: 0 });
    await disk.pass();
    free = 50 * GB;
    (await checks.acquire({ light: true })).release();
    expect(checks.refused(true)).toBeNull();
  });

  /* The temporary folder of the machine, as the tests of this repository leave it after a run that was killed. */
  const OLD = 5 * 60 * 60_000;
  /* The machine's processes as the care reads them: this one, a test runner, and whichever hold the folders named, and nothing
     else, so what runs on the machine that runs the test, and what of it cannot be read, never decides what it says. */
  const STARTED = '4242';
  function processes(dir: string, held: string[] = []): string {
    const proc = join(dir, 'proc');
    const fake = (pid: number, cmdline: string) => {
      mkdirSync(join(proc, String(pid), 'fd'), { recursive: true });
      writeFileSync(join(proc, String(pid), 'cmdline'), `${cmdline}\0`);
      writeFileSync(join(proc, String(pid), 'environ'), '');
      writeFileSync(join(proc, String(pid), 'stat'), `${pid} (node) S 1 1 1 0 0 0 0 0 0 0 0 0 0 0 20 0 1 0 ${STARTED} 0 0`);
    };
    fake(process.pid, 'node\0vitest\0run');
    if (held.length) fake(process.pid + 1, 'node');
    held.forEach((folder, i) => symlinkSync(folder, join(proc, String(process.pid + 1), 'fd', String(i))));
    return proc;
  }
  function leftover(tmp: string, name: string, ageMs: number, owner?: string): string {
    const made = join(tmp, name);
    mkdirSync(made, { recursive: true });
    writeFileSync(join(made, 'migrated.tar'), Buffer.alloc(1024 * 1024, 7));
    if (owner !== undefined) writeFileSync(join(made, OWNER_FILE), owner);
    const at = new Date(Date.now() - ageMs);
    utimesSync(made, at, at);
    return made;
  }

  it.runIf(process.platform === 'linux')('removes the leftovers of test runs that nothing holds before it refuses a check, keeps what lives, and decides again', async () => {
    const dir = node(), tmp = join(dir, 'os-tmp');
    mkdirSync(tmp);
    const checks = granting();
    let appeared = false, stale = '';
    const free = () => (2 + (appeared && !existsSync(stale) ? 10 : 0)) * GB;
    let clock = Date.now();
    const disk = care(dir, free, { now: () => new Date(clock), proc: processes(dir) });
    await disk.pass();
    expect(checks.refused(true)).toMatch(/it has 2 of the 3\.3 GB free/);
    const dead = 4_000_000;
    stale = leftover(tmp, 'hh-test-db-AbCd12', OLD);
    const gone = leftover(tmp, 'hh-installs-ZzZz99', 60_000, `${dead} 1`);
    const live = leftover(tmp, 'hh-test-initdb-LiVe12', OLD, `${process.pid} ${STARTED}`);
    const young = leftover(tmp, 'hh-test-db-YoUnG1', 60_000);
    const other = leftover(tmp, 'keep-me-AbCd12', OLD);
    const target = join(dir, 'precious');
    mkdirSync(target); writeFileSync(join(target, 'data'), 'keep');
    symlinkSync(target, join(tmp, 'hh-test-db-LnK123'));
    appeared = true;
    clock += 60_000;
    (await checks.acquire({ light: true })).release();
    expect([stale, gone].map(made => existsSync(made))).toEqual([false, false]);
    expect([live, young, other, join(target, 'data')].map(made => existsSync(made))).toEqual([true, true, true, true]);
    expect(checks.refused(true)).toBeNull();
    expect(Object.keys(disk.report()!.parts).sort()).toEqual(['checkTemp', 'recordings', 'workingCopies']);
    expect(disk.report()!.cleaned[0]).toMatchObject({ part: 'checkTemp' });
    expect(disk.report()!.cleaned[0]!.bytes).toBeGreaterThanOrEqual(2 * 1024 * 1024);
  });

  it.runIf(process.platform === 'linux')('reads the processes where it is told to, and keeps what one of them has open, so the check is refused as it was', async () => {
    const dir = node(), tmp = join(dir, 'os-tmp');
    mkdirSync(tmp);
    const checks = granting();
    const held = leftover(tmp, 'hh-test-db-HeLd12', OLD);
    let clock = Date.now();
    const disk = care(dir, () => (2 + (existsSync(held) ? 0 : 10)) * GB, { now: () => new Date(clock), proc: processes(dir, [held]) });
    await disk.pass();
    clock += 60_000;
    await expect(checks.acquire({ light: true })).rejects.toThrow(/it has 2 of the 3\.3 GB free/);
    expect(existsSync(held)).toBe(true);
  });

  it('refuses with the level and the space it has when cleaning freed nothing', async () => {
    const dir = node();
    mkdirSync(join(dir, 'os-tmp'));
    const checks = granting();
    const disk = care(dir, () => 2 * GB, { settleMs: 0 });
    await disk.pass();
    await expect(checks.acquire({ light: true })).rejects.toThrow('it has 2 of the 3.3 GB free that types, style and test checks wait for');
  });

  it.runIf(process.platform === 'linux')("looks again before the room a light check of types keeps in the machine's budget is refused, so what test runs left goes first and the check goes on with its room (#2083 inside #2374)", async () => {
    const dir = node(), tmp = join(dir, 'os-tmp');
    mkdirSync(tmp);
    granting();
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 20 * GB });
    /* Docker's disk has 4.5 GB free: over the 3.3 GB a light check waits for, not with the 2 GB its room in the budget takes;
       a test run left 10 GB of it, which appears after the last pass. */
    let appeared = false, stale = '';
    let clock = Date.now();
    const disk = care(dir, () => (4.5 + (appeared && !existsSync(stale) ? 10 : 0)) * GB, { shared, node: 'node-a', now: () => new Date(clock), proc: processes(dir) });
    await disk.pass();
    stale = leftover(tmp, 'hh-test-db-AbCd12', OLD);
    appeared = true;
    clock += 60_000;
    const kept = await withCheckSlot(async () => (await new DiskLedger({ dir: shared }).read()).entries.map(e => e.bytes), { label: 'tsc', light: true });
    expect(existsSync(stale), 'the leftover of a test run goes before the room is refused').toBe(false);
    expect(kept, 'the light check keeps its room in the budget while it runs').toEqual([CHECK_DISK_RESERVE_BYTES]);
  });

  it('refuses the room of a light check with the free space and the level it waits for, once a look freed nothing (#2083 inside #2374)', async () => {
    const dir = node();
    mkdirSync(join(dir, 'os-tmp'));
    granting();
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 20 * GB });
    const disk = care(dir, () => 4.5 * GB, { shared, node: 'node-a', settleMs: 0 });
    await disk.pass();
    await expect(withCheckSlot(async () => {}, { label: 'tsc', light: true })).rejects.toThrow(/Docker's disk is short: 2\.5 GB free after this write/);
    expect((await new DiskLedger({ dir: shared }).read()).entries, 'a refused check keeps no room').toEqual([]);
  });

  it('looks again at most once in the time it is given, so many refused checks do not read the disk each time', async () => {
    const dir = node();
    const checks = granting();
    let clock = Date.now();
    const disk = care(dir, () => 2 * GB, { now: () => new Date(clock), settleMs: 30_000 });
    await disk.pass();
    const passed = disk.report();
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out/);
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out/);
    expect(disk.report()).toBe(passed);
    clock += 31_000;
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out/);
    const looked = disk.report();
    expect(looked).not.toBe(passed);
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out/);
    expect(disk.report()).toBe(looked);
  });

  it('shares a look that is under way, and a pass that is, among the checks that meet a refusal together', async () => {
    const disk = care(node(), () => 2 * GB, { settleMs: 0 });
    await disk.pass();
    const look = disk.settle();
    expect(disk.settle()).toBe(look);
    expect(disk.pass()).not.toBe(look);
    await look;
  });

  it('gives a check that meets a refusal the full pass that is under way, which does not end before it is done', async () => {
    const disk = care(node(), () => 2 * GB, { settleMs: 0 });
    const full = disk.pass();
    expect(disk.settle()).toBe(full);
    await full;
    expect(disk.settle()).not.toBe(full);
  });

  it('does not clean or read again for a check refused by a stuck check group while the disk has room', async () => {
    const checks = granting();
    let reads = 0;
    const disk = care(node(), () => { reads++; return 50 * GB; }, { settleMs: 0 });
    await disk.pass();
    const passed = disk.report(), readsAfter = reads;
    suspendCheckSlots(777, 'Check group 777 has not stopped.');
    await expect(checks.acquire({ light: true })).rejects.toThrow('Check group 777 has not stopped.');
    expect(disk.report()).toBe(passed);
    expect(reads).toBe(readsAfter);
  });

  it('still looks for a check it refuses when the disk cannot be read for the moment, and refuses it as it was', async () => {
    const checks = granting();
    let readable = true, free = 2 * GB;
    const disk = care(node(), () => { if (!readable) throw new Error('statfs failed'); return free; }, { settleMs: 0 });
    await disk.pass();
    readable = false;
    await expect(checks.acquire({ light: true })).rejects.toThrow(/nearly out of disk space/);
    readable = true;
    free = 50 * GB;
    (await checks.acquire({ light: true })).release();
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
  const useControlledTimers = (withDate = false) => {
    vi.useFakeTimers({ toFake: withDate ? ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] : ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    onTestFinished(() => {
      vi.useRealTimers();
    });
  };
  const reserved = async (shared: string) => (await new DiskLedger({ dir: shared }).read()).entries.map(e => e.bytes);
  /* The book read while the clock is the test's: a lock a write that ends holds is waited for in the steps of the clock the
     test moves. */
  const bookNow = async (shared: string) => {
    let read: LedgerState | undefined;
    let failed: unknown;
    const reading = new DiskLedger({ dir: shared }).read().then(
      state => (read = state),
      (err: unknown) => (failed = err ?? new Error('unreadable')),
    );
    while (!read && !failed) await vi.advanceTimersByTimeAsync(5);
    await reading;
    if (failed) throw failed;
    return read!;
  };
  /* Every write the book let in is over and waits for its node to measure it (#2393, F2). */
  const writesEnded = async (shared: string) => (await bookNow(shared)).entries.every(entry => entry.doneAt);
  const connected = () => {
    const checks = new CheckClient(frame => {
      if (frame.type === 'check.acquire') queueMicrotask(() => checks.receive({ type: 'check.state', id: frame.id, state: 'running', position: 0 }));
      return true;
    });
    checks.online(true);
    setCheckClient(checks);
  };

  it('keeps 2 GB for each heavy check while it runs: a second waits where only one fits, and starts once the first ends', async () => {
    useControlledTimers();
    connected();
    const shared = await tight();
    const lines: string[] = [];
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', log: line => lines.push(line) });
    await disk.pass();
    expect(CHECK_DISK_RESERVE_BYTES).toBe(2 * GB);
    const first = gate();
    const started: string[] = [];
    const one = withCheckSlot(async () => {
      started.push('one');
      await first.shut;
    }, { label: 'part one' });
    await eventually(() => started.includes('one'));
    expect(await reserved(shared)).toEqual([2 * GB]);
    const two = withCheckSlot(async () => {
      started.push('two');
    }, { label: 'part two' });
    await eventually(() => lines.some(line => line.includes('waits for room')));
    expect(started, 'the second heavy check waits for room').toEqual(['one']);
    /* A short check of named files keeps nothing and does not wait. */
    await withCheckSlot(async () => {
      started.push('light');
    }, { label: 'vitest', weight: 'light' });
    expect(started).toEqual(['one', 'light']);
    first.open();
    await one;
    await eventually(() => writesEnded(shared));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(started, 'what the first wrote stays in the book until the node measures its folders (#2393, F2)').toEqual(['one', 'light']);
    await disk.pass();
    await vi.advanceTimersByTimeAsync(5_000);
    await two;
    expect(started).toEqual(['one', 'light', 'two']);
    await eventually(() => writesEnded(shared));
    await disk.pass();
    expect((await bookNow(shared)).entries).toEqual([]);
  });

  it('keeps a second heavy check waiting through a pass of the node, which does not take its wait for a spent budget', async () => {
    useControlledTimers();
    connected();
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 10 * GB });
    /* Another installation's node takes 7.5 GB: with one heavy check's 2 GB the book holds 9.5 GB, inside the budget of 10
       but over the 9 that would let a held budget go. */
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 7.5 * GB }, allowedAll);
    const lines: string[] = [];
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', log: line => lines.push(line) });
    await disk.pass();
    const first = gate();
    const started: string[] = [];
    const one = withCheckSlot(async () => {
      started.push('one');
      await first.shut;
    }, { label: 'part one' });
    await eventually(() => started.includes('one'));
    let refused: unknown = null;
    const two = withCheckSlot(async () => {
      started.push('two');
    }, { label: 'part two' }).catch((err: unknown) => {
      refused = err;
    });
    await eventually(() => lines.some(line => line.includes('waits for room')));
    await disk.pass();
    expect(disk.report()?.machine?.admission.heavy.status, 'the budget is not spent: 9.5 of 10 GB').toBe('allowed');
    await vi.advanceTimersByTimeAsync(5_000);
    expect(refused).toBeNull();
    expect(started).toEqual(['one']);
    first.open();
    await one;
    await eventually(() => writesEnded(shared));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(started, 'what the first wrote stays in the book until the node measures its folders (#2393, F2)').toEqual(['one']);
    await disk.pass();
    await vi.advanceTimersByTimeAsync(5_000);
    await two;
    expect(refused, 'the second heavy check waited for room').toBeNull();
    expect(started).toEqual(['one', 'two']);
    disk.stop();
  });

  it("sees what a node of another installation on the same book keeps, and waits for it", async () => {
    useControlledTimers();
    const shared = await tight();
    const lines: string[] = [];
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    let gotB = false;
    const waiting = b.reserve().then(release => {
      gotB = true;
      return release;
    });
    await eventually(() => lines.some(line => line.includes('waits for room')));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(gotB).toBe(false);
    giveBack();
    await eventually(() => writesEnded(shared));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(gotB, "what node-a's check wrote stays in the book until node-a measures its folders (#2393, F2)").toBe(false);
    await a.pass();
    await vi.advanceTimersByTimeAsync(5_000);
    (await waiting)();
    expect(gotB).toBe(true);
  });

  /* Two installations ask at one measure of the computer's disk, 17 GB free over a reserve of 15 GB (#2429). */
  const nearReserve = (free: number, at = new Date()) => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: at.toISOString(), total: 100 * GB, free }));
    return shared;
  };
  const reserving = (disk: ReturnType<typeof care>) => {
    const ask = { got: false, refused: null as string | null, release: Promise.resolve(() => {}) };
    ask.release = disk.reserve().then(
      release => { ask.got = true; return release; },
      (err: unknown) => { ask.refused = err instanceof Error ? err.message : String(err); return () => {}; },
    );
    return ask;
  };

  it("lets two installations in at one measure of the computer's disk no further than its reserve: the second waits for the first, and a measure taken after it ended counts it once (#2429)", async () => {
    useControlledTimers();
    const shared = nearReserve(17 * GB);
    const lines: string[] = [];
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    const second = reserving(b);
    await vi.advanceTimersByTimeAsync(100);
    expect(second.got, "17 GB less node-a's 2 GB and these 2 GB leave 13 GB, under the reserve").toBe(false);
    await eventually(() => lines.some(line => line.includes('waits for room')));
    expect(lines.find(line => line.includes('waits for room'))).toContain("13 GB free after this write, and Hornhoof keeps 15 GB free there");

    /* node-a's check writes its 2 GB and ends, and node-a measures its folders: the computer's disk is not measured again,
       so the write still counts against that measure. */
    giveBack();
    await eventually(() => writesEnded(shared));
    await a.pass();
    expect((await bookNow(shared)).entries).toEqual([]);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(second.got).toBe(false);
    expect(second.refused).toBeNull();

    /* The updater measures again after the write, finding room it freed meanwhile: the write is in that measure, and is not
       taken from it twice. */
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(Date.now() + 1_000).toISOString(), total: 100 * GB, free: 17 * GB }));
    await vi.advanceTimersByTimeAsync(5_000);
    await eventually(() => second.got);
    (await second.release)();
  });

  it("refuses the second installation with the reserve once a fresh measure shows the first write took the room, as on stand v3.15: the first is let in, the second waits (#2429)", async () => {
    useControlledTimers();
    const shared = nearReserve(17 * GB);
    const lines: string[] = [];
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    const second = reserving(b);
    await eventually(() => lines.some(line => line.includes('waits for room')));
    expect(second.refused).toBeNull();
    /* node-a's check writes its 2 GB and ends; the updater's next measure finds them gone from the disk. */
    giveBack();
    await eventually(() => writesEnded(shared));
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(Date.now() + 1_000).toISOString(), total: 100 * GB, free: 15 * GB }));
    await vi.advanceTimersByTimeAsync(5_000);
    await eventually(() => second.refused !== null);
    expect(second.refused).toContain("13 GB free after this write, and Hornhoof keeps 15 GB free there");
    expect(second.got).toBe(false);
  });

  it("ends the wait at once when a fresh measure leaves no room even without the other write, which still goes on (#2429)", async () => {
    useControlledTimers();
    const shared = nearReserve(17 * GB);
    const lines: string[] = [];
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    const second = reserving(b);
    await eventually(() => lines.some(line => line.includes('waits for room')));
    /* node-a's check has written its 2 GB and goes on: the next measure finds 15 GB free. */
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(Date.now() + 1_000).toISOString(), total: 100 * GB, free: 15 * GB }));
    await vi.advanceTimersByTimeAsync(5_000);
    await eventually(() => second.refused !== null);
    expect(second.refused, 'a write that goes on counts whole, as a measure may hold only part of it').toContain("11 GB free after this write, and Hornhoof keeps 15 GB free there");
    expect(second.got).toBe(false);
    giveBack();
  });

  it("ends the wait once the measure it waits on is too old to count, though no fresh one came and the other write goes on (#2429)", async () => {
    useControlledTimers(true);
    const taken = new Date();
    const shared = nearReserve(17 * GB, taken);
    const lines: string[] = [];
    const a = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    const second = reserving(b);
    await eventually(() => lines.some(line => line.includes('waits for room')));
    let waited = 0;
    while (!second.got && Date.now() - taken.getTime() < DISK_MEASURE_VALID_MS + 60_000) {
      await vi.advanceTimersByTimeAsync(5_000);
      if (!second.got) waited = Date.now() - taken.getTime();
    }
    expect(second.got, 'a measure past its 15 minutes only warns, as it did before').toBe(true);
    expect(waited, 'it waits while the measure counts, to the last of its asks before it is too old').toBeGreaterThanOrEqual(DISK_MEASURE_VALID_MS - 5_000);
    expect(second.refused).toBeNull();
    (await second.release)();
    giveBack();
  });

  it("keeps Docker's disk to its line the same way when two installations ask at one measure of it (#2429)", async () => {
    useControlledTimers();
    /* Docker's disk, measured by each node at its pass, 23 GB free over a line of 20 GB: one 2 GB write fits, two do not. */
    const shared = nearReserve(200 * GB);
    const lines: string[] = [];
    const a = care(node(), () => 23 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const b = care(node(), () => 23 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await a.pass();
    await b.pass();
    const giveBack = await a.reserve();
    const second = reserving(b);
    await vi.advanceTimersByTimeAsync(100);
    expect(second.got, "23 GB less node-a's 2 GB and these 2 GB leave 19 GB, under Docker's line of 20 GB").toBe(false);
    await eventually(() => lines.some(line => line.includes('waits for room')));
    expect(lines.find(line => line.includes('waits for room'))).toContain("Docker's disk is short: 19 GB free after this write");
    giveBack();
  });

  it("starts a heavy check that waits for the room another node's check took no later than an interval after that check ends, measuring that node's folders out of turn without cleaning them or moving its place among the walks (#2393, F2)", async () => {
    useControlledTimers(true);
    const shared = await tight();
    const lines: string[] = [];
    const dirA = node();
    const a = care(dirA, () => 500 * GB, { total: 960 * GB, shared, node: 'node-a' });
    const c = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-c', log: line => lines.push(line) });
    await c.pass();
    await a.pass();
    const walkedA = (await bookNow(shared)).passes['node-a']!.walked;
    const giveBack = await a.reserve();
    let gotC = false;
    const waiting = c.reserve().then(release => {
      gotC = true;
      return release;
    });
    await eventually(() => lines.some(line => line.includes('waits for room')));
    /* What node-a's check left in its run folder, which a walk of node-a would clean and a measure leaves. */
    mkdirSync(join(dirA, 'runs', 'left'), { recursive: true });
    writeFileSync(join(dirA, 'runs', 'left', 'out.log'), 'x');
    giveBack();
    await eventually(() => writesEnded(shared));
    const ended = Date.now();
    while (!gotC && Date.now() - ended < 2 * DISK_PASS_MS) await vi.advanceTimersByTimeAsync(5_000);
    expect(gotC).toBe(true);
    expect(Date.now() - ended, 'within an interval, and the five seconds of its next ask').toBeLessThanOrEqual(DISK_PASS_MS + 5_000);
    expect(existsSync(join(dirA, 'runs', 'left', 'out.log')), 'the measure cleaned nothing').toBe(true);
    expect((await bookNow(shared)).passes['node-a']!.walked, "node-a's place among the walks stays").toBe(walkedA);
    (await waiting)();
    a.stop();
    c.stop();
  });

  it('keeps the room under a lease it renews while the check runs, which gives it back half an hour after a check that was cut off', async () => {
    useControlledTimers(true);
    const shared = await tight();
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', everyMs: 60 * 60_000 } as Parameters<typeof care>[2]);
    await disk.pass();
    await disk.reserve();
    const [entry] = (await new DiskLedger({ dir: shared }).read()).entries;
    await vi.advanceTimersByTimeAsync(DISK_PASS_MS);
    const [renewed] = (await new DiskLedger({ dir: shared }).read()).entries;
    expect(Date.parse(renewed!.leaseUntil)).toBeGreaterThan(Date.parse(entry!.leaseUntil));
    disk.stop();
    /* The node stopped without giving it back: 31 minutes on, the book holds none of it. */
    const later = new DiskLedger({ dir: shared, now: () => new Date(Date.now() + 31 * 60_000) });
    expect((await later.read()).entries).toEqual([]);
  });

  it('refuses a heavy check right away when its 2 GB does not fit with no active reservation to wait for, or when a fresh host measure drops below reserve between passes, and cleans up abort listeners after waiting', async () => {
    useControlledTimers();
    connected();
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).setBudget({ limitBytes: 10 * GB });
    /* 8.5 GB persistent use leaves 1.5 GB under the 10 GB budget: decide() (0 B) allows, but a 2 GB heavy check cannot fit and nothing is reserved to wait on. */
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 8.5 * GB }, allowedAll);
    const lines: string[] = [];
    const disk = care(node(), () => 500 * GB, { total: 960 * GB, shared, node: 'node-a', log: line => lines.push(line) });
    await disk.pass();
    expect(disk.report()?.machine?.admission.heavy.status).toBe('allowed');
    let deadZoneOutcome: 'pending' | string = 'pending';
    void withCheckSlot(async () => {}, { label: 'dead-zone heavy' }).then(
      () => { deadZoneOutcome = 'resolved'; },
      (err: unknown) => { deadZoneOutcome = err instanceof Error ? err.message : String(err); },
    );
    await eventually(() => deadZoneOutcome !== 'pending' || lines.some(line => line.includes('waits for room')));
    expect(deadZoneOutcome).toMatch(/budget on this machine is spent: 10\.5 GB used or let in, of a budget of 10 GB/);

    /* A fresh host-disk.json drop below the 25 GB reserve between passes also refuses 2 GB right away instead of using the cached 200 GB measure. */
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 2 * GB }, allowedAll);
    await disk.pass();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 25.5 * GB }));
    await expect(disk.reserve()).rejects.toThrow(/computer's own disk is short: 23\.5 GB free after this write/);

    /* When waiting on a real active reservation, each retry removes its abort listener and aborting cancels the wait. */
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 6.5 * GB }, allowedAll);
    await disk.pass();
    const held = await disk.reserve();
    const controller = new AbortController();
    const added = vi.spyOn(controller.signal, 'addEventListener');
    const removed = vi.spyOn(controller.signal, 'removeEventListener');
    const waiting = disk.reserve(controller.signal);
    await eventually(() => added.mock.calls.length === 1);
    for (let retry = 1; retry <= 3; retry++) {
      await vi.advanceTimersByTimeAsync(5_000);
      await eventually(() => added.mock.calls.length === retry + 1);
      expect(removed.mock.calls.length).toBe(retry);
    }
    held();
    /* What the check wrote stays in the book until the node measures its folders (#2393, F2). */
    await eventually(() => writesEnded(shared));
    await disk.pass();
    expect((await bookNow(shared)).entries).toEqual([]);
    await vi.advanceTimersByTimeAsync(5_000);
    (await waiting)();
    await eventually(() => writesEnded(shared));
    await disk.pass();
    expect((await bookNow(shared)).entries).toEqual([]);
    expect(removed.mock.calls.length).toBe(added.mock.calls.length);

    const heldAgain = await disk.reserve();
    const aborting = new AbortController();
    const waitLines2 = lines.length;
    const doomed = disk.reserve(aborting.signal);
    await eventually(() => lines.slice(waitLines2).some(line => line.includes('waits for room')));
    aborting.abort(new Error('check cancelled'));
    await expect(doomed).rejects.toThrow('check cancelled');
    heldAgain();
    await eventually(() => writesEnded(shared));
    await disk.pass();
    expect((await bookNow(shared)).entries).toEqual([]);
  });

  it("lets a light check of types in with the few GB of the node's disk it needs where builds wait for that disk, keeping its room in the machine's budget all the same, and holds it back once that budget is spent (#2083 inside #2374)", async () => {
    connected();
    const shared = await tight();
    /* Docker's disk has 6 GB free: under the 20 GB builds wait for, over the 3 GB a light check needs. */
    const disk = care(node(), () => 6 * GB, { total: 100 * GB, shared, node: 'node-a' });
    await disk.pass();
    await expect(withCheckSlot(async () => {}, { label: 'vite' })).rejects.toThrow(/short of disk space/);
    const kept = await withCheckSlot(() => reserved(shared), { label: 'tsc', light: true });
    expect(kept, "the light check of types keeps a heavy check's room in the budget while it runs").toEqual([CHECK_DISK_RESERVE_BYTES]);
    await eventually(async () => (await reserved(shared)).length === 0);
    /* Another installation's node now takes more than the budget. */
    await new DiskLedger({ dir: shared }).pass('node-b', { ownBytes: 11 * GB }, allowedAll);
    await disk.pass();
    await expect(withCheckSlot(async () => {}, { label: 'tsc', light: true })).rejects.toThrow(/budget on this machine is spent/);
    expect(await withCheckSlot(async () => 'ran', { label: 'vitest', light: true, weight: 'light' }), 'a short check of named files keeps no room and goes on').toBe('ran');
    disk.stop();
  });

  it("keys a node's share in the machine's book by its persistent node identity rather than the container hostname, keeping two nodes on one host apart and a restarted node uncounted twice", async () => {
    const shared = node();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date().toISOString(), total: 500 * GB, free: 200 * GB }));
    const previousShared = process.env.HORNHOOF_DISK_DIR;
    process.env.HORNHOOF_DISK_DIR = shared;
    onTestFinished(() => {
      if (previousShared === undefined) delete process.env.HORNHOOF_DISK_DIR;
      else process.env.HORNHOOF_DISK_DIR = previousShared;
    });

    const server = new WebSocketServer({ port: await testPort(), host: '127.0.0.1' });
    onTestFinished(() => server.close());
    server.on('connection', socket => {
      socket.on('message', data => {
        const message = JSON.parse(String(data)) as { type?: string };
        if (message.type === 'hello') socket.send(JSON.stringify({ type: 'disk.measure' }));
        if (message.type === 'tasks.read') socket.send(JSON.stringify({ type: 'tasks.open', tasks: { open: [], upTo: 0 } }));
      });
    });
    await new Promise(resolve => server.once('listening', resolve));
    const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    const adapter: ProviderAdapter = {
      install: async () => {},
      loggedIn: async () => true,
      login: async () => {},
      secrets: async () => [],
      run: async () => ({ ok: true, sessionId: null, result: '', output: '', error: null, limits: null }),
    };

    const dirA = node();
    const dirB = node();
    mkdirSync(join(dirA, '.hh-recordings'), { recursive: true });
    writeFileSync(join(dirA, '.hh-recordings', 'kept.bin'), Buffer.alloc(128 * 1024, 1));
    writeState(dirA, { server: url, subscriptionId: 's-a', provider: 'claude', key: 'node-key-aaaa-123456' });
    writeState(dirB, { server: url, subscriptionId: 's-b', provider: 'claude', key: 'node-key-bbbb-123456' });
    const idA = (await nodeIdentity(dirA)).recipient;
    const idB = (await nodeIdentity(dirB)).recipient;

    const ledger = new DiskLedger({ dir: shared });
    const runA1 = await runNode({ dir: dirA, adapter, log: () => {} });
    onTestFinished(() => runA1.stop());
    await eventually(async () => Object.keys((await ledger.read()).usage).length >= 1);
    expect(Object.keys((await ledger.read()).usage)).toEqual([`node:${idA}`]);

    const runB = await runNode({ dir: dirB, adapter, log: () => {} });
    onTestFinished(() => runB.stop());
    await eventually(async () => Boolean((await ledger.read()).usage[`node:${idB}`]));
    const firstRead = await ledger.read();
    expect(firstRead.usage[`node:${idA}`]!.bytes).toBeGreaterThanOrEqual(128 * 1024);
    expect(firstRead.usage[`node:${idB}`]!.bytes).toBeLessThan(128 * 1024);

    /* Recreate node A on the same persistent folder with an extra file: its usage updates in place without creating a second entry. */
    runA1.stop();
    await eventually(() => server.clients.size === 1);
    writeFileSync(join(dirA, '.hh-recordings', 'second.bin'), Buffer.alloc(64 * 1024, 1));
    const runA2 = await runNode({ dir: dirA, adapter, log: () => {} });
    onTestFinished(() => runA2.stop());
    await eventually(async () => ((await ledger.read()).usage[`node:${idA}`]?.bytes ?? 0) > firstRead.usage[`node:${idA}`]!.bytes);
    const secondRead = await ledger.read();
    expect(Object.keys(secondRead.usage).sort()).toEqual([`node:${idA}`, `node:${idB}`].sort());
    expect(secondRead.usage[`node:${idA}`]!.bytes).toBeGreaterThanOrEqual(192 * 1024);
    expect(secondRead.usage[`node:${idA}`]!.bytes).toBeLessThan(256 * 1024);
  });
});
