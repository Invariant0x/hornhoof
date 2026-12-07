import { randomUUID } from 'node:crypto';
import type { CleanupPlanWire, CleanupResultWire, NodeMessage, ServerMessage } from '@hornhoof/protocol';
import type { Ctx } from '../../app.js';
import { ApiError } from '../../errors.js';
import { keyOf, type NodeIdentity } from './hub.js';

/* A cleaning of a machine's disk at its owner's word (#2393): each node of the machine plans what of its own folders may
   go, the owner sees those plans as one, and each node carries out its own plan. The server keeps nothing of it but the
   plan the owner last saw, for a while, in memory. */

type Answer = Extract<NodeMessage, { type: 'disk.cleanup.planned' | 'disk.cleanup.done' }>;
type PendingAsk = { node: string; type: Answer['type']; done(answer: Answer | null): void };

/* The asks of a node that wait for its answer, by their id, scoped to each server instance. */
const askedByCtx = new WeakMap<Ctx, Map<string, PendingAsk>>();
function askedOf(ctx: Ctx): Map<string, PendingAsk> {
  const known = askedByCtx.get(ctx) ?? new Map<string, PendingAsk>();
  askedByCtx.set(ctx, known);
  return known;
}

/* A node's plan or result as it was asked for; true when the message was one of them. */
export function diskCleanupArrived(ctx: Ctx, id: NodeIdentity, msg: NodeMessage): boolean {
  if (msg.type !== 'disk.cleanup.planned' && msg.type !== 'disk.cleanup.done') return false;
  const ask = askedOf(ctx).get(msg.requestId);
  if (ask?.node === keyOf(id) && ask.type === msg.type) ask.done(msg);
  return true;
}

/* Settles open cleanup requests at once when their node leaves the line. */
export function diskCleanupNodeGone(ctx: Ctx, id: NodeIdentity): void {
  const gone = keyOf(id);
  for (const pending of [...askedOf(ctx).values()]) {
    if (pending.node === gone) pending.done(null);
  }
}

/* Asks a node and waits for its answer: null when it cannot be told, disconnects, or says nothing in time. */
function ask<T extends Answer['type']>(ctx: Ctx, node: NodeIdentity, type: T, word: (requestId: string) => ServerMessage, waitMs: number): Promise<Extract<Answer, { type: T }> | null> {
  const requestId = randomUUID();
  const asked = askedOf(ctx);
  return new Promise(resolve => {
    const done = (answer: Answer | null) => {
      clearTimeout(timer);
      asked.delete(requestId);
      resolve(answer as Extract<Answer, { type: T }> | null);
    };
    const timer = setTimeout(() => done(null), waitMs);
    timer.unref();
    asked.set(requestId, { node: keyOf(node), type, done });
    if (!ctx.hub.send(node, word(requestId))) done(null);
  });
}

/* How long the server waits for the plans, and for a cleaning, which runs last in line for the disk. */
export const PLAN_WAIT_MS = 60_000;
export const CLEAN_WAIT_MS = 2 * 60_000;
/* How long the plan the owner saw may be carried out: an older one is planned again. */
const PREVIEW_MS = 30 * 60_000;

/* The plan the owner last saw of each machine: when, by whom, and which plan of each node it is made of. */
export type Preview = { at: string; personId: string; nodes: { node: NodeIdentity; planAt: string }[] };
const previewsByCtx = new WeakMap<Ctx, Map<string, Preview>>();
function previewsOf(ctx: Ctx, now = ctx.clock()): Map<string, Preview> {
  const known = previewsByCtx.get(ctx) ?? new Map<string, Preview>();
  previewsByCtx.set(ctx, known);
  for (const [machineId, preview] of known) {
    if (now - Date.parse(preview.at) > PREVIEW_MS) known.delete(machineId);
  }
  return known;
}

/* A node's name in the objects the owner sees: the first part of its id, or the server's own. */
const nameOf = (node: NodeIdentity) => (node.kind === 'builtin' ? 'server' : node.nodeId.slice(0, 8));
const named = <T extends { id: string }>(node: NodeIdentity, list: T[]): T[] => list.map(item => ({ ...item, id: `${nameOf(node)}/${item.id}` }));
/* What the owner sees of a node that did not answer: all of it stays, as nothing of it could be read. */
const silent = (node: NodeIdentity) => ({ id: `${nameOf(node)}/*`, reason: 'unreadable' as const });

export type MachinePlan = { at: string; expectedBytes: number; take: CleanupPlanWire['take']; skips: CleanupPlanWire['skips'] };

/* Asks every node of the machine for its plan and keeps it as the one the owner may have carried out. Throws when none planned. */
export async function planMachine(ctx: Ctx, machineId: string, personId: string, nodes: NodeIdentity[], none: () => Error): Promise<MachinePlan> {
  const answers = await Promise.all(nodes.map(async node => ({ node, answer: await ask(ctx, node, 'disk.cleanup.planned', requestId => ({ type: 'disk.cleanup.plan', requestId }), PLAN_WAIT_MS) })));
  const planned = answers.flatMap(({ node, answer }) => (answer?.plan ? [{ node, plan: answer.plan }] : []));
  if (!planned.length) {
    const why = answers.map(({ answer }) => answer?.error).find(Boolean);
    if (why) throw new ApiError(409, 'conflict', `The machine could not plan a cleaning of its disk: ${why}`);
    throw none();
  }
  const now = ctx.clock();
  const at = new Date(now).toISOString();
  previewsOf(ctx, now).set(machineId, { at, personId, nodes: planned.map(({ node, plan }) => ({ node, planAt: plan.at })) });
  const missed = answers.filter(({ answer }) => !answer?.plan).map(({ node }) => silent(node));
  return {
    at,
    expectedBytes: planned.reduce((sum, { plan }) => sum + plan.expectedBytes, 0),
    take: planned.flatMap(({ node, plan }) => named(node, plan.take)),
    skips: [...planned.flatMap(({ node, plan }) => named(node, plan.skips)), ...missed],
  };
}

/* Looks up the plan the owner saw at previewAt without consuming it: null when superseded, another person's, or expired. */
export function peekPreview(ctx: Ctx, machineId: string, personId: string, previewAt: string): Preview | null {
  const now = ctx.clock();
  const preview = previewsOf(ctx, now).get(machineId);
  if (!preview || preview.at !== previewAt || preview.personId !== personId || now - Date.parse(preview.at) > PREVIEW_MS) return null;
  return preview;
}

/* Consumes the plan the owner saw at previewAt once at least one planned node is on the line to run it. */
export function takePreview(ctx: Ctx, machineId: string, personId: string, previewAt: string): Preview | null {
  const preview = peekPreview(ctx, machineId, personId, previewAt);
  if (!preview) return null;
  previewsOf(ctx).delete(machineId);
  return preview;
}

/* Whether any node that participated in the preview is online now. */
export const hasOnlinePreviewNode = (preview: Preview, online: NodeIdentity[]): boolean =>
  preview.nodes.some(({ node }) => online.some(live => keyOf(live) === keyOf(node)));

const STATES: CleanupResultWire['state'][] = ['complete', 'partial', 'interrupted'];

export type MachineResult = CleanupResultWire;
type Done = { node: NodeIdentity; result: CleanupResultWire };

/* Asks each node of the plan that is on the line to carry out its own in the areas named, and waits for them. */
function askToClean(ctx: Ctx, preview: Preview, online: NodeIdentity[], areas: Extract<ServerMessage, { type: 'disk.cleanup.run' }>['areas']) {
  const asking = preview.nodes.filter(({ node }) => online.some(live => keyOf(live) === keyOf(node)));
  return Promise.all(asking.map(async ({ node, planAt }) => ({ node, answer: await ask(ctx, node, 'disk.cleanup.done', requestId => ({ type: 'disk.cleanup.run', requestId, planAt, areas }), CLEAN_WAIT_MS) })));
}

function newestAfter(done: Done[]): CleanupResultWire['after'] {
  const stamp = (m: CleanupResultWire['after']) => (m.measuredAt ? Date.parse(m.measuredAt) : -Infinity);
  return done.reduce((best, { result }) => (stamp(result.after) >= stamp(best) ? result.after : best), done[0]!.result.after);
}

/* What the nodes did, as one: the worst of their states, partial too while a node of the plan did nothing; the sums of
   their bytes; what went and what stayed, a node that did nothing as all of it; the disk before the first and newest after. */
function together(preview: Preview, done: Done[]): MachineResult {
  const idle = preview.nodes.filter(({ node }) => !done.some(one => keyOf(one.node) === keyOf(node))).map(({ node }) => node);
  const states = [...done.map(({ result }) => result.state), ...(idle.length ? ['partial' as const] : [])];
  const first = done[0]!.result;
  return {
    state: STATES[Math.max(...states.map(state => STATES.indexOf(state)))]!,
    scope: first.scope,
    expectedBytes: done.reduce((sum, { result }) => sum + result.expectedBytes, 0),
    actualBytes: done.reduce((sum, { result }) => sum + result.actualBytes, 0),
    released: done.flatMap(({ node, result }) => named(node, result.released)),
    skips: [...done.flatMap(({ node, result }) => named(node, result.skips)), ...idle.map(silent)],
    before: first.before,
    after: newestAfter(done),
  };
}

/* Has the nodes of the plan carry it out and puts their results together: throws 409 on a reported node error, returns
   stale_plan when every answering node had another plan, or null when none answered. */
export async function cleanMachine(ctx: Ctx, preview: Preview, online: NodeIdentity[], areas: Extract<ServerMessage, { type: 'disk.cleanup.run' }>['areas']): Promise<MachineResult | 'stale_plan' | null> {
  const answers = await askToClean(ctx, preview, online, areas);
  const done = answers.flatMap(({ node, answer }) => (answer?.result ? [{ node, result: answer.result }] : []));
  if (done.length) return together(preview, done);
  if (answers.some(({ answer }) => answer?.error === 'stale_plan')) return 'stale_plan';
  const why = answers.map(({ answer }) => answer?.error).find(Boolean);
  if (why) throw new ApiError(409, 'conflict', `The machine could not clean its disk: ${why}`);
  return null;
}
