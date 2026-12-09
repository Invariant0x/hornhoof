import { randomUUID } from 'node:crypto';
import type { CheckLeaseSnapshot, CheckQueueRequest, CheckSwept, NodeMessage } from '@hornhoof/protocol';
import { and, desc, eq, isNotNull, isNull, like, or, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { jobs, nodes, machines, testParts, type RestartCause } from '../../db/schema.js';
import { identityOfKey, keyOf, nodeIdentity, ownBuiltin, ownMachine, type NodeIdentity, type NodeTransport } from '../nodes/hub.js';
import { z } from 'zod';
import { hashToken } from '../../crypto/tokens.js';
import { CheckCoordinator, checkPartId, leaseEndLine, type CheckSnapshot, type LeaseEnd } from './check-slots-queue.js';
import { hostResources } from './host-load.js';
import { bookedBudget, bookedParts } from '../testruns/part-budget.js';

const queues = new WeakMap<Ctx, CheckCoordinator>();

function queueFor(ctx: Ctx): CheckCoordinator {
  let queue = queues.get(ctx);
  if (!queue) {
    const node = (key: string) => identityOfKey(key, ownBuiltin(ctx.config));
    queue = new CheckCoordinator({ send: (key, reply) => { ctx.hub.send(node(key), reply); }, heard: key => ctx.hub.lastSeenAt(node(key)), ended: (end, line) => { ctx.log.warn(end, line); } });
    queues.set(ctx, queue);
  }
  return queue;
}

export async function checkQueueLoad(ctx: Ctx, id: NodeIdentity, snapshot?: CheckLeaseSnapshot, transport?: NodeTransport): Promise<void> {
  const load = ctx.hub.loadOf(id);
  if (!load) return;
  const fallback = await machineKey(ctx, id);
  if (!fallback) return;
  // A handler can finish after a newer socket has replaced the one that sent this snapshot.
  if (transport && !ctx.hub.isCurrentLink(id, transport.linkId)) return;
  const host = load.host && /^[0-9a-f]{64}$/.test(load.host) ? `host:${load.host}` : fallback;
  const { cpus, load: hostLoad } = hostResources(load);
  const checkLeases = snapshot && { ...snapshot, receivedAt: transport?.receivedAt ?? load.at, linkId: transport?.linkId };
  queueFor(ctx).node(keyOf(id), host, { cpus, load: hostLoad, at: load.at, checkLeases });
}

/* The computer a node's checks share their slots on. A built-in node of another machine than this server's is on that
   machine, whose id its keeper and its node go by. */
async function machineKey(ctx: Ctx, id: NodeIdentity): Promise<string | null> {
  if (id.kind === 'builtin') return id.machine === ownMachine(ctx.config) ? `host:${ctx.config.hostId ?? 'builtin'}` : `host:${id.machine}`;
  const [row] = await ctx.db.select({ key: machines.machineKey }).from(nodes).innerJoin(machines, eq(machines.id, nodes.machineId)).where(eq(nodes.id, id.nodeId));
  return row ? `host:${hashToken(`hornhoof-host:${row.key}`)}` : null;
}

export async function receiveCheckRequest(ctx: Ctx, id: NodeIdentity, request: CheckQueueRequest, scope: SQL): Promise<void> {
  const queue = queueFor(ctx), key = keyOf(id);
  if (request.type === 'check.release') { queue.release(key, request.id); return; }
  let actor = request;
  if (request.agentId || request.jobId) {
    const [job] = await ctx.db.select({ id: jobs.id, agentId: jobs.agentId }).from(jobs).where(and(scope, eq(jobs.status, 'running'),
      request.agentId ? eq(jobs.agentId, request.agentId) : undefined,
      request.jobId ? eq(jobs.id, request.jobId) : undefined)).orderBy(desc(jobs.createdAt)).limit(1);
    if (!job) { endClaim(ctx, id, request, 'turn_ended'); return; }
    actor = { ...request, jobId: job.id };
  }
  await checkQueueLoad(ctx, id);
  const partId = checkPartId(actor);
  const cores = partId ? await runningPartCores(ctx, id, partId) : 0;
  if (cores === undefined) {
    endClaim(ctx, id, request, 'part_ended');
    return;
  }
  queue.acquire(key, actor, cores);
}

/* Ends a claim the queue does not take: one to resume a lease is said in the log with why (#2450). */
function endClaim(ctx: Ctx, id: NodeIdentity, request: Extract<CheckQueueRequest, { type: 'check.acquire' }>, reason: LeaseEnd['reason']): void {
  if (request.resume) ctx.log.warn({ lease: request.id, node: keyOf(id), label: request.label, state: 'running', reason } satisfies LeaseEnd, leaseEndLine(reason));
  ctx.hub.send(id, { type: 'check.state', id: request.id, state: 'ended', position: 0 });
}

async function runningPartCores(ctx: Ctx, id: NodeIdentity, partId: string): Promise<number | undefined> {
  const [part] = await bookedParts(ctx.db, and(eq(testParts.id, partId), partsOfNode(ctx, id)));
  return part && bookedBudget(part).cores;
}

export function endPartChecks(ctx: Ctx, id: NodeIdentity, partId: string, cleaned: boolean): void {
  queues.get(ctx)?.endParts(keyOf(id), claimed => claimed === partId, cleaned);
}

export function reconcilePartChecks(ctx: Ctx, id: NodeIdentity, known: ReadonlySet<string>): void {
  queues.get(ctx)?.endParts(keyOf(id), partId => !known.has(partId), true);
}

export function releaseRestartedChecks(ctx: Ctx, id: NodeIdentity, cause: RestartCause | undefined): void {
  if (cause === 'program' || cause === 'container' || cause === 'machine' || cause === 'update') queues.get(ctx)?.restart(keyOf(id));
}

/* A machine whose connection dropped keeps its leases while it may come back (#1060). */
export function nodeCheckQueueAway(ctx: Ctx, id: NodeIdentity): void { queues.get(ctx)?.away(keyOf(id)); }
export function jobCheckQueued(ctx: Ctx, jobId: string, now?: number): boolean { return queues.get(ctx)?.waiting(jobId, now) ?? false; }
export function jobCheckLastEnd(ctx: Ctx, jobId: string, now: number): number | null { return queues.get(ctx)?.lastEnd(jobId, now) ?? null; }
export function closeCheckQueue(ctx: Ctx): void { queues.get(ctx)?.close(); queues.delete(ctx); }
export function checkQueueSnapshot(ctx: Ctx, id: NodeIdentity): CheckSnapshot | null { return queues.get(ctx)?.inspect(keyOf(id)) ?? null; }

/* Assigned parts are running in the pool, but their execution clock begins only on tests.started. */
export async function recordPartQueueWait(ctx: Ctx, id: NodeIdentity, frame: Extract<NodeMessage, { type: 'tests.waiting' }>): Promise<void> {
  await updateCheckPart(ctx, id, frame.partId, { startedAt: null, tail: `Waiting for a machine check slot. Position ${frame.position}.` });
}

async function updateCheckPart(ctx: Ctx, id: NodeIdentity, partId: string, values: { tail: string; startedAt?: null }, waitingOnly = false): Promise<void> {
  if (!z.uuid().safeParse(partId).success) return;
  await ctx.db.update(testParts).set(values).where(and(eq(testParts.id, partId), eq(testParts.status, 'running'), partsOfNode(ctx, id),
    waitingOnly ? like(testParts.tail, 'Waiting for a machine check slot.%') : undefined));
}

export function partsOfNode(ctx: Ctx, id: NodeIdentity): SQL {
  /* A part with no machine named is of this server's own built-in node, as all were before machines had theirs. */
  if (id.kind === 'node') return eq(testParts.nodeId, id.nodeId);
  const machine = id.machine === ownMachine(ctx.config) ? or(eq(testParts.builtinMachine, id.machine), isNull(testParts.builtinMachine)) : eq(testParts.builtinMachine, id.machine);
  return and(eq(testParts.builtin, true), machine)!;
}

/* The asks of Operations that wait for a node's sweep, by their request (#2450). */
const sweeps = new Map<string, { node: string; done(answer: CheckSwept): void }>();
/* How long Operations wait for a node to sweep: two looks a moment apart, and the way there and back. */
export const SWEEP_WAIT_MS = 10_000;

/* What a node frees of its machine check slots whose processes are gone, asked now, and what this server held for it that
   the node holds no more, freed then too; null when the node did not answer in time, as one of a release before does not:
   then nothing was freed here (#2450). */
export async function sweepNodeChecks(ctx: Ctx, id: NodeIdentity, waitMs = SWEEP_WAIT_MS): Promise<(CheckSwept & { dropped: number }) | null> {
  const request = randomUUID(), node = keyOf(id), asked = Date.now();
  const answer = await new Promise<CheckSwept | null>(resolve => {
    const timer = setTimeout(() => { sweeps.delete(request); resolve(null); }, waitMs);
    sweeps.set(request, { node, done: got => { clearTimeout(timer); sweeps.delete(request); resolve(got); } });
    if (!ctx.hub.send(id, { type: 'check.sweep', request })) { clearTimeout(timer); sweeps.delete(request); resolve(null); }
  });
  if (!answer) return null;
  return { ...answer, dropped: queueFor(ctx).dropUnheld(node, new Set(answer.ids), asked) };
}

/* A check's label is the name of the program it runs, which its agent chooses: Operations read it as data, quoted and on
   one line with no control or format characters, so no agent's words read as this answer's own (#2450). */
const asData = (label: string): string => JSON.stringify(label.replace(/[\s\p{Cc}\p{Cf}]+/gu, ' ').trim());
const listed = (labels: string[]): string => labels.map(asData).join(', ');

/* What Operations hear of one node's sweep. */
function sweptLine(swept: (CheckSwept & { dropped: number }) | null): string {
  if (!swept) return `A node there did not answer within ${SWEEP_WAIT_MS / 1000} s, as one of a release before cannot: nothing was freed for it.`;
  const lines = [swept.freed.length ? `Freed, as their processes are gone: ${listed(swept.freed)}.` : 'No check slot there is held by processes that are gone.'];
  if (swept.alive.length) lines.push(`Kept, as their processes live: ${listed(swept.alive)}. One that rests is freed by its node after ten minutes of rest.`);
  if (swept.own.length) lines.push(`Kept, as the node's own work: ${listed(swept.own)}.`);
  if (swept.dropped) lines.push(`This server also let go of ${swept.dropped} it held for that node, which the node holds no more.`);
  return lines.join(' ');
}

/* Operations free the check slots on one of their company's machines whose processes are gone (#2450): each node of the
   company there is asked, and what it frees and keeps is said. A machine with no node of the company, as one of another
   company, is refused before any node hears of it. */
export async function freeMachineChecks(ctx: Ctx, companyId: string, machineId: string): Promise<{ ok: boolean; text: string }> {
  const found = await ctx.db.select({ id: nodes.id }).from(nodes).where(and(eq(nodes.companyId, companyId), eq(nodes.machineId, machineId), isNotNull(nodes.keyHash)));
  if (!found.length) return { ok: false, text: 'No node of this company runs on that machine, so no check slot of it can be freed. Take the id from machines.' };
  const lines: string[] = [];
  for (const node of found) lines.push(sweptLine(await sweepNodeChecks(ctx, nodeIdentity(node.id))));
  return { ok: true, text: lines.join('\n') };
}

/* A node's answer to a sweep goes to the ask that waits for it, and only from the node it was sent to. */
function sweptBy(id: NodeIdentity, frame: CheckSwept): void {
  const waiting = sweeps.get(frame.request);
  if (waiting?.node === keyOf(id)) waiting.done(frame);
}

export async function routeCheckMessage(ctx: Ctx, id: NodeIdentity, frame: NodeMessage, scope: SQL): Promise<void> {
  if (frame.type === 'check.swept') return sweptBy(id, frame);
  if (frame.type === 'check.acquire' || frame.type === 'check.release') return receiveCheckRequest(ctx, id, frame, scope);
  if (frame.type === 'tests.waiting') return recordPartQueueWait(ctx, id, frame);
  if (frame.type === 'tests.started') return updateCheckPart(ctx, id, frame.partId, { tail: '' }, true);
}
