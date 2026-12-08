import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, expect, it, onTestFinished, vi } from 'vitest';
import { assertCheckGroup, checkGroupUsage, cleanCheckGroup, type GroupProcess } from '../src/check-group.js';

const GROUP = { pid: 4242, started: '100' };
const leader: GroupProcess = { ...GROUP, parent: 42, group: 4242, session: 4242, uid: 20000, state: 'S' };
const descendant = { ...leader, pid: 4243, parent: 4242, started: '101' };
afterEach(() => vi.useRealTimers());

function recorded(initial = [leader, descendant]) {
  let members = initial;
  const kill = vi.fn(), block = vi.fn();
  return { kill, block, gone: () => { members = []; }, members: (next: GroupProcess[]) => { members = next; },
    run: () => cleanCheckGroup(GROUP, 20000, { list: async () => members, kill, block }) };
}

it('keeps cleanup pending until the recorded whole group is gone, with TERM then KILL on virtual time', async () => {
  vi.useFakeTimers();
  const group = recorded();
  let ended = false;
  const pending = group.run().then(() => { ended = true; });
  await vi.advanceTimersByTimeAsync(0);
  expect(group.kill.mock.calls).toEqual([[-4242, 'SIGTERM']]);
  await vi.advanceTimersByTimeAsync(4999);
  expect(ended).toBe(false);
  expect(group.kill).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(1);
  expect(group.kill.mock.calls).toEqual([[-4242, 'SIGTERM'], [-4242, 'SIGKILL']]);
  group.gone();
  await vi.advanceTimersByTimeAsync(25);
  await pending;
  expect(ended).toBe(true);
  expect(group.block).not.toHaveBeenCalled();
});

it('refuses new checks after KILL fails and clears the reason itself only once the group is gone', async () => {
  vi.useFakeTimers();
  const group = recorded();
  let ended = false;
  const pending = group.run().then(() => { ended = true; });
  await vi.advanceTimersByTimeAsync(10000);
  expect(ended).toBe(false);
  expect(group.block).toHaveBeenLastCalledWith(expect.stringContaining('4242'));
  group.gone();
  await vi.advanceTimersByTimeAsync(25);
  await pending;
  expect(group.block).toHaveBeenLastCalledWith(null);
});

it.each([
  { ...leader, started: '999' },
  { ...leader, uid: 0 },
])('never signals a reused PID or another user', async foreign => {
  vi.useFakeTimers();
  const group = recorded([foreign]);
  const pending = group.run();
  await vi.advanceTimersByTimeAsync(10000);
  expect(group.kill).not.toHaveBeenCalled();
  group.gone();
  await vi.advanceTimersByTimeAsync(25);
  await pending;
});

it('never signals an unanchored group after its original leader disappeared', async () => {
  vi.useFakeTimers();
  const group = recorded([{ ...descendant, started: '999' }]);
  const pending = group.run();
  await vi.advanceTimersByTimeAsync(10000);
  expect(group.kill).not.toHaveBeenCalled();
  expect(group.block).toHaveBeenCalled();
  group.gone();
  await vi.advanceTimersByTimeAsync(25);
  await pending;
});

it('reaps an idle parked leader immediately without a grace for a command that already ended', async () => {
  vi.useFakeTimers();
  const group = recorded([leader]);
  const pending = group.run();
  await vi.advanceTimersByTimeAsync(0);
  expect(group.kill.mock.calls).toEqual([[-4242, 'SIGTERM'], [-4242, 'SIGKILL']]);
  group.gone();
  await vi.advanceTimersByTimeAsync(25);
  await pending;
});

it.each([
  { ...leader, parent: 99 }, { ...leader, uid: 0 }, { ...leader, started: '999' },
  { ...leader, group: 42 }, { ...leader, session: 42 }, null,
])('rejects a recorded group outside the authenticated caller identity', async sample => {
  await expect(assertCheckGroup(GROUP, 20000, 42, async () => sample)).rejects.toThrow('caller');
});
it('accepts only the recorded waiting leader of the authenticated caller', async () => {
  await expect(assertCheckGroup(GROUP, 20000, 42, async () => leader)).resolves.toBeUndefined();
});

/* A stat line as the kernel writes it: fields after the name, which may hold spaces and parentheses (#2450). */
function stat(proc: string, pid: number, fields: { state?: string; group: number; session: number; utime: number; stime: number; cutime?: number; cstime?: number; started: number }): void {
  const rest = [fields.state ?? 'S', 1, fields.group, fields.session, 0, -1, 0, 0, 0, 0, 0, fields.utime, fields.stime, fields.cutime ?? 0, fields.cstime ?? 0, 20, 0, 1, 0, fields.started];
  mkdirSync(join(proc, String(pid)), { recursive: true });
  writeFileSync(join(proc, String(pid), 'stat'), `${pid} (node (worker) x) ${rest.join(' ')}\n`);
}

it("reads the CPU each live process of a check used, by its group or its session, and none of an older process with a recycled id (#2450)", async () => {
  const proc = mkdtempSync(join(tmpdir(), 'check-usage-'));
  onTestFinished(() => rmSync(proc, { recursive: true, force: true }));
  stat(proc, 4242, { group: 4242, session: 4242, utime: 10, stime: 5, cutime: 100, cstime: 20, started: 100 });
  /* A worker that left the group for its own, in the leader's session. */
  stat(proc, 4300, { group: 4300, session: 4242, utime: 7, stime: 3, started: 150 });
  stat(proc, 4301, { state: 'Z', group: 4242, session: 4242, utime: 50, stime: 50, started: 160 });
  /* An older process whose group id the leader's PID recycled, and one of another check. */
  stat(proc, 900, { group: 4242, session: 4242, utime: 999, stime: 999, started: 50 });
  stat(proc, 5000, { group: 5000, session: 5000, utime: 999, stime: 999, started: 200 });
  mkdirSync(join(proc, 'self'));
  expect(await checkGroupUsage(GROUP, proc)).toEqual(new Map([['4242:100', 135], ['4300:150', 10]]));
  rmSync(join(proc, '4242'), { recursive: true }); rmSync(join(proc, '4300'), { recursive: true });
  expect(await checkGroupUsage(GROUP, proc), 'none of its processes lives').toEqual(new Map());
  expect(await checkGroupUsage(GROUP, join(proc, 'missing')), 'an unreadable process table proves nothing').toBeNull();
});
