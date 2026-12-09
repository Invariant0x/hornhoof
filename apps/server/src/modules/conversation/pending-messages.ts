import { createHash } from 'node:crypto';
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { cleanDiagnostic, hideCredentialsIn } from '@hornhoof/protocol/redaction';
import { and, eq, isNull, sql } from 'drizzle-orm';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { fromDatabase, notConfirmed } from '../../db/confirm.js';
import { isLeaseRefused } from '../../db/net.js';
import { agentEvents, agents } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { ApiError, loggable } from '../../errors.js';
import { appendEvent, deliveredMessage, type WithEvent } from '../events/store.js';
import { returnAlongLine } from '../org/map-state.js';
import { deliveredAgentReceipt, sendTaskMessage, type SentMessage } from '../tasks/external-wait.js';
import { enqueueTurn, liveSaidTo, rememberLiveSaid } from './queue.js';
import { NoSubscription } from './turn-records.js';
import { keptRefusal, taskNamed, undeliveredRecord } from './undelivered.js';

/* How long Hornhoof keeps trying an employee message whose database write was not confirmed before telling the sender. */
export const PENDING_MESSAGE_DEADLINE_MS = 10 * 60_000;

const SPOOL_FILE = 'pending-messages.json';
const BROKE_OFF_CODES = new Set(['57014', '55P03', '40001', '40P01', '57P03', '53300']);
const SOCKET_CODES = new Set(['ECONNREFUSED', 'ECONNRESET', 'ETIMEDOUT']);

const PendingMessageShape = z.object({
  key: z.string(),
  companyId: z.string(),
  senderId: z.string(),
  senderName: z.string(),
  senderDepartmentId: z.string().nullable(),
  senderJobId: z.string(),
  recipientId: z.string(),
  recipientName: z.string(),
  recipientKind: z.string(),
  recipientDepartmentId: z.string().nullable(),
  task: z.union([z.number(), z.string()]).nullable(),
  letterTask: z.union([z.number(), z.string()]).nullable(),
  text: z.string(),
  prompt: z.string(),
  note: z.string(),
  queuedAt: z.number(),
  deadlineAt: z.number(),
  /* The running turn its words went into when the database then did not keep their record: they are not said again. */
  saidTo: z.string().nullable().optional(),
});

export type PendingMessage = z.infer<typeof PendingMessageShape>;

export type PulseSender = { id: string; departmentId: string | null };
export type PulseParty = PulseSender & { kind: string };

export type OutgoingEmployeeMessage = {
  companyId: string;
  senderJobId: string;
  me: PulseSender & { name: string };
  target: PulseParty & { name: string };
  ref: number | string | undefined;
  letter: { task?: number | string; text: string; note: string };
  prompt: string;
};

export type DeliveryAttempt =
  | { status: 'sent'; sent: SentMessage }
  | { status: 'queued'; text: string }
  | { status: 'refused'; text: string };

const codeOf = (err: object): string => {
  const { code } = err as { code?: unknown };
  return typeof code === 'string' ? code : '';
};

const isPassingDbCode = (code: string): boolean => BROKE_OFF_CODES.has(code) || code.startsWith('08');

const isPassingCause = (err: object, ofDb: boolean): boolean => {
  const code = codeOf(err);
  return isPassingDbCode(code) || (ofDb && SOCKET_CODES.has(code));
};

/* Whether a write failed because the database lost confirmation, timed out, hit a lock or conflict, or held no lease. */
export function brokeOff(error: unknown): boolean {
  if (isLeaseRefused(error) || notConfirmed(error)) return true;
  const ofDb = fromDatabase(error);
  for (let e: unknown = error; e && typeof e === 'object'; e = (e as { cause?: unknown }).cause) {
    if (isPassingCause(e, ofDb)) return true;
  }
  return false;
}

/* Stable receipt for one logical send from a turn, shared across Hornhoof retries and same-turn sender repeats. */
export function messageKey(senderTurnId: string, recipientId: string, task: number | string | undefined, text: string): string {
  const normalizedTask = task === undefined ? null : taskNamed(task);
  const digest = createHash('sha256').update(JSON.stringify([senderTurnId, recipientId, normalizedTask, text])).digest('hex');
  return `employee:${digest}`;
}

/* A message to the one above the sender on the map gives a result back along their line, kept with the message. */
export function givingBack(ctx: Ctx, companyId: string, me: string, to: string) {
  const gave = { back: false };
  const withMessage: WithEvent = async (tx, stored) => {
    gave.back = await returnAlongLine(tx, { agentId: me, to, sourceKey: `message:${stored.seq}`, sourceTaskId: null, returnedAt: stored.createdAt });
  };
  const told = () => {
    if (gave.back) ctx.bus.publish(companyId, { type: 'org' });
  };
  return { withMessage, told };
}

function pulseEndpoint(party: PulseSender, same: boolean) {
  return same ? { kind: 'agent' as const, id: party.id, departmentId: party.departmentId! } : { kind: 'department' as const, id: party.departmentId! };
}

export function publishMessagePulse(ctx: Pick<Ctx, 'bus'>, companyId: string, me: PulseSender, target: PulseParty): void {
  if (!me.departmentId) return;
  if (target.kind === 'orchestrator') {
    ctx.bus.publish(companyId, { type: 'pulse', from: { kind: 'department', id: me.departmentId }, to: { kind: 'orchestrator' } });
    return;
  }
  if (!target.departmentId) return;
  const same = me.departmentId === target.departmentId;
  ctx.bus.publish(companyId, { type: 'pulse', from: pulseEndpoint(me, same), to: pulseEndpoint(target, same) });
}

const memoryByCtx = new WeakMap<Ctx, Map<string, PendingMessage>>();
const sweeping = new WeakSet<Ctx>();

function memoryOf(ctx: Ctx): Map<string, PendingMessage> {
  const existing = memoryByCtx.get(ctx);
  if (existing) return existing;
  const created = new Map<string, PendingMessage>();
  memoryByCtx.set(ctx, created);
  return created;
}

const spoolDir = (ctx: Ctx): string | null => (existsSync(ctx.config.controlDir) ? ctx.config.controlDir : null);

function readSpool(dir: string | null): PendingMessage[] {
  if (!dir) return [];
  try {
    const parsed = z.array(PendingMessageShape).safeParse(JSON.parse(readFileSync(join(dir, SPOOL_FILE), 'utf8')));
    return parsed.success ? parsed.data : [];
  } catch {
    return [];
  }
}

function writeSpool(dir: string | null, items: PendingMessage[]): void {
  if (!dir) return;
  const path = join(dir, SPOOL_FILE);
  try {
    if (!items.length) {
      rmSync(path, { force: true });
      return;
    }
    const partial = `${path}.${process.pid}.tmp`;
    writeFileSync(partial, JSON.stringify(items), { mode: 0o600 });
    renameSync(partial, path);
  } catch {
    /* A read-only or missing folder falls back to agent_events and the running process map. */
  }
}

function rememberInSpool(ctx: Ctx, item: PendingMessage): PendingMessage {
  const dir = spoolDir(ctx);
  const mem = memoryOf(ctx);
  const known = mem.get(item.key) ?? readSpool(dir).find(entry => entry.key === item.key);
  const kept = known ?? item;
  mem.set(kept.key, kept);
  const merged = new Map<string, PendingMessage>(readSpool(dir).map(entry => [entry.key, entry]));
  merged.set(kept.key, kept);
  writeSpool(dir, [...merged.values()]);
  return kept;
}

function forgetPending(ctx: Ctx, key: string): void {
  memoryOf(ctx).delete(key);
  const dir = spoolDir(ctx);
  if (!dir) return;
  const remaining = readSpool(dir).filter(entry => entry.key !== key);
  writeSpool(dir, remaining);
}

const pendingEventMatch = (companyId: string, senderId: string, key: string) =>
  and(
    eq(agentEvents.companyId, companyId),
    eq(agentEvents.agentId, senderId),
    eq(agentEvents.kind, 'tool_result'),
    sql`${agentEvents.data}->'pendingMessage'->>'key' = ${key}`,
  );

/* The sender's row of a message, while it waits or once it is settled. */
const ownRowMatch = (item: PendingMessage) =>
  and(
    eq(agentEvents.companyId, item.companyId),
    eq(agentEvents.agentId, item.senderId),
    eq(agentEvents.kind, 'tool_result'),
    sql`(${agentEvents.data}->'pendingMessage'->>'key' = ${item.key} or ${agentEvents.data}->>'pendingMessageSettled' = ${item.key})`,
  );

const queuedReply = (recipientName: string, note: string): string =>
  cleanDiagnostic(`Queued for ${recipientName}: the database did not confirm the write yet, so Hornhoof will deliver this message once without another call and tell you if it cannot.${note}`);

async function keepPendingEvent(ctx: Ctx, item: PendingMessage): Promise<void> {
  const [found] = await ctx.db.select(idOnly(agentEvents)).from(agentEvents).where(ownRowMatch(item)).limit(1);
  if (found) return;
  const summary = queuedReply(item.recipientName, item.note);
  await appendEvent(ctx, { companyId: item.companyId, agentId: item.senderId, jobId: item.senderJobId, kind: 'tool_result', data: { ok: true, summary, pendingMessage: item } });
}

async function clearPendingEvent(ctx: Ctx, item: PendingMessage): Promise<void> {
  const summary = cleanDiagnostic(`Sent to ${item.recipientName}.`);
  await ctx.db.update(agentEvents).set({ data: { ok: true, summary, pendingMessageSettled: item.key } }).where(pendingEventMatch(item.companyId, item.senderId, item.key));
}

async function deletePendingEvent(ctx: Ctx, item: PendingMessage): Promise<void> {
  await ctx.db.delete(agentEvents).where(pendingEventMatch(item.companyId, item.senderId, item.key));
}

async function queuePendingMessage(ctx: Ctx, item: PendingMessage): Promise<void> {
  const clean = hideCredentialsIn(item);
  const kept = rememberInSpool(ctx, clean);
  await keepPendingEvent(ctx, kept).catch(() => undefined);
}

function buildPending(ctx: Ctx, msg: OutgoingEmployeeMessage, key: string): PendingMessage {
  const now = ctx.clock();
  return {
    key,
    companyId: msg.companyId,
    senderId: msg.me.id,
    senderName: msg.me.name,
    senderDepartmentId: msg.me.departmentId,
    senderJobId: msg.senderJobId,
    recipientId: msg.target.id,
    recipientName: msg.target.name,
    recipientKind: msg.target.kind,
    recipientDepartmentId: msg.target.departmentId,
    task: msg.ref === undefined ? null : taskNamed(msg.ref),
    letterTask: msg.letter.task === undefined ? null : msg.letter.task,
    text: msg.letter.text,
    prompt: msg.prompt,
    note: msg.letter.note,
    queuedAt: now,
    deadlineAt: now + PENDING_MESSAGE_DEADLINE_MS,
    saidTo: null,
  };
}

async function sendItem(ctx: Ctx, item: PendingMessage, back: ReturnType<typeof givingBack>, retrying: boolean): Promise<SentMessage> {
  const task = item.letterTask === null ? undefined : item.letterTask;
  const sent = await sendTaskMessage(
    ctx,
    { companyId: item.companyId, agentId: item.recipientId, task, actor: { agentId: item.senderId }, text: item.text },
    {
      companyId: item.companyId,
      agentId: item.recipientId,
      prompt: item.prompt,
      createdBy: null,
      message: { chatReceipt: item.key, personId: null, text: item.text, from: 'agent', name: item.senderName, by: item.senderId, byTurn: item.senderJobId },
      withMessage: back.withMessage,
    },
    { retrying, senderJobId: item.senderJobId },
  );
  if (!sent.repeated) {
    back.told();
    publishMessagePulse(
      ctx,
      item.companyId,
      { id: item.senderId, departmentId: item.senderDepartmentId },
      { id: item.recipientId, kind: item.recipientKind, departmentId: item.recipientDepartmentId },
    );
  }
  return sent;
}

async function retryOrQueue(ctx: Ctx, item: PendingMessage, back: ReturnType<typeof givingBack>): Promise<DeliveryAttempt> {
  try {
    return { status: 'sent', sent: await sendItem(ctx, item, back, true) };
  } catch (error) {
    if (error instanceof ApiError) return { status: 'refused', text: error.message };
    if (!brokeOff(error)) throw error;
    ctx.log.warn({ error: loggable(error) }, 'The database broke off a message an agent sent; Hornhoof queued it for delivery.');
    await queuePendingMessage(ctx, { ...item, saidTo: liveSaidTo(ctx, item.key) });
    return { status: 'queued', text: queuedReply(item.recipientName, item.note) };
  }
}

async function sendThenRetry(ctx: Ctx, item: PendingMessage, back: ReturnType<typeof givingBack>): Promise<DeliveryAttempt> {
  try {
    return { status: 'sent', sent: await sendItem(ctx, item, back, false) };
  } catch (error) {
    if (error instanceof ApiError) return { status: 'refused', text: error.message };
    if (!brokeOff(error)) throw error;
    return retryOrQueue(ctx, item, back);
  }
}

/* Sends an employee's message, retrying once on an unconfirmed commit and queueing durable delivery when the outage holds. */
export async function sendOrQueueEmployeeMessage(ctx: Ctx, msg: OutgoingEmployeeMessage): Promise<DeliveryAttempt> {
  const key = messageKey(msg.senderJobId, msg.target.id, msg.letter.task, msg.letter.text);
  const item = buildPending(ctx, msg, key);
  const attempt = await sendThenRetry(ctx, item, givingBack(ctx, item.companyId, item.senderId, item.recipientId));
  if (attempt.status !== 'queued') rememberLiveSaid(ctx, key, null);
  return attempt;
}

const PendingEventData = z.object({ pendingMessage: PendingMessageShape });

function parsePendingRow({ data }: { data: unknown }): PendingMessage[] {
  const parsed = PendingEventData.safeParse(data);
  return parsed.success ? [parsed.data.pendingMessage] : [];
}

function emptyOnBrokeOff(error: unknown): PendingMessage[] {
  if (brokeOff(error)) return [];
  throw error;
}

async function queryPendingEvents(ctx: Ctx): Promise<PendingMessage[]> {
  const rows = await ctx.db
    .select({ data: agentEvents.data })
    .from(agentEvents)
    .where(and(eq(agentEvents.kind, 'tool_result'), sql`${agentEvents.data}->'pendingMessage' is not null`));
  return rows.flatMap(parsePendingRow);
}

async function readPendingEvents(ctx: Ctx): Promise<PendingMessage[]> {
  return queryPendingEvents(ctx).catch((error: unknown) => emptyOnBrokeOff(error));
}

async function collectPending(ctx: Ctx): Promise<PendingMessage[]> {
  const byKey = new Map<string, PendingMessage>();
  for (const entry of readSpool(spoolDir(ctx))) byKey.set(entry.key, entry);
  for (const [key, entry] of memoryOf(ctx)) byKey.set(key, entry);
  for (const entry of await readPendingEvents(ctx)) byKey.set(entry.key, entry);
  return [...byKey.values()].sort((a, b) => a.queuedAt - b.queuedAt);
}

function noticeTaskLabel(task: number | string | null): string {
  if (task === null) return '';
  return typeof task === 'number' ? ` on #${task}` : ` on ${task}`;
}

const noticeOf = (item: PendingMessage, why: string): string =>
  cleanDiagnostic(`Hornhoof could not deliver your message to ${item.recipientName}${noticeTaskLabel(item.task)}: ${why}`);

/* Tells the sender once. A sender that can take no turn any more is not told: what failures reads stays. */
async function tellSenderUndelivered(ctx: Ctx, item: PendingMessage, text: string): Promise<void> {
  const receipt = `${item.key}:notice`;
  if (await deliveredMessage(ctx.db, item.companyId, item.senderId, receipt)) return;
  await enqueueTurn(ctx, {
    companyId: item.companyId,
    agentId: item.senderId,
    prompt: text,
    createdBy: null,
    message: { chatReceipt: receipt, personId: null, text, notification: { source: 'service', tasks: [], detail: { en: item.recipientName } } },
  }).catch((error: unknown) => {
    if (!(error instanceof NoSubscription || error instanceof ApiError)) throw error;
  });
}

function forgetSettled(ctx: Ctx, item: PendingMessage): false {
  forgetPending(ctx, item.key);
  rememberLiveSaid(ctx, item.key, null);
  return false;
}

async function settleDelivered(ctx: Ctx, item: PendingMessage): Promise<boolean> {
  await clearPendingEvent(ctx, item);
  forgetSettled(ctx, item);
  return true;
}

/* The sender's row becomes what failures reads of the message, with the notice still to go, in one write: a sweep that
   comes again finds it so and only tells the sender. A message no row held yet gets one. */
async function settleAsFailed(ctx: Ctx, item: PendingMessage, data: Record<string, unknown>): Promise<void> {
  const kept = { ...data, pendingMessage: item };
  const changed = await ctx.db.update(agentEvents).set({ data: kept }).where(pendingEventMatch(item.companyId, item.senderId, item.key)).returning(idOnly(agentEvents));
  if (changed.length === 0) await appendEvent(ctx, { companyId: item.companyId, agentId: item.senderId, jobId: item.senderJobId, kind: 'tool_result', data: kept });
}

/* Tells the sender, then marks the row settled: what failures reads of it stays. */
async function finishNotice(ctx: Ctx, item: PendingMessage, notice: string): Promise<false> {
  await tellSenderUndelivered(ctx, item, notice);
  await ctx.db
    .update(agentEvents)
    .set({ data: sql`(${agentEvents.data} - 'pendingMessage' - 'pendingNotice') || jsonb_build_object('pendingMessageSettled', ${item.key}::text)` })
    .where(pendingEventMatch(item.companyId, item.senderId, item.key));
  return forgetSettled(ctx, item);
}

async function failPending(ctx: Ctx, item: PendingMessage, reason: string, why: string): Promise<false> {
  const { summary, undelivered } = undeliveredRecord({ reason, recipient: item.recipientId, task: item.task });
  const notice = noticeOf(item, `${why}\n${summary}`);
  await settleAsFailed(ctx, item, { ok: false, summary, undelivered, pendingNotice: notice });
  return finishNotice(ctx, item, notice);
}

/* A refusal the sweep met: refusedMessage already kept the refusals failures reads, so only another one is kept here. */
async function refusedPending(ctx: Ctx, item: PendingMessage, error: ApiError): Promise<false> {
  const notice = noticeOf(item, error.message);
  const record = keptRefusal(error) ? {} : undeliveredRecord({ reason: error.reason ?? 'refused', recipient: item.recipientId, task: item.task });
  await settleAsFailed(ctx, item, { ok: false, summary: error.message, ...record, pendingNotice: notice });
  return finishNotice(ctx, item, notice);
}

async function recipientGoneRefusal(ctx: Ctx, item: PendingMessage): Promise<{ reason: string; text: string } | null> {
  const [target] = await ctx.db.select({ name: agents.name, switchedOffAt: agents.switchedOffAt }).from(agents).where(and(eq(agents.id, item.recipientId), eq(agents.companyId, item.companyId), isNull(agents.removedAt)));
  if (!target) return { reason: 'recipient_unknown', text: `There is no employee with id ${item.recipientId}.` };
  if (target.switchedOffAt) return { reason: 'switched_off', text: `${target.name} is switched off and takes no work until a person switches it on.` };
  return null;
}

async function senderStillExists(ctx: Ctx, item: PendingMessage): Promise<boolean> {
  const [sender] = await ctx.db.select(idOnly(agents)).from(agents).where(and(eq(agents.id, item.senderId), eq(agents.companyId, item.companyId), isNull(agents.removedAt)));
  return Boolean(sender);
}

const SettleState = z.object({ pendingMessageSettled: z.string().optional(), pendingNotice: z.string().optional() });

/* Where the sender's row of the message stands: settled, waiting for its notice to go, or still waiting to be sent. */
async function rowStateOf(ctx: Ctx, item: PendingMessage): Promise<{ settled: boolean; notice: string | null }> {
  const [row] = await ctx.db.select({ data: agentEvents.data }).from(agentEvents).where(ownRowMatch(item)).limit(1);
  const state = SettleState.safeParse(row?.data ?? {});
  const data = state.success ? state.data : {};
  return { settled: Boolean(data.pendingMessageSettled), notice: data.pendingNotice ?? null };
}

async function deliverPending(ctx: Ctx, item: PendingMessage): Promise<boolean> {
  if (item.saidTo) rememberLiveSaid(ctx, item.key, item.saidTo);
  try {
    await sendItem(ctx, item, givingBack(ctx, item.companyId, item.senderId, item.recipientId), true);
  } catch (error) {
    if (error instanceof ApiError) return refusedPending(ctx, item, error);
    throw error;
  }
  return settleDelivered(ctx, item);
}

/* A message whose record went in is completed, as its inbox letter or its task's wait, and settled; one past its deadline,
   or for a recipient gone meanwhile, is told to its sender; any other is sent. */
async function deliverOrFail(ctx: Ctx, item: PendingMessage, now: Date): Promise<boolean> {
  if (await deliveredAgentReceipt(ctx, item.companyId, item.recipientId, item.key)) return deliverPending(ctx, item);
  if (now.getTime() >= item.deadlineAt) return failPending(ctx, item, 'database_unconfirmed', 'the database did not confirm it before the retry deadline passed.');
  const gone = await recipientGoneRefusal(ctx, item);
  return gone ? failPending(ctx, item, gone.reason, gone.text) : deliverPending(ctx, item);
}

async function attemptPending(ctx: Ctx, item: PendingMessage, now: Date): Promise<boolean> {
  const state = await rowStateOf(ctx, item);
  if (state.settled) return forgetSettled(ctx, item);
  if (state.notice !== null) return finishNotice(ctx, item, state.notice);
  if (!(await senderStillExists(ctx, item))) {
    await deletePendingEvent(ctx, item);
    return forgetSettled(ctx, item);
  }
  return deliverOrFail(ctx, item, now);
}

async function handlePendingError(ctx: Ctx, item: PendingMessage, error: unknown): Promise<void> {
  if (brokeOff(error)) {
    await keepPendingEvent(ctx, item).catch(() => undefined);
    return;
  }
  ctx.log.error({ error: loggable(error) }, 'A queued employee message failed unexpectedly.');
}

/* Delivers pending unconfirmed employee messages, or tells their senders once their deadline passes. */
export async function deliverPendingMessages(ctx: Ctx, now = new Date(ctx.clock())): Promise<number> {
  if (sweeping.has(ctx)) return 0;
  sweeping.add(ctx);
  let delivered = 0;
  try {
    for (const item of await collectPending(ctx)) {
      const ok = await attemptPending(ctx, item, now).catch(async error => {
        await handlePendingError(ctx, item, error).catch(() => undefined);
        return false;
      });
      if (ok) delivered++;
    }
    return delivered;
  } finally {
    sweeping.delete(ctx);
  }
}
