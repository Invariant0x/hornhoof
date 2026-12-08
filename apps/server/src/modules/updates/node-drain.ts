import { RESTART_LEASE_MS, states } from './drain-state.js';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { MachineDrain, type NodeWait } from '@hornhoof/protocol';
import { and, eq, isNotNull, isNull, ne, notInArray, or } from 'drizzle-orm';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { nodes } from '../../db/schema.js';
import { loggable } from '../../errors.js';
import { sendWaitingCalls } from '../calls/calls.js';
import { pumpWaiting } from '../conversation/queue.js';
import { identityOfKey, keyOf, ownBuiltin, sameNode, type NodeIdentity } from '../nodes/hub.js';
import { pumpTests } from '../testruns/runs.js';
import { hasLiveDrainWork } from './drain-live.js';
import { tellLongWait } from './drain-notice.js';
import { drainWork, namedWork, nodePlaces, type Place } from './drain-work.js';
/* heldAt: when this hold of the node began. A wait saved before this began when the server read it. noticed: the
   orchestrator heard that this hold runs long. open: the wait reached its limit, and the node takes turns again while it
   waits for a moment with nothing live on it (#2426). */
const Saved = z.object({ key: z.string(), boot: z.string().nullable(), view: MachineDrain, touched: z.number(), heldAt: z.number().default(() => Date.now()), noticed: z.boolean().default(false), open: z.boolean().default(false) });
type Saved = z.infer<typeof Saved>;
type Drain = { node: NodeIdentity; view: MachineDrain };
type Waiting = Extract<MachineDrain, { state: 'waiting' }>;
/* The work that holds a node, and whether any of it is live. */
type Found = { work: Awaited<ReturnType<typeof drainWork>>; live: boolean };
/* An installer that disappeared must not hold a node forever. Restarting gets longer for image/container startup. */
const REQUEST_LEASE_MS = 2 * 60_000;
/* How often the server looks at the nodes that wait. */
const ROUND_MS = 1000;
/* How long a node waits for its update before the orchestrator hears of it, once. */
const NOTICE_AFTER_MS = 30 * 60_000;

const bootTouched = (record: Saved, now: number): number => (record.view.state === 'waiting' ? now : record.touched);
const nodeReconnecting = (ctx: Ctx, node: NodeIdentity, now: number): boolean => !ctx.hub.isOnline(node) && now - ctx.startedAt.getTime() < REQUEST_LEASE_MS;

class NodeDrains {
  private readonly records = new Map<string, Saved>();
  private readonly boots = new Map<string, string>();
  private readonly pending = new Map<string, Promise<void>>();
  private readonly opening = new Set<string>();
  /* The nodes whose restart ran past what the orchestrator and the heads wait, for which they were woken. */
  private readonly woken = new Set<string>();
  /* The last write of the nodes' records, which the next one follows. */
  private recorded: Promise<void> = Promise.resolve();
  private readonly path: string;

  constructor(private readonly ctx: Ctx) {
    this.path = join(ctx.config.controlDir, 'node-drains.json');
    let raw: string;
    try { raw = readFileSync(this.path, 'utf8'); }
    catch (err) {
      if ((err as NodeJS.ErrnoException).code === 'ENOENT') return;
      throw err;
    }
    /* A damaged file only forgets the waits: each installer asks again, and the file is written anew. */
    /* A wait a build before saved for the server's built-in node names it by its bare word. */
    /* The lease of each wait counts from now: its updater asked on while this server restarted, and asks again once it answers (#2426). */
    try { for (const record of z.array(Saved).parse(JSON.parse(raw))) { const key = keyOf(this.nodeOf(record.key)); this.records.set(key, { ...record, key, open: false, touched: bootTouched(record, Date.now()) }); } }
    catch (err) { ctx.log.error({ error: loggable(err) }, `Could not read ${this.path}: no node waits for an update now.`); }
  }

  private nodeOf(key: string): NodeIdentity {
    return identityOfKey(key, ownBuiltin(this.ctx.config));
  }

  /* What holds the node now: none while a wait at its limit dispatches the turns it held back; its drain stands before and
     after so Operations hears no behind-node alarm while an updater waits (#2426). */
  view(node: NodeIdentity): MachineDrain | null {
    const record = this.records.get(keyOf(node));
    if (!record || (this.opening.has(record.key) && record.view.state === 'waiting')) return null;
    return record.view;
  }

  all(): Drain[] {
    return [...this.records.values()].map(r => ({ node: this.nodeOf(r.key), view: r.view }));
  }

  heldLong(node: NodeIdentity): boolean {
    const record = this.records.get(keyOf(node));
    return record ? this.overHold(record) : false;
  }

  /* A node that waits for an update takes no turn of theirs, up to the limit of its wait. One an updater was told is free
     restarts within the limit, from when it was told; past it, see nodeHeldFrom. */
  private overHold(record: Saved): boolean {
    return record.view.state === 'restarting' && Date.now() - Date.parse(record.view.since) >= this.ctx.config.nodeLeaderHoldMs;
  }

  async request(node: NodeIdentity): Promise<MachineDrain> {
    const key = keyOf(node);
    const at = Date.now();
    let record = this.records.get(key);
    if (!record) {
      record = { key, boot: this.boots.get(key) ?? null, view: { state: 'waiting', turnsLeft: 0, partsLeft: 0, since: new Date(at).toISOString() }, touched: at, heldAt: at, noticed: false, open: false };
      this.records.set(key, record);
      try { this.save(); }
      catch (err) { this.records.delete(key); throw err; }
      this.record();
    }
    record.touched = at;
    await this.check(record, true);
    return record.view;
  }

  hello(node: NodeIdentity, boot: string | undefined): void {
    const key = keyOf(node);
    if (boot) this.boots.set(key, boot);
    const record = this.records.get(key);
    if (record?.view.state === 'restarting' && boot && boot !== record.boot) this.cancel(node);
  }

  cancel(node: NodeIdentity): void {
    if (!this.records.delete(keyOf(node))) return;
    this.woken.delete(keyOf(node));
    this.save();
    this.record();
    this.wake();
  }

  tick(): void {
    for (const record of this.records.values()) {
      const lease = record.view.state === 'restarting' ? RESTART_LEASE_MS : REQUEST_LEASE_MS;
      if (Date.now() - record.touched > lease) { this.cancel(this.nodeOf(record.key)); continue; }
      this.wakeLeaders(record);
      void this.check(record).catch(err => this.ctx.log.error({ error: loggable(err) }, 'Could not check a node waiting for an update.'));
    }
  }

  /* Once, at the limit: nothing else starts the turns of the orchestrator and the heads that the restart kept waiting. */
  private wakeLeaders(record: Saved): void {
    if (this.woken.has(record.key) || !this.overHold(record)) return;
    this.woken.add(record.key);
    this.wake();
  }

  /* asked: an updater asks now, and hears the answer. */
  private check(record: Saved, asked = false): Promise<void> {
    const prior = this.pending.get(record.key) ?? Promise.resolve();
    const next = prior.catch(() => {}).then(() => this.advance(record, asked));
    this.pending.set(record.key, next);
    void next.finally(() => { if (this.pending.get(record.key) === next) this.pending.delete(record.key); }).catch(() => {});
    return next;
  }

  private async advance(record: Saved, asked: boolean): Promise<void> {
    if (this.records.get(record.key) !== record || record.view.state !== 'waiting') return;
    const now = Date.now();
    const found = await this.workOf(record, this.nodeOf(record.key), now);
    if (!found) return;
    record.view = this.next(record.view, found, asked, now);
    if (record.view.state === 'restarting') this.sayHung(record, found.work);
    else await this.openAtLimit(record, now);
    const notice = this.noticeDue(record, found.live, now);
    this.save();
    if (notice) await this.tellLong(record, found.work);
  }

  /* A node restarts only for an updater told it is free. Until one asks, the node waits with nothing left on it, and the
     hold ends with the lease of a wait: an updater that went away never restarts it. The node takes no new turn meanwhile,
     so its work ends. A live turn is never cut: at the limit of the wait the node takes turns again, so one long turn
     never holds the others longer, and it updates at the first moment nothing live runs on it (#2426). */
  private next(view: Waiting, { work, live }: Found, asked: boolean, now: number): MachineDrain {
    if (!live && asked) return { state: 'restarting', since: new Date(now).toISOString() };
    return live ? { ...view, turnsLeft: work.turnsLeft, partsLeft: work.partsLeft } : { ...view, turnsLeft: 0, partsLeft: 0 };
  }

  /* At the limit of the wait: dispatch the turns the drain held back, then resume holding new turns for the next window. */
  private async openAtLimit(record: Saved, now: number): Promise<void> {
    if (now - record.heldAt < this.ctx.config.nodeUpdateWaitMs) return;
    const since = new Date(record.heldAt).toISOString();
    record.heldAt = now;
    this.ctx.log.info({ node: record.key, since }, `Node ${record.key} has waited for its update since ${since}: it takes turns again, and updates once nothing live runs on it.`);
    this.opening.add(record.key);
    try {
      await Promise.all([pumpWaiting(this.ctx), pumpTests(this.ctx), sendWaitingCalls(this.ctx)]);
    } catch (err) {
      this.ctx.log.error({ error: loggable(err) }, 'Could not resume work after a node stopped waiting for an update.');
    } finally {
      this.opening.delete(record.key);
    }
  }

  /* Work the database still holds as running on a node that goes to its update showed no sign of life lately: the log says
     which, as it stops with the node. */
  private sayHung(record: Saved, work: Found['work']): void {
    if (!work.turns.length && !work.parts.length) return;
    const turns = work.turns.map(t => t.id).join(', ') || 'none';
    this.ctx.log.warn({ node: record.key, turns, parts: work.parts.length }, `Node ${record.key} goes to its update with work that showed no sign of life lately: turns ${turns} and ${work.parts.length} test parts stop with it.`);
  }

  /* Once in a hold, when live work has kept the node waiting for half an hour. */
  private noticeDue(record: Saved, live: boolean, now: number): boolean {
    const due = live && record.view.state === 'waiting' && !record.noticed && now - record.heldAt >= NOTICE_AFTER_MS;
    if (due) record.noticed = true;
    return due;
  }

  private tellLong(record: Saved, work: Found['work']): Promise<void> {
    return tellLongWait(this.ctx, this.nodeOf(record.key), work, record.heldAt, record.heldAt + this.ctx.config.nodeUpdateWaitMs)
      .catch(err => this.ctx.log.error({ error: loggable(err) }, 'Could not tell the orchestrator that a node waits long for its update.'));
  }

  /* The work that holds the node and whether any of it is live, or null when this hold ended meanwhile. Right after the
     server starts, a disconnected node gets the lease window to reconnect its WebSocket before silent-turn checks apply. */
  private async workOf(record: Saved, node: NodeIdentity, now: number): Promise<Found | null> {
    const work = await drainWork(this.ctx, node);
    if (this.records.get(record.key) !== record) return null;
    const live = (work.turns.length > 0 || work.parts.length > 0) && (nodeReconnecting(this.ctx, node, now) || (await hasLiveDrainWork(this.ctx, node, now)));
    return this.records.get(record.key) === record ? { work, live } : null;
  }

  private save(): void {
    mkdirSync(this.ctx.config.controlDir, { recursive: true });
    const next = `${this.path}.new`;
    writeFileSync(next, JSON.stringify([...this.records.values()]), { mode: 0o600 });
    renameSync(next, this.path);
  }

  /* In the record of each node, since when it waits for an update: the database says why a node is not updated yet. Each
     write sets them all as they are when it runs, after the one before, so the last one stands. A built-in node has no
     record; the screens say it. */
  record(): void {
    this.recorded = this.recorded.then(() => this.writeRecords()).catch(err => this.ctx.log.error({ error: loggable(err) }, 'Could not record which nodes wait for an update.'));
  }

  private async writeRecords(): Promise<void> {
    const waits = [...this.records.values()].flatMap(r => {
      const node = this.nodeOf(r.key);
      return node.kind === 'node' ? [{ id: node.nodeId, since: new Date(r.heldAt) }] : [];
    });
    const others = waits.length ? notInArray(nodes.id, waits.map(w => w.id)) : undefined;
    await this.ctx.db.update(nodes).set({ updateWaitSince: null }).where(and(isNotNull(nodes.updateWaitSince), others));
    for (const { id, since } of waits) await this.ctx.db.update(nodes).set({ updateWaitSince: since }).where(and(eq(nodes.id, id), or(isNull(nodes.updateWaitSince), ne(nodes.updateWaitSince, since))));
  }

  private wake(): void {
    void Promise.all([pumpWaiting(this.ctx), pumpTests(this.ctx), sendWaitingCalls(this.ctx)]).catch(err => this.ctx.log.error({ error: loggable(err) }, 'Could not resume work after a node stopped waiting for an update.'));
  }
}

/* What it knows of the nodes is read on any machine; its rounds change turns and runs, so they go only while the app leads. */
export function startNodeDrains(ctx: Ctx): void {
  const drains = new NodeDrains(ctx);
  states.set(ctx.config, drains);
  let timer: NodeJS.Timeout | null = null;
  ctx.mode.whenLead(
    () => {
      /* The records may say less or more than the file, as after a damaged one: they follow it. */
      drains.record();
      timer = setInterval(() => drains.tick(), ROUND_MS);
      timer.unref();
    },
    () => {
      if (timer) clearInterval(timer);
      timer = null;
    },
  );
}

/* Of each node this company sees, what it waits for and until when: the built-in node and the company's own, the built-in
   one first. Other companies' work on the built-in node counts in its numbers and has no names. */
export async function nodeWaits(ctx: Ctx, companyId: string): Promise<NodeWait[]> {
  const drains = states.get(ctx.config)?.all() ?? [];
  const ids = drains.flatMap(d => (d.node.kind === 'node' ? [d.node.nodeId] : []));
  const places = await nodePlaces(ctx, companyId, ids);
  const seen = drains.filter(d => d.node.kind === 'builtin' || places.has(d.node.nodeId));
  const waits = await Promise.all(seen.map(d => nodeWait(ctx, companyId, d, d.node.kind === 'node' ? places.get(d.node.nodeId) : undefined)));
  return waits.sort((a, b) => placeOrder(a).localeCompare(placeOrder(b)));
}

async function nodeWait(ctx: Ctx, companyId: string, { node, view }: Drain, place: Place | undefined): Promise<NodeWait> {
  const work = view.state === 'restarting' ? [] : namedWork(await drainWork(ctx, node), companyId);
  /* The server's own built-in node goes by its bare word, as the screens know it. */
  return { node: sameNode(node, ownBuiltin(ctx.config)) ? 'builtin' : keyOf(node), provider: place?.provider ?? null, hostname: place?.hostname ?? null, drain: view, work };
}

const placeOrder = (wait: NodeWait): string => (wait.hostname === null ? '' : `${wait.hostname} ${wait.provider ?? ''} ${wait.node}`);
export { nodeDrain, nodeHeld, nodeHeldLong, nodeHeldFrom, machineDrain, requestNodeDrain, cancelNodeDrain, nodeDrainHello } from './drain-state.js';
