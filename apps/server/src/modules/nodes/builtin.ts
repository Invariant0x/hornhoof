import { and, eq, exists, inArray, isNotNull, isNull, or } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, jobs, machines, people, subscriptions, testParts } from '../../db/schema.js';
import { idOnly, only } from '../../db/selections.js';
import { heldBuiltins } from '../network/follow.js';
import { builtinOf, ownMachine, UNNAMED_BUILTIN } from './hub.js';

type Reader = Pick<Db, 'select'>;

/* The built-in node an API key's agent runs on: the one its program is on while that node is ready, so its folder and
   session go on there; else the one of the machine this server runs on; else the ready one whose machine stands first
   in the server order. A machine that installs its build now, or is next to, takes nothing new. ours: the machines, by
   network id, that work for the agent's department, whose ready nodes come first, unless it stays where its program is
   for the work in progress there, which a machine that installs its build keeps it from. The machine's network id, or
   null when no built-in node is ready. */
export async function pickBuiltin(ctx: Ctx, db: Reader, current: string | null, accepts?: (machine: string) => boolean, ours?: { machines: string[]; stays: boolean }): Promise<string | null> {
  const own = ownMachine(ctx.config);
  /* The key travels with the turn: another machine's node takes it only while that machine's owner may hold it. */
  const holders = await keyHolders(db);
  const there = (machine: string): boolean => (machine === own || holders.has(machine)) && (accepts?.(machine) ?? true) && ctx.hub.isReady(builtinOf(machine));
  if (ours?.machines.length) {
    const installing = await heldBuiltins(ctx, db);
    const takes = (machine: string): boolean => there(machine) && (machine === own || !installing.has(machine));
    const theirs = ours.machines.filter(takes);
    if (!(ours.stays && current !== null && takes(current))) {
      if (current && theirs.includes(current)) return current;
      if (theirs.length) return (await byServerOrder(db, theirs))[0]!;
    }
  }
  /* The machine this server runs on follows nobody's build, so its node is never held for an install. */
  if (current === own || current === null) {
    if (there(own)) return own;
  }
  const installing = await heldBuiltins(ctx, db);
  if (current && current !== own && there(current) && !installing.has(current)) return current;
  if (there(own)) return own;
  const ready = ctx.hub.builtins().filter(machine => machine !== own && there(machine) && !installing.has(machine));
  if (ready.length === 0) return null;
  return (await byServerOrder(db, ready))[0] ?? null;
}

/* The machines, by network id, whose built-in node may take an API key's turn besides the one this server runs on: those
   whose owner, active, sees the whole company now, as one who holds the company's data does (copies/holds.ts). A machine
   whose owner came to see less keeps its node key and still signs its node in (nodes/socket.ts), so its node is passed
   over whichever way a turn would reach it: as where the agent's program is, or as the ready one first in order. */
async function keyHolders(db: Reader, companyId?: string): Promise<Set<string>> {
  const rows = await db.select({ networkId: machines.networkId }).from(machines).innerJoin(people, eq(people.id, machines.personId))
    .where(and(isNull(machines.revokedAt), isNotNull(machines.networkId), eq(people.status, 'active'), or(eq(people.isOwner, true), eq(people.scopeKind, 'company')), companyId ? eq(machines.companyId, companyId) : undefined));
  return new Set(rows.flatMap(row => (row.networkId ? [row.networkId] : [])));
}

/* Why an API key's job does not go to a machine whose owner may not hold the key. */
export const KEY_NOT_HELD = "The machine this turn runs on may not hold the plan's API key: its owner no longer sees the whole company. Do the work in your own turn.";

/* Whether the built-in node of this machine may get the API key of this company with a job, however the job came to it: the
   server's own always, another machine's only while its owner, active, sees the whole company. None named is the server's
   own. Read only for another machine. */
export async function mayHoldKey(ctx: Ctx, db: Reader, companyId: string, machine: string | null): Promise<boolean> {
  return machine === null || machine === ownMachine(ctx.config) || (await keyHolders(db, companyId)).has(machine);
}

/* Machines by network id in the server order, those with no place last. */
async function byServerOrder(db: Reader, ready: string[]): Promise<string[]> {
  const rows = await db.select({ networkId: machines.networkId, order: machines.serverOrder }).from(machines).where(and(inArray(machines.networkId, ready), isNull(machines.revokedAt)));
  const orderOf = (machine: string): number => rows.find(row => row.networkId === machine)?.order ?? Infinity;
  return [...ready].sort((a, b) => orderOf(a) - orderOf(b) || (a < b ? -1 : 1));
}

export const BUILTIN_NAME = 'the built-in node';

/* What a built-in node is called where its work is listed: the server's own by its bare name, another by its machine's. */
export async function builtinName(ctx: Ctx, db: Reader, machine: string): Promise<string> {
  if (machine === ownMachine(ctx.config)) return BUILTIN_NAME;
  const [row] = await db.select(only(machines, 'hostname')).from(machines).where(and(eq(machines.networkId, machine), isNull(machines.revokedAt)));
  return row?.hostname ? `${BUILTIN_NAME} on ${row.hostname}` : BUILTIN_NAME;
}

/* Work from before each machine's built-in node was told apart ran on the one of the machine this server runs on. It is
   given that machine's id while the server still leads there, so that it stays that node's when the server moves:
   every open job of an API key, the agents whose program is there, and the parts of test runs it takes. An install
   that runs under no machine id has one built-in node and nothing to tell apart. */
export async function nameBuiltinWork(ctx: Ctx): Promise<void> {
  const own = ownMachine(ctx.config);
  if (own === UNNAMED_BUILTIN) return;
  const { db } = ctx;
  const keys = db.select(idOnly(subscriptions)).from(subscriptions).where(eq(subscriptions.kind, 'api_key'));
  await db.update(jobs).set({ builtinMachine: own }).where(and(isNull(jobs.builtinMachine), isNull(jobs.nodeId), inArray(jobs.status, ['queued', 'running']), inArray(jobs.subscriptionId, keys)));
  const ran = db.select(idOnly(jobs)).from(jobs).where(and(eq(jobs.agentId, agents.id), eq(jobs.subscriptionId, agents.subscriptionId), isNotNull(jobs.startedAt)));
  await db.update(agents).set({ builtinMachine: own }).where(and(isNull(agents.builtinMachine), isNull(agents.nodeId), inArray(agents.subscriptionId, keys), exists(ran)));
  await db.update(testParts).set({ builtinMachine: own }).where(and(isNull(testParts.builtinMachine), eq(testParts.builtin, true), inArray(testParts.status, ['queued', 'running'])));
}
