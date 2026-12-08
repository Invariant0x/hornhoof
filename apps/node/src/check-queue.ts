import { AsyncLocalStorage } from 'node:async_hooks';
import { CheckClient, lightCheckOf, type CheckHold, type CheckLease, type SlotOptions } from './check-client.js';

export type { CheckOptions } from '@hornhoof/protocol';

let client: CheckClient | null = null;
const leased = new AsyncLocalStorage<{ lease: CheckLease; active: boolean }>();
const leases = new Map<string, { lease: CheckLease; agentId: string | undefined; active: boolean; children: Set<Promise<unknown>> }>();

/* What holds checks back, by who holds them, in the order they came: every check; heavy work alone, which a light check of
   types, style or named test files goes on through, as a disk short of what heavy work needs does (#2083); or the work that
   keeps room in the machine's disk budget, which a short check of named files keeps none of, as a spent budget does (#2374). */
const blocked = new Map<number, CheckHold>();
let recheckDisk: (() => Promise<void>) | null = null;
/* What keeps a heavy check's room in the machine's disk budget from before it queues until it ends, and gives it back (#2374);
   light: a check of types, style or named test files, which needs only a few GB of the node's disk free (#2083). */
type ReserveDisk = (signal?: AbortSignal, light?: boolean) => Promise<() => void>;
let reserveDisk: ReserveDisk | null = null;
export function setDiskReserve(next: ReserveDisk | null): void {
  reserveDisk = next;
}
export function setCheckClient(next: CheckClient | null): void {
  client = next;
  if (next) next.recheckRefusal = recheckDisk ?? undefined;
  else { blocked.clear(); recheckDisk = null; }
}
export function setDiskRecheck(next: (() => Promise<void>) | null): void {
  recheckDisk = next;
  if (client) client.recheckRefusal = next ?? undefined;
}
export function suspendCheckSlots(group: number, reason: string | null, holds: CheckHold['holds'] = 'all'): void {
  if (reason) blocked.set(group, { reason, holds }); else blocked.delete(group);
  client?.hold([...blocked.values()]);
}
/* Gives the slot of a lease back to the machine's queue now, with why (#2450). */
export function freeCheckLease(id: string, why: string): void { client?.free(id, why); }
/* Holds checks back while a check group is still being stopped: they wait for it, in line and new, and none is refused
   (#2450). */
export function pauseCheckSlots(group: number, reason: string | null): void {
  if (reason) blocked.set(group, { reason, holds: 'all', wait: true }); else blocked.delete(group);
  client?.hold([...blocked.values()]);
}
export function checkQueueOffline(): boolean { return !client?.isOnline(); }
export function checkSlotWaiting(agentId: string, jobId?: string | null): boolean { return client?.waiting(agentId, jobId) ?? false; }
export function currentCheckLease(): string | undefined { return leased.getStore()?.lease.id; }
export function currentCheckSignal(): AbortSignal | undefined { return leased.getStore()?.lease.signal; }

export async function reuseCheckLease<T>(id: string, agentId: string | undefined, signal: AbortSignal, run: (signal: AbortSignal) => Promise<T>): Promise<T> {
  const entry = leases.get(id);
  if (!entry?.active || entry.agentId !== agentId) throw new Error('The parent check slot is no longer active.');
  const context = { lease: { ...entry.lease, signal: AbortSignal.any([entry.lease.signal, signal]) }, active: true };
  const pending = Promise.resolve().then(() => leased.run(context, () => run(context.lease.signal)));
  entry.children.add(pending);
  try { return await pending; }
  finally { context.active = false; entry.children.delete(pending); }
}

/* A slot of the machine's queue for a check whose weight is not light, with its room kept in the machine's disk budget from
   before it queues; the room goes back when it gets no slot, and else when the check ends (#2374). A light check of types,
   style or named test files keeps its room all the same, as the budget admits it with the few GB of the node's disk it
   needs (#2083). */
async function slotWithRoom(queue: CheckClient, options: SlotOptions): Promise<{ lease: CheckLease; giveBack: () => void }> {
  const giveBack = options.weight === 'light' || !reserveDisk ? () => {} : await reserveDisk(options.signal, lightCheckOf(options));
  try { return { lease: await queue.acquire(options), giveBack }; } catch (err) { giveBack(); throw err; }
}

/* The callback covers checkout, dependency preparation, services, execution and cleanup.
   Use its signal for child processes: it includes both the caller's deadline and loss of the lease. */
export async function withCheckSlot<T>(run: (signal: AbortSignal) => Promise<T>, options: SlotOptions = {}): Promise<T> {
  options.signal?.throwIfAborted();
  const parent = leased.getStore();
  if (parent?.active) return reuseCheckLease(parent.lease.id, options.agentId ?? leases.get(parent.lease.id)?.agentId, options.signal ?? parent.lease.signal, run);
  if (!client) throw new Error('Machine check queue is not connected.');
  const { lease, giveBack } = await slotWithRoom(client, options);
  const context = { lease, active: true };
  const entry = { lease, agentId: options.agentId, active: true, children: new Set<Promise<unknown>>() };
  leases.set(lease.id, entry);
  return leased.run(context, async () => {
    try { lease.signal.throwIfAborted(); return await run(lease.signal); }
    finally {
      context.active = false; entry.active = false;
      await Promise.allSettled(entry.children);
      leases.delete(lease.id); lease.release(); giveBack();
    }
  });
}
