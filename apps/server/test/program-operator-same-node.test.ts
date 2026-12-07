import { randomUUID } from 'node:crypto';
import { eq } from 'drizzle-orm';
import { expect, it } from 'vitest';
import type { OperatorServerMessage } from '@hornhoof/protocol/program-operator';
import { agentEvents, agents, jobs, machines, nodes, programOperatorCases, subscriptions } from '../src/db/schema.js';
import { GONE_ALONG } from '../src/modules/conversation/constants.js';
import { acceptOperatorEvidence } from '../src/modules/program-operator/evidence.js';
import { releaseRecoveryHold } from '../src/modules/program-operator/release.js';
import { receiveOperatorReply } from '../src/modules/program-operator/rpc.js';
import { readProgramView, sendProgramInput } from '../src/modules/program-operator/tools.js';
import { operatorCompany } from './program-operator-company.js';

/* #2401: on 6 December an employee's words waited on a recovery hold for five hours. Its program stood idle at its input
   on the one node of its plan, but its newest turn had ended at once on no node, as words that went into the turn before
   do, and program_screen took that turn for the program's place: no_program, while the recovery state asked the employee's
   node and saw the program. The screen, the keys and the recovery state ask one node now. */
/* What the server asks a node about an employee's program: its screen, keys into it and its recovery state. */
const ASKS = new Set(['program.view_get', 'program.input_send', 'program.recovery_state_get']);

async function heldOnOneNode() {
  const c = await operatorCompany(false);
  const now = new Date(); let ordinal = 0;
  const record = (input: Parameters<typeof acceptOperatorEvidence>[2]) => acceptOperatorEvidence(c.ctx, c.identity, { ...input, evidenceId: randomUUID(), ordinal: ordinal++ }, now);
  await record(c.fact);
  await record({ type: 'program.operator_needed', agentKey: c.agent.id, jobId: c.job.id, instance: c.fact.instance, evidenceId: randomUUID(), ordinal: 0, reason: 'assignment_unrecorded', deliveryId: c.delivery.id, evidenceKey: c.delivery.id, elapsedMs: 60000, sinceLaunchMs: 60000, exit: null });
  const [incident] = await c.db.select().from(programOperatorCases);
  await c.db.update(jobs).set({ status: 'failed', error: 'agent_failed', failure: { kind: 'unknown', text: `Program operator recovery ended: operator_unavailable; case ${incident!.id}.`, retryable: false }, finishedAt: now }).where(eq(jobs.id, c.job.id));
  /* The newest turn: started and done in the same second, on no node. */
  const at = new Date(c.job.createdAt.getTime() + 7_000);
  await c.db.insert(jobs).values({ companyId: c.companyId, agentId: c.agent.id, subscriptionId: c.sub.id, nodeId: null, kind: 'conversation', prompt: 'More words.', timeoutMs: 1000, status: 'done', createdAt: at, startedAt: at, finishedAt: at });
  const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  const [rob] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Rob', kind: 'worker', roleKey: 'OPS-PROGRAM', departmentId: c.ops.id, subscriptionId: c.sub.id, model: '' }).returning();
  const [dora] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Dora', kind: 'worker', roleKey: 'DEV-BE', departmentId: c.dev.id, subscriptionId: c.sub.id, model: '' }).returning();
  const callerOf = async (agent: typeof agents.$inferSelect) => {
    const [turn] = await c.db.insert(jobs).values({ companyId: c.companyId, agentId: agent.id, subscriptionId: c.sub.id, kind: 'conversation', prompt: 'Look.', timeoutMs: 1000, status: 'running' }).returning();
    return { id: turn!.id, companyId: c.companyId, agentId: agent.id, agentKind: agent.kind, roleKey: agent.roleKey };
  };
  const callers = { orchestrator: await callerOf(orchestrator!), rob: await callerOf(rob!), dora: await callerOf(dora!), devHead: await callerOf(c.head) };
  /* The program waits at its input with nothing in it but the mode placeholder, which the node reads as empty. */
  const snapshot = randomUUID();
  c.sent.mockImplementation((node, frame) => {
    const reply = answerOf(frame as OperatorServerMessage, { jobId: c.job.id, instance: c.fact.instance, snapshot });
    if (reply) queueMicrotask(() => receiveOperatorReply(c.ctx, node, reply));
    return true;
  });
  c.sent.mockClear();
  const asked = () => c.sent.mock.calls.filter(([, frame]) => ASKS.has(frame.type)).map(([node, frame]) => [node.kind === 'node' ? node.nodeId : node.machine, frame.type]);
  return { ...c, incident: incident!, callers, snapshot, asked };
}

function answerOf(frame: OperatorServerMessage, program: { jobId: string | null; instance: string; snapshot: string; input?: 'empty' | 'words' }): Parameters<typeof receiveOperatorReply>[2] | null {
  const { jobId, instance, snapshot, input = 'empty' } = program;
  if (frame.type === 'program.view_get') return { type: 'program.view', agentKey: frame.agentKey, request: frame.request, result: 'ok', reason: null, jobId, instance, snapshot, state: 'idle', tool: null, question: null, input, undelivered: false, cols: 80, rows: 24, cells: '> ' };
  if (frame.type === 'program.input_send') return { type: 'program.input_result', agentKey: frame.agentKey, action: frame.action, result: 'applied', reason: null, jobId, instance, question: null, text: null, auditReason: frame.auditReason };
  if (frame.type === 'program.recovery_state_get') return { type: 'program.recovery_state', agentKey: frame.agentKey, jobId: frame.jobId, instance: frame.instance, request: frame.request, program: 'here', current: instance, generation: 1, input, wait: null, runningTool: false, retrying: false, busy: false };
  return null;
}

it('shows the screen of the live program, takes keys into it and releases its hold, all on the node the program runs on, past a newest turn that ended on no node', async () => {
  const c = await heldOnOneNode();
  const node = c.identity.nodeId;
  expect(await readProgramView(c.ctx, c.callers.orchestrator, { employee: c.agent.id })).toMatchObject({ employee: c.agent.id, snapshot: c.snapshot, input: 'empty' });
  expect(await sendProgramInput(c.ctx, c.callers.orchestrator, { employee: c.agent.id, snapshot: c.snapshot, keys: ['C-u'], reason: 'The input holds only the mode placeholder.' })).toMatchObject({ result: 'applied' });
  expect(await releaseRecoveryHold(c.ctx, c.callers.rob, { case: c.incident.id, reason: 'The program stands ready and the words wait.' })).toMatchObject({ result: 'released' });
  expect(c.asked()).toEqual([[node, 'program.view_get'], [node, 'program.input_send'], [node, 'program.recovery_state_get']]);
});

it("asks the employee's live node, not the node of a newer turn that is gone", async () => {
  const c = await heldOnOneNode();
  const [machine] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: randomUUID(), hostname: 'Gone' }).returning();
  const [gone] = await c.db.insert(nodes).values({ companyId: c.companyId, machineId: machine!.id, subscriptionId: c.sub.id, keyHash: null, status: 'needs_login', version: '0.6.1' }).returning();
  const at = new Date(c.job.createdAt.getTime() + 9_000);
  await c.db.insert(jobs).values({ companyId: c.companyId, agentId: c.agent.id, subscriptionId: c.sub.id, nodeId: gone!.id, kind: 'conversation', prompt: 'Words on a node that left.', timeoutMs: 1000, status: 'failed', createdAt: at, startedAt: at, finishedAt: at });
  await readProgramView(c.ctx, c.callers.rob, { employee: c.agent.id });
  expect(c.asked()).toEqual([[c.identity.nodeId, 'program.view_get']]);
});

it('leaves the rights as they were: a developer and the head of Development neither see nor press, and no node is asked', async () => {
  const c = await heldOnOneNode();
  for (const caller of [c.callers.dora, c.callers.devHead]) {
    await expect(readProgramView(c.ctx, caller, { employee: c.agent.id })).rejects.toMatchObject({ status: 403 });
    await expect(sendProgramInput(c.ctx, caller, { employee: c.agent.id, snapshot: c.snapshot, keys: ['C-u'], reason: 'Clear it.' })).rejects.toMatchObject({ status: 403 });
  }
  expect(c.asked()).toEqual([]);
});

it('sees and clears a live program on a newly placed personal plan before any turn runs there, matching recovery_state', async () => {
  const c = await heldOnOneNode();
  const [nextSub] = await c.db.insert(subscriptions).values({ companyId: c.companyId, provider: 'claude', kind: 'personal', label: 'Next', ownerPersonId: c.sub.ownerPersonId, status: 'ready' }).returning();
  const [machine] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: randomUUID(), hostname: 'Next' }).returning();
  const [nextNode] = await c.db.insert(nodes).values({ companyId: c.companyId, machineId: machine!.id, subscriptionId: nextSub!.id, keyHash: randomUUID(), status: 'ready', version: '0.6.1' }).returning();
  await c.db.update(agents).set({ subscriptionId: nextSub!.id, nodeId: nextNode!.id }).where(eq(agents.id, c.agent.id));
  /* Queued words on the new plan wait behind the recovery hold without reaching a node yet. */
  const queuedAt = new Date(c.job.createdAt.getTime() + 12_000);
  const [waiting] = await c.db.insert(jobs).values({ companyId: c.companyId, agentId: c.agent.id, subscriptionId: nextSub!.id, nodeId: null, kind: 'conversation', prompt: 'Held on next plan.', timeoutMs: 1000, status: 'queued', createdAt: queuedAt }).returning();
  let line: 'words' | 'empty' = 'words';
  c.sent.mockImplementation((node, frame) => {
    const reply = answerOf(frame as OperatorServerMessage, { jobId: null, instance: c.fact.instance, snapshot: c.snapshot, input: line });
    if (reply) queueMicrotask(() => receiveOperatorReply(c.ctx, node, reply));
    return true;
  });
  c.sent.mockClear();

  expect(await releaseRecoveryHold(c.ctx, c.callers.rob, { case: c.incident.id, reason: 'Try before clearing.' })).toMatchObject({ result: 'refused', reason: 'input_not_proven' });
  expect(await readProgramView(c.ctx, c.callers.rob, { employee: c.agent.id })).toMatchObject({ employee: c.agent.id, snapshot: c.snapshot, input: 'words' });
  expect(await sendProgramInput(c.ctx, c.callers.rob, { employee: c.agent.id, snapshot: c.snapshot, keys: ['C-u'], reason: 'Clear the leftover words.' })).toMatchObject({ result: 'applied' });
  line = 'empty';
  expect(await releaseRecoveryHold(c.ctx, c.callers.rob, { case: c.incident.id, reason: 'Cleared now.' })).toMatchObject({ result: 'released' });
  expect(c.asked()).toEqual([
    [nextNode!.id, 'program.recovery_state_get'],
    [nextNode!.id, 'program.view_get'],
    [nextNode!.id, 'program.input_send'],
    [nextNode!.id, 'program.recovery_state_get'],
  ]);
  const logged = await c.db.select().from(agentEvents).where(eq(agentEvents.jobId, waiting!.id));
  expect(logged.some(e => Boolean((e.data as { operatorAction?: unknown }).operatorAction))).toBe(true);
});

it('reaches a turn still running on the previous plan after agents.subscriptionId changed', async () => {
  const c = await heldOnOneNode();
  await c.db.update(jobs).set({ status: 'running', finishedAt: null, error: null, failure: null }).where(eq(jobs.id, c.job.id));
  const [nextSub] = await c.db.insert(subscriptions).values({ companyId: c.companyId, provider: 'claude', kind: 'personal', label: 'Moved', ownerPersonId: c.sub.ownerPersonId, status: 'ready' }).returning();
  await c.db.update(agents).set({ subscriptionId: nextSub!.id, nodeId: null }).where(eq(agents.id, c.agent.id));
  expect(await readProgramView(c.ctx, c.callers.orchestrator, { employee: c.agent.id })).toMatchObject({ employee: c.agent.id, snapshot: c.snapshot });
  expect(await sendProgramInput(c.ctx, c.callers.orchestrator, { employee: c.agent.id, snapshot: c.snapshot, keys: ['Escape'], reason: 'Dismiss panel on running turn.' })).toMatchObject({ result: 'applied' });
  expect(c.asked()).toEqual([[c.identity.nodeId, 'program.view_get'], [c.identity.nodeId, 'program.input_send']]);
});

it('keeps a secondary built-in machine for an API-key program past a newer gone-along turn with builtinMachine null', async () => {
  const c = await heldOnOneNode();
  const machine = 'b'.repeat(32);
  const [key] = await c.db.insert(subscriptions).values({ companyId: c.companyId, provider: 'claude', kind: 'api_key', label: 'Key', ownerPersonId: c.sub.ownerPersonId, status: 'ready' }).returning();
  await c.db.update(agents).set({ subscriptionId: key!.id, nodeId: null, builtinMachine: machine }).where(eq(agents.id, c.agent.id));
  const startedAt = new Date(c.job.createdAt.getTime() + 1_000);
  await c.db.update(jobs).set({ subscriptionId: key!.id, nodeId: null, builtinMachine: machine, status: 'done', error: null, failure: null, startedAt, finishedAt: startedAt }).where(eq(jobs.id, c.job.id));
  const goneAt = new Date(c.job.createdAt.getTime() + 15_000);
  await c.db.insert(jobs).values({ companyId: c.companyId, agentId: c.agent.id, subscriptionId: key!.id, nodeId: null, builtinMachine: null, kind: 'conversation', prompt: 'Coalesced message.', timeoutMs: 1000, status: 'done', result: GONE_ALONG, createdAt: goneAt, startedAt: goneAt, finishedAt: goneAt });
  c.sent.mockImplementation((node, frame) => {
    const reply = answerOf(frame as OperatorServerMessage, { jobId: null, instance: c.fact.instance, snapshot: c.snapshot });
    if (reply) queueMicrotask(() => receiveOperatorReply(c.ctx, node, reply));
    return true;
  });
  c.sent.mockClear();

  expect(await readProgramView(c.ctx, c.callers.orchestrator, { employee: c.agent.id })).toMatchObject({ employee: c.agent.id, snapshot: c.snapshot });
  expect(await sendProgramInput(c.ctx, c.callers.orchestrator, { employee: c.agent.id, snapshot: c.snapshot, keys: ['C-u'], reason: 'Clear idle API-key prompt.' })).toMatchObject({ result: 'applied' });
  expect(c.asked()).toEqual([[machine, 'program.view_get'], [machine, 'program.input_send']]);
  /* Idle input without reply.jobId journals against the turn that actually ran, not the gone-along row. */
  const logged = await c.db.select().from(agentEvents).where(eq(agentEvents.jobId, c.job.id));
  expect(logged.some(e => Boolean((e.data as { operatorAction?: unknown }).operatorAction))).toBe(true);
});
