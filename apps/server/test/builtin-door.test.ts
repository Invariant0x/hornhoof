import { createHmac, randomUUID } from 'node:crypto';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import type http from 'node:http';
import { join } from 'node:path';
import { eq } from 'drizzle-orm';
import type { FastifyRequest } from 'fastify';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { companies, machines, people } from '../src/db/schema.js';
import { visitorFromFront } from '../src/modules/keeper/doors.js';
import { builtinOf } from '../src/modules/nodes/hub.js';
import { identify } from '../src/modules/nodes/socket.js';
import { peerHeaders } from '../src/net/peer-door.js';
import { overPeerLink } from './builtin.js';
import { connectNode, listen, setUpCompany, testApp } from './helpers.js';

/* The node key makes the key of any machine's built-in node, and a machine whose owner came to see less than the whole
   company keeps it on disk. So the key alone names no built-in node: the way the request came does. The keeper alone
   writes the way: the sender's address, https for the public link, and the machine whose certificate the peer link saw.
   Made-up machines, people and addresses. */

/* The services of a compose install, as their names resolve there. */
const SERVICES = vi.hoisted<Record<string, string>>(() => ({ keeper: '172.30.0.2', node: '172.30.0.4', updater: '172.30.0.5', front: '172.30.0.6' }));
vi.mock('node:dns/promises', async importOriginal => {
  const real = await importOriginal<typeof import('node:dns/promises')>();
  const lookup = async (name: string, options: object) => (SERVICES[name] ? [{ address: SERVICES[name], family: 4 }] : real.lookup(name, options));
  return { ...real, lookup };
});
/* This container's own networks: the default network of the install, where its services are, beside loopback. */
vi.mock('node:os', async importOriginal => {
  const real = await importOriginal<typeof import('node:os')>();
  const networkInterfaces = () => ({
    lo: [{ address: '127.0.0.1', netmask: '255.0.0.0', family: 'IPv4', mac: '00:00:00:00:00:00', internal: true, cidr: '127.0.0.1/8' }],
    eth0: [{ address: '172.30.0.3', netmask: '255.255.255.0', family: 'IPv4', mac: '02:00:00:00:00:03', internal: false, cidr: '172.30.0.3/24' }],
  });
  return { ...real, networkInterfaces };
});

/* A machine where the service does not run: Docker asks the computer's own DNS for its name, which may give that name to
   a device of the local network. */
function namedOnTheNetwork(service: string, address: string): void {
  const before = SERVICES[service]!;
  SERVICES[service] = address;
  onTestFinished(() => {
    SERVICES[service] = before;
  });
}

const NODE_KEY = 'builtin-door-key-0123456789abcdef';
const OWN = 'a0'.repeat(16);
const DESK = 'b0'.repeat(16);
const NOWHERE = 'c0'.repeat(16);
const keyOf = (machine: string): string => `builtin.${machine}.${createHmac('sha256', NODE_KEY).update(`hornhoof builtin node ${machine}`).digest('hex')}`;
/* The server's own built-in node signs in with its machine's key, or bare as a node of a build before does. */
const OWN_KEYS = [NODE_KEY, keyOf(OWN)];

/* A company whose CEO works on the server, and Anna's desk: another machine that keeps a copy of the company's data. */
async function company(tunnelHost: string) {
  /* A server update writes who it waits for into the folder it shares with the updater. */
  const control = mkdtempSync(join(tmpdir(), 'hh-builtin-door-'));
  const { app, db } = await testApp({ NODE_KEY, TUNNEL_HOST: tunnelHost, HORNHOOF_MACHINE_ID: OWN, NODE_PING_MS: '2147483647', HORNHOOF_CONTROL_DIR: control });
  onTestFinished(() => app.close());
  await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const [anna] = await db.insert(people).values({ companyId: acme!.id, name: 'Anna', email: 'anna@example.com', status: 'active', scopeKind: 'company' }).returning();
  const [desk] = await db.insert(machines).values({ companyId: acme!.id, personId: anna!.id, machineKey: 'anna-desk-key', hostname: 'anna-desk', role: 'data', networkId: DESK }).returning();
  const sees = (scopeKind: 'company' | 'listed', status: 'active' | 'disabled' = 'active') => db.update(people).set({ scopeKind, status }).where(eq(people.id, anna!.id));
  return { app, db, desk: desk!.id, sees };
}

/* Who the app takes a request for: its key, the address it came from and what the keeper wrote on it. */
function asked(app: Awaited<ReturnType<typeof company>>['app'], key: string, from: string, headers: Record<string, string> = {}, services?: readonly string[]) {
  const req = { headers: { authorization: `Bearer ${key}`, ...headers }, raw: { socket: { remoteAddress: from } }, log: app.log } as unknown as FastifyRequest;
  return identify(app.ctx, req, services);
}

const through = (sender: string, more: Record<string, string> = {}) => ({ 'x-forwarded-for': sender, ...more });

/* A request through the front door of a machine that does not lead, as the app hears it: front names the sender, that
   machine's keeper writes what it believes of it, and the leader's peer door what the link says. The machine's services
   resolve to the same addresses as this install's. */
async function throughFrontDoorOf(row: string, sender: string): Promise<Record<string, string>> {
  const atKeeper = { headers: { 'x-forwarded-for': sender }, socket: { remoteAddress: SERVICES.front } } as unknown as http.IncomingMessage;
  const keeperWrote = await visitorFromFront('front')(atKeeper);
  return peerHeaders({ headers: keeperWrote } as unknown as http.IncomingMessage, { machine: row, role: 'data', serial: 'ab', until: new Date(0), address: '192.168.7.2' });
}

describe("the server's own built-in node", () => {
  it.each(OWN_KEYS)('is taken from the node service of this install, through the keeper, with %s', async key => {
    const { app } = await company('keeper');
    expect(await asked(app, key, SERVICES.keeper!, through(SERVICES.node!))).toEqual(builtinOf(OWN));
    /* An install from before the front door: the node reaches the app itself. */
    expect(await asked(app, key, SERVICES.node!)).toEqual(builtinOf(OWN));
    /* A server run by hand has no keeper, and its node on the same computer. */
    expect(await asked(app, key, '127.0.0.1')).toEqual(builtinOf(OWN));
    expect(await asked(app, key, '::1')).toEqual(builtinOf(OWN));
  });

  it.each(OWN_KEYS)('is taken from nowhere else with %s', async key => {
    const { app, desk } = await company('keeper');
    const refused = {
      'a computer of the network': asked(app, key, SERVICES.keeper!, through('192.168.7.20')),
      'a computer that reaches the keeper itself': asked(app, key, SERVICES.keeper!, through('172.30.0.1')),
      'the front door speaking for itself': asked(app, key, SERVICES.keeper!, through(SERVICES.front!)),
      'a computer that writes the address of the node itself': asked(app, key, '192.168.7.20', through(SERVICES.node!)),
      'the public link, whatever address it names': asked(app, key, SERVICES.keeper!, through(SERVICES.node!, { 'x-forwarded-proto': 'https' })),
      'the public link, naming loopback': asked(app, key, SERVICES.keeper!, through('127.0.0.1', { 'x-forwarded-proto': 'https' })),
      'a peer machine, naming the address of the node': asked(app, key, SERVICES.keeper!, through(SERVICES.node!, { 'x-hornhoof-via': desk })),
      "the keeper's own requests": asked(app, key, SERVICES.keeper!, through(SERVICES.node!, { 'x-hornhoof-via': 'keeper' })),
      'the updater, where only the node speaks': asked(app, key, SERVICES.keeper!, through(SERVICES.updater!)),
    };
    for (const [from, answer] of Object.entries(refused)) expect(await answer, from).toBeNull();
  });

  it.each(OWN_KEYS)("is refused to a computer of the network that the computer's DNS calls node, with %s", async key => {
    const { app } = await company('keeper');
    namedOnTheNetwork('node', '192.168.7.30');
    expect(await asked(app, key, SERVICES.keeper!, through('192.168.7.30'))).toBeNull();
    expect(await asked(app, key, '192.168.7.30')).toBeNull();
  });

  it('lets the updater of this install speak with the node key where its route names it', async () => {
    const { app } = await company('keeper');
    const ask = (sender: string) =>
      app.inject({ method: 'POST', url: '/api/nodes/update', remoteAddress: SERVICES.keeper!, headers: { authorization: `Bearer ${NODE_KEY}`, ...through(sender) }, payload: { scope: 'server' } });
    expect((await ask(SERVICES.updater!)).statusCode).toBe(200);
    expect((await ask(SERVICES.node!)).statusCode).toBe(200);
    expect((await ask('192.168.7.20')).statusCode).toBe(401);
    /* Where the updater does not run, its name says nothing of a computer of the network. */
    namedOnTheNetwork('updater', '192.168.7.30');
    expect((await ask('192.168.7.30')).statusCode).toBe(401);
  });

  it('keeps its live socket when someone else comes with the node key', async () => {
    const { app, desk } = await company('localhost');
    const url = await listen(app);
    const own = await connectNode(url, keyOf(OWN));
    onTestFinished(() => own.close());
    const strangers = [through('192.168.7.20'), through('127.0.0.1', { 'x-forwarded-proto': 'https' }), { 'x-hornhoof-via': desk }];
    for (const headers of strangers)
      for (const key of OWN_KEYS) await expect(connectNode(url, key, { headers }), `${key} ${JSON.stringify(headers)}`).rejects.toThrow(/401/);
    expect([own.ws.readyState, app.ctx.hub.isOnline(builtinOf(OWN))]).toEqual([own.ws.OPEN, true]);
    /* Its own next connection takes the place of this one, as before. */
    const next = await connectNode(url, NODE_KEY);
    onTestFinished(() => next.close());
    expect(await own.closed).toBe(4000);
  });
});

describe("another machine's built-in node", () => {
  it('is taken over the peer link of that machine while its owner sees the whole company', async () => {
    const { app, desk } = await company('localhost');
    const url = await listen(app);
    const node = await connectNode(url, keyOf(DESK), { headers: through(SERVICES.node!, overPeerLink(desk)) });
    onTestFinished(() => node.close());
    expect(app.ctx.hub.isOnline(builtinOf(DESK))).toBe(true);
  });

  it("is taken from that machine's node service through its front door, and refused to anyone else there with its key", async () => {
    const { app, desk } = await company('keeper');
    expect(await asked(app, keyOf(DESK), SERVICES.keeper!, await throughFrontDoorOf(desk, SERVICES.node!))).toEqual(builtinOf(DESK));
    for (const sender of ['192.168.7.30', SERVICES.updater!, SERVICES.front!])
      expect(await asked(app, keyOf(DESK), SERVICES.keeper!, await throughFrontDoorOf(desk, sender)), sender).toBeNull();
  });

  it("is refused to a computer of that machine's network that its DNS calls node, where no built-in node runs", async () => {
    const { app, desk } = await company('keeper');
    namedOnTheNetwork('node', '192.168.7.30');
    expect(await asked(app, keyOf(DESK), SERVICES.keeper!, await throughFrontDoorOf(desk, '192.168.7.30'))).toBeNull();
  });

  it("keeps its live socket when a visitor of that machine's front door comes with its key", async () => {
    const { app, desk } = await company('localhost');
    const url = await listen(app);
    const node = await connectNode(url, keyOf(DESK), { headers: overPeerLink(desk) });
    onTestFinished(() => node.close());
    await expect(connectNode(url, keyOf(DESK), { headers: through('192.168.7.30', { 'x-hornhoof-via': desk }) })).rejects.toThrow(/401/);
    expect([node.ws.readyState, app.ctx.hub.isOnline(builtinOf(DESK))]).toEqual([node.ws.OPEN, true]);
  });

  it('is taken for the owner of the company too, whatever their list of teams', async () => {
    const { app, db, desk, sees } = await company('keeper');
    await sees('listed');
    await db.update(people).set({ isOwner: true }).where(eq(people.name, 'Anna'));
    expect(await asked(app, keyOf(DESK), SERVICES.keeper!, overPeerLink(desk))).toEqual(builtinOf(DESK));
  });

  it('is refused once its owner came to see less, or was let go, and leaves the live socket alone', async () => {
    const { app, desk, sees } = await company('localhost');
    const url = await listen(app);
    const headers = overPeerLink(desk);
    const node = await connectNode(url, keyOf(DESK), { headers });
    onTestFinished(() => node.close());
    for (const [scope, status] of [['listed', 'active'], ['company', 'disabled']] as const) {
      await sees(scope, status);
      await expect(connectNode(url, keyOf(DESK), { headers }), `${scope} ${status}`).rejects.toThrow(/401/);
    }
    expect([node.ws.readyState, app.ctx.hub.isOnline(builtinOf(DESK))]).toEqual([node.ws.OPEN, true]);
  });

  it('is refused for a machine the company does not have, or took away', async () => {
    const { app, db, desk } = await company('keeper');
    const over = (key: string, via: string) => asked(app, key, SERVICES.keeper!, overPeerLink(via));
    expect(await over(keyOf(NOWHERE), desk)).toBeNull();
    expect(await over(keyOf(DESK), randomUUID()), 'a link of no machine row').toBeNull();
    expect(await asked(app, keyOf(NOWHERE), '127.0.0.1')).toBeNull();
    await db.update(machines).set({ revokedAt: new Date() }).where(eq(machines.id, desk));
    expect(await over(keyOf(DESK), desk)).toBeNull();
  });

  it("is refused over anything but that machine's own peer link", async () => {
    const { app, db, desk } = await company('keeper');
    const [acme] = await db.select().from(companies);
    const [ceo] = await db.select().from(people).where(eq(people.isOwner, true));
    const [other] = await db.insert(machines).values({ companyId: acme!.id, personId: ceo!.id, machineKey: 'ceo-box-key', hostname: 'ceo-box', role: 'data', networkId: NOWHERE }).returning();
    const refused = {
      "another machine's link, also one that may hold the keys": asked(app, keyOf(DESK), SERVICES.keeper!, overPeerLink(other!.id)),
      "anyone at that machine's front door but its node": asked(app, keyOf(DESK), SERVICES.keeper!, through('192.168.7.30', { 'x-hornhoof-via': desk })),
      'the public link': asked(app, keyOf(DESK), SERVICES.keeper!, through('203.0.113.9', { 'x-forwarded-proto': 'https' })),
      'a computer of the network': asked(app, keyOf(DESK), SERVICES.keeper!, through('192.168.7.30')),
      "this install's own node service": asked(app, keyOf(DESK), SERVICES.keeper!, through(SERVICES.node!)),
      'a computer that writes the link header itself': asked(app, keyOf(DESK), '192.168.7.20', overPeerLink(desk)),
      "the keeper's own requests": asked(app, keyOf(DESK), SERVICES.keeper!, { 'x-hornhoof-via': 'keeper' }),
    };
    for (const [from, answer] of Object.entries(refused)) expect(await answer, from).toBeNull();
  });
});
