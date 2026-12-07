import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { CheckQueueRequest, TaskStates } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { CheckClient } from '../src/check-client.js';
import { setCheckClient, suspendCheckSlots } from '../src/check-queue.js';
import { diskReason, startDiskCare } from '../src/disk/care.js';
import { OWNER_FILE } from '../src/disk/leftovers.js';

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
    const disk = care(dir, free, { now: () => clock, proc: processes(dir) });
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
    const disk = care(dir, () => (2 + (existsSync(held) ? 0 : 10)) * GB, { now: () => clock, proc: processes(dir, [held]) });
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

  it('looks again at most once in the time it is given, so many refused checks do not read the disk each time', async () => {
    const dir = node();
    const checks = granting();
    let clock = Date.now();
    const disk = care(dir, () => 2 * GB, { now: () => clock, settleMs: 30_000 });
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
