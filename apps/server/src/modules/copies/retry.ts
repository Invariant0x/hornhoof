import type { Ctx } from '../../app.js';
import { ApiError } from '../../errors.js';
import { gaveUpOf, noteOldDatabases, oldDatabasesOf, type OldDatabase } from './measured.js';

/* The machines whose copy the CEO asked for again by hand, after their keeper gave it up or could not read copy-state.json.
   The leader keeps the request in memory and tells the keeper in its next order, until the keeper says it is making a copy
   again (or, for an unreadable state file, reports back after re-reading it once): a leader that restarts first forgets it,
   and the CEO asks once more. */
const asked = new WeakMap<Ctx, Map<string, { sent: boolean }>>();

const notGivenUp = () => new ApiError(409, 'conflict', "This machine's copy was not given up.", 'copy_not_given_up');

/* Asks for a new copy of a machine whose keeper said it gave its copy up or could not read its state file. */
export function askCopyRetry(ctx: Ctx, machineId: string): void {
  if (!gaveUpOf(ctx, machineId)) throw notGivenUp();
  const known = asked.get(ctx) ?? new Map<string, { sent: boolean }>();
  known.set(machineId, { sent: false });
  asked.set(ctx, known);
}

/* Whether the CEO asked for this machine's copy again and its keeper has not taken that up yet. */
export const copyRetryAsked = (ctx: Ctx, machineId: string): boolean => asked.get(ctx)?.has(machineId) === true;

/* Marks that the machine's keeper fetched an order carrying retry: true. */
export function noteCopyRetrySent(ctx: Ctx, machineId: string): void {
  const entry = asked.get(ctx)?.get(machineId);
  if (entry) entry.sent = true;
}

export const copyRetrySent = (ctx: Ctx, machineId: string): boolean => asked.get(ctx)?.get(machineId)?.sent === true;

/* The keeper's word that its copy is not given up any more, that it re-read an unreadable state file, or that the machine has none. */
export function copyRetryTaken(ctx: Ctx, machineId: string): void {
  asked.get(ctx)?.delete(machineId);
}

/* Kept hornhoof_old_<stamp> databases a human owner or CEO confirmed for permanent deletion on each machine (#2411). */
const dropAsked = new WeakMap<Ctx, Map<string, Set<string>>>();
const dropConfirmed = new WeakMap<Ctx, Map<string, Set<string>>>();

const unknownOldDb = () =>
  new ApiError(409, 'conflict', 'This old database is not listed on this machine.');
const ledOldDb = () =>
  new ApiError(409, 'conflict', 'This old database once ran the company server without a handover and cannot be deleted here.');
const stateUnreadable = () =>
  new ApiError(409, 'conflict', "This machine's copy cannot read its state file, so none of its old databases is deleted until it can.");

function addMachineDbName(store: WeakMap<Ctx, Map<string, Set<string>>>, ctx: Ctx, machineId: string, name: string): void {
  const byMachine = store.get(ctx) ?? new Map<string, Set<string>>();
  const names = byMachine.get(machineId) ?? new Set<string>();
  names.add(name);
  byMachine.set(machineId, names);
  store.set(ctx, byMachine);
}

function wasDropConfirmed(ctx: Ctx, machineId: string, name: string): boolean {
  return dropConfirmed.get(ctx)?.get(machineId)?.has(name) === true;
}

export function askDropOldDatabase(ctx: Ctx, machineId: string, name: string): void {
  if (gaveUpOf(ctx, machineId)?.why === 'state') throw stateUnreadable();
  const found = oldDatabasesOf(ctx, machineId)?.find(db => db.name === name);
  if (!found) {
    if (wasDropConfirmed(ctx, machineId, name)) return;
    throw unknownOldDb();
  }
  if (found.why === 'led') throw ledOldDb();
  addMachineDbName(dropAsked, ctx, machineId, name);
  addMachineDbName(dropConfirmed, ctx, machineId, name);
}

export function oldDatabasesToDrop(ctx: Ctx, machineId: string): string[] {
  return [...(dropAsked.get(ctx)?.get(machineId) ?? [])];
}

export function reconcileOldDatabases(ctx: Ctx, machineId: string, list: OldDatabase[]): void {
  noteOldDatabases(ctx, machineId, list);
  const pending = dropAsked.get(ctx)?.get(machineId);
  if (!pending) return;
  const present = new Set(list.map(db => db.name));
  for (const name of [...pending]) {
    if (!present.has(name)) pending.delete(name);
  }
  if (pending.size === 0) dropAsked.get(ctx)?.delete(machineId);
}

/* A machine whose copy cannot read its state file cannot tell which old database a swap or the leader still holds: what
   was asked of it is forgotten, and a person asks again once it reads the file. */
export function forgetOldDatabaseDrops(ctx: Ctx, machineId: string): void {
  dropAsked.get(ctx)?.delete(machineId);
}

export function clearOldDatabaseDrops(ctx: Ctx, machineId: string): void {
  noteOldDatabases(ctx, machineId, null);
  forgetOldDatabaseDrops(ctx, machineId);
  dropConfirmed.get(ctx)?.delete(machineId);
}
