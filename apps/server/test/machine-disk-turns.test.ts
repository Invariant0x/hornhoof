import type { Admission, AdmitReason, DiskReport, NodeLoad } from '@hornhoof/protocol';
import { and, eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { agents } from '../src/db/schema.js';
import { enqueueTurn, pumpWaiting } from '../src/modules/conversation/queue.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { BUILTIN } from './builtin.js';
import { failureCompany } from './failure-company.js';

/* #2367: on 3 December the Mac's own disk ran full while Docker's had hundreds of GB free, and Docker fell over. A machine
   whose own disk is under its reserve starts no new turn of anyone, the heads and the Orchestrator too, and says why;
   the turns that run go on (#2374). */
const GB = 1_000_000_000;
const GIB = 2 ** 30;
const SINCE = '2026-12-06T12:00:00.000Z';
const HOST_SHORT: AdmitReason = { code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 21 * GB, thresholdBytes: 24_719_239_782, resume: { freeAtLeastBytes: 27_191_163_760 } };
const allowed: Admission = { status: 'allowed', reasons: [] };
const stopped: Admission = { status: 'stopped', reasons: [HOST_SHORT] };

const disk = (turn: Admission): DiskReport => ({
  total: 960 * GB,
  free: 560 * GB,
  threshold: 96 * GB,
  parts: {},
  low: null,
  cleaned: [],
  machine: {
    budget: { limitBytes: 20 * GB, usedBytes: 12 * GB, reservedBytes: 0 },
    hostReserveBytes: 24_719_239_782,
    heldSince: turn.status === 'stopped' ? SINCE : null,
    measures: {
      host: { scope: 'host', source: 'hostMount', state: 'measured', totalBytes: 494_384_795_648, freeBytes: 21 * GB, measuredAt: SINCE, validUntil: '2026-12-06T12:15:00.000Z', why: null },
      dockerVm: { scope: 'dockerVm', source: 'node', state: 'measured', totalBytes: 960 * GB, freeBytes: 560 * GB, measuredAt: SINCE, validUntil: '2026-12-06T12:15:00.000Z', why: null },
    },
    admission: { turn, light: turn, heavy: turn },
  },
});
/* What the server's own node says of a machine of 16 cores and 64 GiB, which runs many turns at once. */
const loadOf = (turn: Admission): NodeLoad => ({ cpus: 16, load: 0, tests: 0, jobs: 0, memFree: 64 * GIB, memTotal: 64 * GIB, disk: disk(turn) });
const said = (turn: Admission): NodeLoad & { at: number } => ({ ...loadOf(turn), at: Date.now() });

async function onMachine() {
  const c = await failureCompany();
  let load = said(allowed);
  vi.spyOn(c.ctx.hub, 'loadOf').mockImplementation(() => load);
  const turn = (agentId: string) => enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'Start work.', createdBy: null });
  const status = async (jobId: string) => (await c.jobOf(jobId)).status;
  /* The company's own orchestrator, on the same plan as everyone here. */
  const [orchestrator] = await c.db.update(agents).set({ subscriptionId: c.sub.id }).where(and(eq(agents.companyId, c.companyId), eq(agents.kind, 'orchestrator'))).returning();
  const say = (turnAdmission: Admission) => {
    load = said(turnAdmission);
  };
  return { ...c, orchestrator: orchestrator!, turn, status, say };
}

describe("new turns on a computer whose own disk is under its reserve (#2374)", () => {
  it('wait, a head\'s and the Orchestrator\'s too, while the turn that runs goes on, and go once the computer has room', async () => {
    const c = await onMachine();
    const running = await c.turn(c.agent.id);
    expect(await c.status(running)).toBe('running');

    c.say(stopped);
    const waiting = [await c.turn(c.watcher.id), await c.turn(c.head.id), await c.turn(c.orchestrator.id)];
    expect(await Promise.all(waiting.map(c.status))).toEqual(['queued', 'queued', 'queued']);
    expect(await c.status(running), 'a turn that runs is not stopped').toBe('running');

    const { state } = (await c.app.inject({ url: `/api/agents/${c.watcher.id}/events`, ...c.as(c.ceo) })).json();
    expect(state.subscriptionWait, 'the window says the disk holds it, with the figures').toEqual({ label: c.sub.label, running: 1, limit: 0, machine: true, disk: [HOST_SHORT] });

    c.say(allowed);
    await pumpWaiting(c.ctx);
    expect(await Promise.all(waiting.map(c.status))).toEqual(['running', 'running', 'running']);
  });

  it("start on their own once the node's load says the computer has room again, with no other word", async () => {
    const c = await onMachine();
    const report = async (turn: Admission) => {
      c.say(turn);
      await handleNodeMessage(c.ctx, BUILTIN, { type: 'load', ...loadOf(turn) });
    };
    await report(stopped);
    const waiting = await c.turn(c.agent.id);
    await report(stopped);
    expect(await c.status(waiting), 'the disk still holds it').toBe('queued');
    await report(allowed);
    expect(await c.status(waiting), 'the ceiling the disk gives back starts it').toBe('running');
  });

  it('starts turns as before where the measure of the computer only warns', async () => {
    const c = await onMachine();
    c.say({ status: 'warning', reasons: [{ code: 'measure_unavailable', scope: 'host', effect: 'warn', actualBytes: null, thresholdBytes: 15 * GB, resume: { measured: true }, why: 'No measure came.' }] });
    expect(await c.status(await c.turn(c.agent.id))).toBe('running');
  });
});
