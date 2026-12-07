import { describe, expect, it } from 'vitest';
import { CLEANUP_POLICY, planCleanup, STORE_MIN_COPIES, type Block, type CleanupObject } from '../src/disk/cleanup-plan.js';

const DAY = 24 * 3600_000;
const NOW = Date.parse('2026-03-02T12:00:00Z');
const KIB = 1024;

/* A block of one object alone: a file whose only link is in it. */
const own = (id: string, bytes: number): Block => ({ id, bytes, links: 1, here: 1 });
/* A block shared by hard links: links of it on the disk, here of them in this object. */
const shared = (id: string, bytes: number, links: number, here = 1): Block => ({ id, bytes, links, here });

let made = 0;
const object = (over: Partial<CleanupObject> & Pick<CleanupObject, 'kind'>): CleanupObject => {
  made += 1;
  return {
    id: `a/obj-${made}`,
    area: 'a',
    owner: 'company-a',
    changedAt: NOW - 30 * DAY,
    blocks: [own(`own-${made}`, 4 * KIB)],
    guards: [],
    fingerprint: `fp-${made}`,
    ...over,
  };
};

const plan = (objects: CleanupObject[], over: Partial<Parameters<typeof planCleanup>[1]> = {}) =>
  planCleanup(objects, { now: NOW, areas: new Set(['a', 'b']), ...over });

const reasons = (result: ReturnType<typeof plan>) => Object.fromEntries(result.skips.map(skip => [skip.id, skip.reason]));

describe('the plan of a cleaning: what may go, and what it is expected to free', () => {
  it('counts a block that two objects share once, when every link of it is in what goes', () => {
    const one = object({ kind: 'cache', blocks: [own('x', 8 * KIB), shared('layer', 12 * KIB, 2)] });
    const two = object({ kind: 'cache', blocks: [own('y', 4 * KIB), shared('layer', 12 * KIB, 2)] });
    const result = plan([one, two]);
    expect(result.take.map(t => t.id)).toEqual([one.id, two.id]);
    expect(result.expectedBytes).toBe(8 * KIB + 4 * KIB + 12 * KIB);
    expect(result.take.reduce((sum, t) => sum + t.bytes, 0)).toBe(result.expectedBytes);
    expect(result.skips).toEqual([]);
  });

  it('leaves a shared block out of the estimate while one of its links stays, such as in an object still in use', () => {
    const going = object({ kind: 'cache', blocks: [own('x', 8 * KIB), shared('layer', 12 * KIB, 2)] });
    const used = object({ kind: 'cache', blocks: [shared('layer', 12 * KIB, 2)], guards: ['in_use'] });
    const result = plan([going, used]);
    expect(result.take).toEqual([expect.objectContaining({ id: going.id, bytes: 8 * KIB })]);
    expect(result.expectedBytes).toBe(8 * KIB);
    expect(reasons(result)).toEqual({ [used.id]: 'in_use' });
  });

  it('counts a block with a link outside every object it knows of as staying', () => {
    const going = object({ kind: 'artifact', blocks: [own('x', 4 * KIB), shared('outside', 40 * KIB, 3, 2)] });
    expect(plan([going]).expectedBytes).toBe(4 * KIB);
  });

  it('takes nothing whose every block has a link that stays, as removing it would free nothing', () => {
    const linkOnly = object({ kind: 'cache', blocks: [shared('kept', 16 * KIB, 2)] });
    const keeper = object({ kind: 'cache', blocks: [shared('kept', 16 * KIB, 2)], changedAt: NOW - DAY });
    const result = plan([linkOnly, keeper]);
    expect(result.take).toEqual([]);
    expect(result.expectedBytes).toBe(0);
    expect(reasons(result)).toEqual({ [linkOnly.id]: 'links_outside_scope', [keeper.id]: 'not_due' });
  });

  it('drops the share of a block that an object left out of the plan held with another', () => {
    const a = object({ kind: 'cache', blocks: [shared('ab', 8 * KIB, 2)] });
    const b = object({ kind: 'cache', blocks: [shared('ab', 8 * KIB, 2), shared('bc', 8 * KIB, 2)] });
    const c = object({ kind: 'cache', blocks: [shared('bc', 8 * KIB, 2)], guards: ['active_job'] });
    const result = plan([a, b, c]);
    expect(result.expectedBytes).toBe(8 * KIB);
    expect(result.take.map(t => [t.id, t.bytes])).toEqual([[a.id, 8 * KIB], [b.id, 0]]);
    expect(reasons(result)).toEqual({ [c.id]: 'active_job' });
  });

  it('keeps databases, the only copy, verified restore points, active jobs, files in use and unpublished work, each with its reason', () => {
    const kept = [
      object({ kind: 'database' }),
      object({ kind: 'backup', guards: ['only_copy'] }),
      object({ kind: 'backup', guards: ['restore_point'] }),
      object({ kind: 'temporaryCopy', guards: ['uncommitted'] }),
      object({ kind: 'temporaryCopy', guards: ['unpushed'] }),
      object({ kind: 'artifact', guards: ['active_job'] }),
      object({ kind: 'cache', guards: ['in_use'] }),
      object({ kind: 'log', guards: ['unreadable'] }),
    ];
    const result = plan(kept);
    expect(result.take).toEqual([]);
    expect(result.expectedBytes).toBe(0);
    expect(result.skips.map(s => s.reason)).toEqual(['database', 'only_copy', 'restore_point', 'uncommitted', 'unpushed', 'active_job', 'in_use', 'unreadable']);
    expect(result.skips.every(s => s.bytes === 4 * KIB)).toBe(true);
  });

  it('names the strongest reason an object has to stay', () => {
    const result = plan([object({ kind: 'backup', guards: ['in_use', 'restore_point', 'uncommitted'] })]);
    expect(result.skips.map(s => s.reason)).toEqual(['restore_point']);
  });

  it('takes each kind once its term is up, including at the exact boundary', () => {
    const at = (days: number) => NOW - days * DAY;
    const cache = object({ kind: 'cache', changedAt: at(8) });
    const exactCache = object({ kind: 'cache', changedAt: at(7) });
    const justUnderCache = object({ kind: 'cache', changedAt: at(7) + 1 });
    const freshCache = object({ kind: 'cache', changedAt: at(6) });
    const copy = object({ kind: 'temporaryCopy', changedAt: at(2) });
    const log = object({ kind: 'log', changedAt: at(8) });
    const oldLog = object({ kind: 'log', changedAt: at(15) });
    const artifact = object({ kind: 'artifact', changedAt: at(6) });
    const result = plan([cache, exactCache, justUnderCache, freshCache, copy, log, oldLog, artifact]);
    expect(result.take.map(t => t.id)).toEqual([cache.id, exactCache.id, copy.id, oldLog.id]);
    expect(reasons(result)).toEqual({ [justUnderCache.id]: 'not_due', [freshCache.id]: 'not_due', [log.id]: 'not_due', [artifact.id]: 'not_due' });
  });

  it("rotates an owner's backups: the newest stay whatever their age, older ones go once past their term", () => {
    const backup = (owner: string, days: number) => object({ kind: 'backup', owner, changedAt: NOW - days * DAY });
    const mine = [backup('company-a', 30), backup('company-a', 1), backup('company-a', 20), backup('company-a', 10), backup('company-a', 2), backup('company-a', 5)];
    const theirs = [backup('company-b', 40), backup('company-b', 50)];
    const result = plan([...mine, ...theirs]);
    expect(CLEANUP_POLICY.backup.keepNewest).toBe(3);
    expect(result.take.map(t => t.id).sort()).toEqual([mine[0]!.id, mine[2]!.id, mine[3]!.id].sort());
    expect(Object.keys(reasons(result)).sort()).toEqual([mine[1]!.id, mine[4]!.id, mine[5]!.id, ...theirs.map(t => t.id)].sort());
  });

  it("follows the owner's own terms over the defaults", () => {
    const log = object({ kind: 'log', changedAt: NOW - 2 * DAY });
    const result = plan([log], { policy: { ...CLEANUP_POLICY, log: { maxAgeMs: DAY, keepNewest: 0 } } });
    expect(result.take.map(t => t.id)).toEqual([log.id]);
  });

  it('keeps what lies in an area the cleaning may not touch, and does not count its blocks', () => {
    const mine = object({ kind: 'cache', blocks: [own('m', 4 * KIB), shared('both', 8 * KIB, 2)] });
    const theirs = object({ kind: 'cache', id: 'c/obj', area: 'c', blocks: [shared('both', 8 * KIB, 2)] });
    const result = plan([mine, theirs]);
    expect(result.expectedBytes).toBe(4 * KIB);
    expect(reasons(result)).toEqual({ [theirs.id]: 'no_right' });
  });

  it('keeps a stored object something refers to, and never takes copies of a file below the floor', () => {
    const stored = (sha256: string, copies: number, referenced = false) => ({ sha256, copies, referenced });
    const referenced = object({ kind: 'cache', stored: stored('s1', 5, true) });
    const lastTwo = object({ kind: 'cache', stored: stored('s2', 2) });
    const third = object({ kind: 'cache', stored: stored('s3', 3) });
    const twinA = object({ kind: 'cache', stored: stored('s4', 3) });
    const twinB = object({ kind: 'cache', stored: stored('s4', 3) });
    const result = plan([referenced, lastTwo, third, twinA, twinB]);
    expect(STORE_MIN_COPIES).toBe(2);
    expect(result.take.map(t => t.id)).toEqual([third.id, twinA.id]);
    expect(reasons(result)).toEqual({ [referenced.id]: 'referenced', [lastTwo.id]: 'too_few_copies', [twinB.id]: 'too_few_copies' });
    expect(plan([lastTwo], { minCopies: 1 }).take.map(t => t.id)).toEqual([lastTwo.id]);
  });

  it('judges the copies of a file by the fewest any look counted, and keeps all of them where any look says something refers to it', () => {
    const stored = (sha256: string, copies: number, referenced = false) => ({ sha256, copies, referenced });
    const many = object({ kind: 'cache', stored: stored('s5', 3) });
    const fewer = object({ kind: 'cache', stored: stored('s5', 2) });
    const free = object({ kind: 'cache', stored: stored('s6', 5) });
    const referred = object({ kind: 'cache', stored: stored('s6', 5, true) });
    for (const objects of [[many, fewer, free, referred], [fewer, many, referred, free]]) {
      const result = plan(objects);
      expect(result.take).toEqual([]);
      expect(reasons(result)).toEqual({ [many.id]: 'too_few_copies', [fewer.id]: 'too_few_copies', [free.id]: 'referenced', [referred.id]: 'referenced' });
    }
  });

  it('counts an object two looks named once: in the rotation, in the blocks it frees, and with the strongest reason either gave', () => {
    const backup = (days: number) => object({ kind: 'backup', changedAt: NOW - days * DAY });
    const [b1, b2, b3, b4] = [1, 2, 3, 4].map(backup);
    expect(plan([b1!, b1!, b2!, b3!, b4!]).take.map(t => t.id)).toEqual([b4!.id]);
    const half = object({ kind: 'cache', blocks: [shared('half', 16 * KIB, 2)] });
    const twice = plan([half, half]);
    expect(twice.expectedBytes).toBe(0);
    expect(twice.skips).toEqual([{ id: half.id, reason: 'links_outside_scope', bytes: 16 * KIB }]);
    const held = object({ kind: 'backup', guards: ['in_use'] });
    expect(plan([held, { ...held, guards: ['restore_point'] }]).skips).toEqual([{ id: held.id, reason: 'restore_point', bytes: 4 * KIB }]);
  });

  it('rotates the backups of the database and of the file store apart: the three newest of each stay', () => {
    const backup = (series: string, days: number) => object({ kind: 'backup', series, changedAt: NOW - days * DAY });
    const db = [1, 2, 3, 4].map(days => backup('database', days));
    const files = [5, 6, 7, 8].map(days => backup('files', days));
    const result = plan([...db, ...files]);
    expect(result.take.map(t => t.id)).toEqual([db[3]!.id, files[3]!.id]);
  });

  it('dates the plan and gives nothing to take from nothing', () => {
    expect(plan([])).toEqual({ at: new Date(NOW).toISOString(), expectedBytes: 0, take: [], skips: [] });
  });
});
