/* The words between Hornhoof and a node about a cleaning of the node's disk (#2393): the plan the owner looks at first, the
   cleaning of the areas the owner may clean, and what each answer says back. Synthetic objects only. */
import { describe, expect, it } from 'vitest';
import { CLEANUP_LIST_MAX, CleanupPlanWire, CleanupResultWire, DISK_CLEANUP_AREAS } from '../src/disk-cleanup.js';
import { parseNodeMessage, parseServerMessage } from '../src/index.js';

const REQUEST = '6f1c2a10-0000-4000-8000-000000000001';
const AT = '2026-12-07T09:00:00.000Z';
const measure = { scope: 'dockerVm', source: 'node', state: 'measured', totalBytes: 100, freeBytes: 40, measuredAt: AT, validUntil: AT, why: null } as const;
const plan = { at: AT, expectedBytes: 4096, take: [{ id: 'cache/dependencies/aa', area: 'cache', kind: 'cache', owner: 'node', bytes: 4096 }], skips: [{ id: 'tests/old', reason: 'in_use', bytes: 10 }] };
const result = { state: 'partial', scope: 'dockerVm', expectedBytes: 4096, actualBytes: 1024, released: [{ id: 'cache/dependencies/aa', bytes: 1024 }], skips: [{ id: 'tests/old', reason: 'changed' }], before: measure, after: measure };

describe('the words of a cleaning of a node disk', () => {
  it('asks a node for its plan, and to carry out the plan made at a time in the areas named', () => {
    expect(parseServerMessage(JSON.stringify({ type: 'disk.cleanup.plan', requestId: REQUEST }))).toEqual({ type: 'disk.cleanup.plan', requestId: REQUEST });
    const run = { type: 'disk.cleanup.run', requestId: REQUEST, planAt: AT, areas: [...DISK_CLEANUP_AREAS] };
    expect(parseServerMessage(JSON.stringify(run))).toEqual(run);
  });

  it('names no area beyond the node areas of a cleaning, nor a request without its id', () => {
    expect(parseServerMessage(JSON.stringify({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: AT, areas: ['work'] }))).toBeNull();
    expect(parseServerMessage(JSON.stringify({ type: 'disk.cleanup.run', requestId: 'one', planAt: AT, areas: ['cache'] }))).toBeNull();
    expect(parseServerMessage(JSON.stringify({ type: 'disk.cleanup.plan' }))).toBeNull();
  });

  it('carries the plan back, or why there is none', () => {
    expect(parseNodeMessage(JSON.stringify({ type: 'disk.cleanup.planned', requestId: REQUEST, plan }))).toEqual({ type: 'disk.cleanup.planned', requestId: REQUEST, plan });
    expect(parseNodeMessage(JSON.stringify({ type: 'disk.cleanup.planned', requestId: REQUEST, error: 'it failed' }))).toMatchObject({ error: 'it failed' });
  });

  it('carries the result back: what went with its kind, the bytes that came back, what stayed with card skip codes, and the disk before and after', () => {
    const rich = {
      ...result,
      released: [{ id: 'cache/dependencies/aa', kind: 'cache' as const, bytes: 1024 }],
      skips: [{ id: 'tests/old', reason: 'live_consumer' as const }, { id: 'cache/keep', reason: 'protected_recovery_point' as const }],
    };
    expect(parseNodeMessage(JSON.stringify({ type: 'disk.cleanup.done', requestId: REQUEST, result: rich }))).toEqual({ type: 'disk.cleanup.done', requestId: REQUEST, result: rich });
    expect(parseNodeMessage(JSON.stringify({ type: 'disk.cleanup.done', requestId: REQUEST, result }))).toEqual({ type: 'disk.cleanup.done', requestId: REQUEST, result });
    expect(parseNodeMessage(JSON.stringify({ type: 'disk.cleanup.done', requestId: REQUEST, error: 'stale_plan' }))).toMatchObject({ error: 'stale_plan' });
  });

  it("names the agents a node serves, and at the run the folders with unsaved work the owner chose; an agent's folder in a plan with where its unsaved work is (#2489)", () => {
    const ask = { type: 'disk.cleanup.plan', requestId: REQUEST, agents: ['3f1c2a10-0000-4000-8000-00000000000a'] };
    expect(parseServerMessage(JSON.stringify(ask))).toEqual(ask);
    const run = { type: 'disk.cleanup.run', requestId: REQUEST, planAt: AT, areas: ['cache'], agents: { live: ['3f1c2a10-0000-4000-8000-00000000000a'], unsaved: ['agents/old-agent'] } };
    expect(parseServerMessage(JSON.stringify(run))).toEqual(run);
    expect(parseServerMessage(JSON.stringify({ ...ask, agents: ['../work'] })), 'a folder name that leads out').toBeNull();
    expect(parseServerMessage(JSON.stringify({ ...run, agents: { live: [] } })), 'the choice said, even when empty').toBeNull();
    expect(parseServerMessage(JSON.stringify({ ...run, areas: ['agents'] })), 'no area of the list: the folders go by the agents word alone').toBeNull();
    const folders = { ...plan, take: [{ id: 'agents/old-agent', area: 'agents', kind: 'temporaryCopy', owner: 'old-agent', bytes: 4096 }], skips: [{ id: 'agents/moved', reason: 'uncommitted', bytes: 10, path: 'shop' }] };
    expect(CleanupPlanWire.safeParse(folders).success).toBe(true);
    expect(CleanupPlanWire.safeParse({ ...folders, take: [{ ...folders.take[0], area: 'work' }] }).success).toBe(false);
  });

  it('keeps a plan and a result to lists of a bounded length, and bytes whole and not below nothing', () => {
    const many = Array.from({ length: CLEANUP_LIST_MAX + 1 }, (_, i) => ({ id: `tests/${i}`, reason: 'not_due' }));
    expect(CleanupPlanWire.safeParse({ ...plan, skips: many }).success).toBe(false);
    expect(CleanupPlanWire.safeParse({ ...plan, skips: many.slice(1) }).success).toBe(true);
    expect(CleanupPlanWire.safeParse({ ...plan, expectedBytes: -1 }).success).toBe(false);
    expect(CleanupResultWire.safeParse({ ...result, actualBytes: 1.5 }).success).toBe(false);
  });
});
