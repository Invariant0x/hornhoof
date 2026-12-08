import { eq, inArray } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { companies, machines, nodes, people } from '../src/db/schema.js';
import { computerTold, sameComputers } from '../src/modules/network/server-machine.js';
import { hostIdOf } from '../src/modules/network/join.js';
import { VIA } from '../src/modules/network/via.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* #2162: one computer keeps a copy of the company's data in a server install of its own and runs the company's nodes in
   the core of the machine it joined as. The server that leads runs on another computer, so nothing of its own says the
   two records are one computer: the install's keeper reports which computer it runs on, and the list names on the
   install the machine joined from it. The records stay as they are. Synthetic keys and names only. */

const TWIN_KEY = 'twin-0001-key-00000000000000000';
const OTHER_KEY = 'other-0002-key-0000000000000000';
const INSTALL_KEY = `server:${'5a'.repeat(16)}`;
/* The server that leads runs on another computer, under an id of its own: its own server row is the one it hides. */
const LEADER_ID = 'c3'.repeat(16);
const keeperOf = (machine: string) => ({ remoteAddress: '127.0.0.1', headers: { [VIA]: machine, 'x-hornhoof-keeper': '1' } });

async function oneCompany() {
  /* A keeper's request comes from the tunnel's address, as in every test of the network routes. */
  const { app, db } = await testApp({ HORNHOOF_MACHINE_ID: LEADER_ID, TUNNEL_HOST: 'localhost' });
  const ceo = await setUpCompany(app);
  const [company] = await db.select().from(companies);
  const [owner] = await db.select().from(people);
  const row = async (values: Partial<typeof machines.$inferInsert> & { machineKey: string }) =>
    (await db.insert(machines).values({ companyId: company!.id, personId: owner!.id, hostname: 'twin-box', os: 'linux', arch: 'x86_64', kind: 'computer', ...values }).returning())[0]!;
  const listed = async () => {
    const res = await app.inject({ url: '/api/machines', ...as(ceo) });
    expect(res.statusCode).toBe(200);
    return res.json().machines as { id: string; serverInstall: boolean; sameComputer?: string }[];
  };
  /* What the keeper of a machine reports, as one of this build or of a build before sends it. */
  const report = async (machine: string, payload: object) => {
    const res = await app.inject({ method: 'POST', url: '/api/network/report', payload, ...keeperOf(machine) });
    expect(res.statusCode, res.body).toBe(204);
  };
  const pairOf = async (install: string) => (await listed()).find(m => m.id === install)?.sameComputer ?? null;
  return { app, db, ceo, company: company!, owner: owner!, row, listed, report, pairOf };
}

/* The core of the machine joined from the computer, and the server install beside it that keeps a copy. */
const joinedRow = { machineKey: TWIN_KEY, networkId: hostIdOf(TWIN_KEY), role: 'worker' as const };
const installRow = { machineKey: INSTALL_KEY, networkId: '5a'.repeat(16), role: 'data' as const };

async function twoRecords() {
  const c = await oneCompany();
  return { ...c, joined: await c.row(joinedRow), install: await c.row(installRow) };
}

describe('a server install and the machine joined from its computer (#2162)', () => {
  it("names the machine joined from the computer the install's keeper reports, and keeps both records as they are", async () => {
    const c = await twoRecords();
    const nodeBefore = await c.db.insert(nodes).values({ companyId: c.company.id, machineId: c.joined.id, status: 'ready', version: '0.46.4' }).returning();
    const twins = () => c.db.select().from(machines).where(inArray(machines.id, [c.install.id, c.joined.id]));
    const rowsBefore = await twins();
    /* A keeper of a build before reports nothing of its computer: two machines, neither names the other. */
    await c.report(c.install.id, { uptimeS: 5 });
    expect(await c.pairOf(c.install.id)).toBeNull();

    await c.report(c.install.id, { uptimeS: 10, hostId: hostIdOf(TWIN_KEY) });
    const both = await c.listed();
    expect(both.find(m => m.id === c.install.id)).toMatchObject({ serverInstall: true, sameComputer: c.joined.id });
    expect(both.find(m => m.id === c.joined.id)).not.toHaveProperty('sameComputer');
    /* Reported and asked again, it says the same. */
    await c.report(c.install.id, { uptimeS: 15, hostId: hostIdOf(TWIN_KEY) });
    expect(await c.pairOf(c.install.id)).toBe(c.joined.id);
    /* The records keep their keys, roles, places in the network, owners and nodes; the database holds no word of it. */
    const keep = (rows: (typeof machines.$inferSelect)[]) => rows.map(r => [r.id, r.machineKey, r.role, r.networkId, r.personId, r.companyId, r.revokedAt]).sort();
    expect(keep(await twins())).toEqual(keep(rowsBefore));
    expect(await c.db.select().from(nodes).where(eq(nodes.machineId, c.joined.id))).toEqual(nodeBefore);
    /* Taken back to a build before, the keeper says nothing of it again, and the two are two again. */
    await c.report(c.install.id, { uptimeS: 20 });
    expect(await c.pairOf(c.install.id)).toBeNull();
    expect(computerTold(c.app.ctx, c.install.id)).toBeNull();
  });

  it('pairs the same way when the keeper reported before the machine joined from its computer', async () => {
    const c = await oneCompany();
    const install = await c.row(installRow);
    await c.report(install.id, { hostId: hostIdOf(TWIN_KEY) });
    expect(await c.pairOf(install.id)).toBeNull();
    const joined = await c.row(joinedRow);
    expect(await c.pairOf(install.id)).toBe(joined.id);
    /* A machine disconnected from the list pairs with nothing any more. */
    await c.db.update(machines).set({ revokedAt: new Date() }).where(eq(machines.id, joined.id));
    expect(await c.pairOf(install.id)).toBeNull();
  });

  /* Every build since v0.44.0 parses a report without strict(): a word it does not know is dropped, the report kept. This
     build does the same, so a keeper newer than it is heard too. */
  it('takes a report with a word it does not know, and refuses a computer that is no such hash', async () => {
    const c = await twoRecords();
    await c.report(c.install.id, { uptimeS: 1, hostId: hostIdOf(TWIN_KEY), saidByABuildAfter: true });
    expect(await c.pairOf(c.install.id)).toBe(c.joined.id);
    const res = await c.app.inject({ method: 'POST', url: '/api/network/report', payload: { hostId: TWIN_KEY }, ...keeperOf(c.install.id) });
    expect(res.statusCode).toBe(400);
    expect(await c.pairOf(c.install.id)).toBe(c.joined.id);
  });

  it('pairs no install whose keeper reports another computer, or one no machine of its owner joined from', async () => {
    const c = await twoRecords();
    await c.report(c.install.id, { hostId: hostIdOf(OTHER_KEY) });
    expect(await c.pairOf(c.install.id)).toBeNull();
    /* A machine of another person of the company, joined from that computer, is not the owner's install's. */
    const [someone] = await c.db.insert(people).values({ companyId: c.company.id, name: 'Sam', email: 'sam@example.test', scopeKind: 'company', status: 'active' }).returning();
    await c.row({ machineKey: OTHER_KEY, personId: someone!.id, networkId: hostIdOf(OTHER_KEY), role: 'worker' });
    expect(await c.pairOf(c.install.id)).toBeNull();
  });

  it("never pairs across companies, as another company's machine on the computer is not on the list", async () => {
    const c = await twoRecords();
    const [other] = await c.db.insert(companies).values({ name: 'Other', singleton: false }).returning();
    const [stranger] = await c.db.insert(people).values({ companyId: other!.id, name: 'Stranger', email: 'x@other.test', scopeKind: 'company', status: 'active' }).returning();
    const [theirs] = await c.db.insert(machines).values({ companyId: other!.id, personId: stranger!.id, machineKey: OTHER_KEY, hostname: 'twin-box', os: 'linux', arch: 'x86_64', kind: 'computer', networkId: hostIdOf(OTHER_KEY), role: 'worker' }).returning();
    await c.report(c.install.id, { hostId: hostIdOf(OTHER_KEY) });
    const listed = await c.listed();
    expect(listed.map(m => m.id)).toEqual(expect.arrayContaining([c.install.id, c.joined.id]));
    expect(listed.map(m => m.id)).not.toContain(theirs!.id);
    expect(listed.find(m => m.id === c.install.id)).not.toHaveProperty('sameComputer');
  });

  it('pairs only a server install with a joined machine of its owner, by the key of that machine', () => {
    const listed = [
      { id: 'i1', machineKey: INSTALL_KEY, ownerId: 'p1' },
      { id: 'j1', machineKey: TWIN_KEY, ownerId: 'p1' },
      { id: 'i2', machineKey: `server:${'6b'.repeat(16)}`, ownerId: 'p1' },
      { id: 'j2', machineKey: OTHER_KEY, ownerId: 'p2' },
    ];
    const heard = new Map([['i1', hostIdOf(TWIN_KEY)], ['i2', hostIdOf(OTHER_KEY)], ['j1', hostIdOf(TWIN_KEY)]]);
    expect([...sameComputers(listed, id => heard.get(id) ?? null)]).toEqual([['i1', 'j1']]);
    expect(computerTold({}, 'i1')).toBeNull();
  });
});
