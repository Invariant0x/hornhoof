import { randomUUID } from 'node:crypto';
import type { PhoneDevice, PhoneProblem, PhoneReply } from '@hornhoof/protocol';
import { and, eq, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { companyPhones } from '../../db/schema.js';
import { keyOf, nodeIdentity } from '../nodes/hub.js';
import { phoneCapable, phoneListCapable, phoneRequest } from './rpc.js';
import type { CompanyPhone } from './store.js';

/* ready: its computer is online and the adb of its node lists it as a connected device. not_connected: the node answered
   phone.list and its adb does not list the phone ready (missing, unauthorized or offline). computer_offline: its computer is
   offline or phone.list failed or timed out. A node that cannot say what its adb lists keeps its phones as its computer is,
   ready while it is online, as before. */
export type PhoneConnection = 'ready' | 'not_connected' | 'computer_offline';
/* A phone not there says why, when its node can tell: the adb server of its computer did not answer, adb lists it as
   unauthorized or offline, or does not list it. A node that cannot say which has not_listed for all of them but the first. */
export type PhoneLink = { connection: PhoneConnection; problem: PhoneProblem | null };
const link = (connection: PhoneConnection, problem: PhoneProblem | null = null): PhoneLink => ({ connection, problem });
const LISTED_AS: Partial<Record<PhoneDevice['status'], PhoneProblem>> = { unauthorized: 'unauthorized', offline: 'offline' };

/* One list request to a node at a time: whoever needs it while one is on its way waits for that same answer, if it asks
   about the same phones. Nothing is kept once the answer is in, so the next look asks adb again. */
type Listing = { serials: Set<string>; states: Promise<Map<string, PhoneLink>> };
const listings = new WeakMap<Ctx, Map<string, Listing>>();
const LIST_MAX = 100;

function recordBatch(found: Map<string, PhoneLink>, batch: string[], reply: PhoneReply): void {
  if (reply.status !== 'ok') {
    for (const serial of batch) found.set(serial, link('computer_offline'));
    return;
  }
  const listed = new Map((reply.devices ?? []).map(device => [device.serial, device.status]));
  for (const serial of batch) found.set(serial, reply.adbServer === 'down' ? link('not_connected', 'adb_down') : linkOf(listed.get(serial)));
}

function linkOf(status: PhoneDevice['status'] | undefined): PhoneLink {
  if (status === 'device') return link('ready');
  return link('not_connected', (status && LISTED_AS[status]) ?? 'not_listed');
}

async function connectionsOn(ctx: Ctx, nodeId: string, serials: string[]): Promise<Map<string, PhoneLink>> {
  const node = nodeIdentity(nodeId);
  const onNode = await ctx.db.select({ serial: companyPhones.serial }).from(companyPhones).where(and(eq(companyPhones.nodeId, nodeId), isNull(companyPhones.removedAt)));
  const asked = [...new Set([...serials, ...onNode.map(row => row.serial)])];
  const found = new Map<string, PhoneLink>();
  for (let at = 0; at < asked.length; at += LIST_MAX) {
    const batch = asked.slice(at, at + LIST_MAX);
    const reply = await phoneRequest(ctx, node, { type: 'phone.list', requestId: randomUUID(), serials: batch });
    recordBatch(found, batch, reply);
  }
  return found;
}

function listed(ctx: Ctx, nodeId: string, serials: string[]): Promise<Map<string, PhoneLink>> {
  const found = listings.get(ctx) ?? new Map<string, Listing>();
  listings.set(ctx, found);
  const key = keyOf(nodeIdentity(nodeId));
  const current = found.get(key);
  if (current && serials.every(serial => current.serials.has(serial))) return current.states;
  const listing: Listing = { serials: new Set(serials), states: connectionsOn(ctx, nodeId, serials) };
  found.set(key, listing);
  void listing.states.finally(() => { if (found.get(key) === listing) found.delete(key); }).catch(() => {});
  return listing.states;
}

export async function phoneLinks(ctx: Ctx, phones: CompanyPhone[]): Promise<Map<string, PhoneLink>> {
  const byNode = new Map<string, CompanyPhone[]>();
  for (const phone of phones) byNode.set(phone.nodeId, [...(byNode.get(phone.nodeId) ?? []), phone]);
  const links = new Map<string, PhoneLink>();
  await Promise.all([...byNode].map(async ([nodeId, onNode]) => {
    const node = nodeIdentity(nodeId);
    if (!phoneCapable(ctx, node)) { for (const phone of onNode) links.set(phone.id, link('computer_offline')); return; }
    if (!phoneListCapable(ctx, node)) { for (const phone of onNode) links.set(phone.id, link('ready')); return; }
    const states = await listed(ctx, nodeId, onNode.map(phone => phone.serial));
    for (const phone of onNode) links.set(phone.id, states.get(phone.serial) ?? link('computer_offline'));
  }));
  return links;
}

export async function phoneLink(ctx: Ctx, phone: CompanyPhone): Promise<PhoneLink> {
  return (await phoneLinks(ctx, [phone])).get(phone.id)!;
}

export async function phoneConnections(ctx: Ctx, phones: CompanyPhone[]): Promise<Map<string, PhoneConnection>> {
  return new Map([...await phoneLinks(ctx, phones)].map(([id, { connection }]) => [id, connection]));
}

export async function phoneConnection(ctx: Ctx, phone: CompanyPhone): Promise<PhoneConnection> {
  return (await phoneLink(ctx, phone)).connection;
}
