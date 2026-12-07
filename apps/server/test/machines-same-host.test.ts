import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { companies, machines, nodes, people } from '../src/db/schema.js';
import { computerOf, heardComputer, sameComputers } from '../src/modules/network/server-machine.js';
import { hostIdOf } from '../src/modules/network/join.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* #2162: one computer keeps a copy of the company's data in a server install of its own and runs the company's nodes in
   the core of the machine it joined as. The server that leads runs on another computer, so nothing of its own says the
   two records are one computer: the install's keeper says which computer it runs on, and the list names the machine
   joined from it. The records stay as they are. Synthetic keys and names only. */

const TWIN_KEY = 'twin-0001-key-00000000000000000';
const OTHER_KEY = 'other-0002-key-0000000000000000';
const INSTALL_KEY = `server:${'5a'.repeat(16)}`;

async function oneCompany() {
  const { app, db } = await testApp();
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
  return { app, db, ceo, company: company!, owner: owner!, row, listed };
}

/* The core of the machine joined from the computer, and the server install beside it that keeps a copy. */
const joinedRow = { machineKey: TWIN_KEY, networkId: hostIdOf(TWIN_KEY), role: 'worker' as const };
const installRow = { machineKey: INSTALL_KEY, networkId: '5a'.repeat(16), role: 'data' as const };

async function twoRecords() {
  const c = await oneCompany();
  return { ...c, joined: await c.row(joinedRow), install: await c.row(installRow) };
}

describe('a server install and the machine joined from its computer (#2162)', () => {
  it("names the machine joined from the computer the install's keeper said, and keeps both records as they are", async () => {
    const c = await twoRecords();
    const nodeBefore = await c.db.insert(nodes).values({ companyId: c.company.id, machineId: c.joined.id, status: 'ready', version: '0.46.4' }).returning();
    /* Before the keeper says anything: two machines, neither names the other. */
    expect((await c.listed()).find(m => m.id === c.install.id)).not.toHaveProperty('sameComputer');

    heardComputer(c.app.ctx, c.install.id, hostIdOf(TWIN_KEY));
    const both = await c.listed();
    expect(both.find(m => m.id === c.install.id)).toMatchObject({ serverInstall: true, sameComputer: c.joined.id });
    expect(both.find(m => m.id === c.joined.id)).not.toHaveProperty('sameComputer');
    /* Asked again, it says the same. */
    expect((await c.listed()).find(m => m.id === c.install.id)).toMatchObject({ sameComputer: c.joined.id });
    /* The records, their roles, places in the network and nodes are untouched. */
    const rows = await c.db.select().from(machines);
    expect(rows.map(r => [r.id, r.role, r.networkId, r.revokedAt]).sort()).toEqual([
      [c.install.id, 'data', '5a'.repeat(16), null],
      [c.joined.id, 'worker', hostIdOf(TWIN_KEY), null],
    ].sort());
    expect(await c.db.select().from(nodes).where(eq(nodes.machineId, c.joined.id))).toEqual(nodeBefore);
  });

  it('pairs the same way when the keeper spoke before the machine joined from its computer', async () => {
    const c = await oneCompany();
    const install = await c.row(installRow);
    heardComputer(c.app.ctx, install.id, hostIdOf(TWIN_KEY));
    expect((await c.listed()).find(m => m.id === install.id)).not.toHaveProperty('sameComputer');
    const joined = await c.row(joinedRow);
    expect((await c.listed()).find(m => m.id === install.id)).toMatchObject({ sameComputer: joined.id });
    /* A machine disconnected from the list pairs with nothing any more. */
    await c.db.update(machines).set({ revokedAt: new Date() }).where(eq(machines.id, joined.id));
    expect((await c.listed()).find(m => m.id === install.id)).not.toHaveProperty('sameComputer');
  });

  it('pairs no install whose keeper said another computer, or one no machine of its owner joined from', async () => {
    const c = await twoRecords();
    heardComputer(c.app.ctx, c.install.id, hostIdOf(OTHER_KEY));
    expect((await c.listed()).find(m => m.id === c.install.id)).not.toHaveProperty('sameComputer');
    /* A machine of another person of the company, joined from that computer, is not the owner's install's. */
    const [someone] = await c.db.insert(people).values({ companyId: c.company.id, name: 'Sam', email: 'sam@example.test', scopeKind: 'company', status: 'active' }).returning();
    await c.row({ machineKey: OTHER_KEY, personId: someone!.id, networkId: hostIdOf(OTHER_KEY), role: 'worker' });
    expect((await c.listed()).find(m => m.id === c.install.id)).not.toHaveProperty('sameComputer');
  });

  it("never pairs across companies, as another company's machine on the computer is not on the list", async () => {
    const c = await twoRecords();
    const [other] = await c.db.insert(companies).values({ name: 'Other', singleton: false }).returning();
    const [stranger] = await c.db.insert(people).values({ companyId: other!.id, name: 'Stranger', email: 'x@other.test', scopeKind: 'company', status: 'active' }).returning();
    await c.db.insert(machines).values({ companyId: other!.id, personId: stranger!.id, machineKey: OTHER_KEY, hostname: 'twin-box', os: 'linux', arch: 'x86_64', kind: 'computer', networkId: hostIdOf(OTHER_KEY), role: 'worker' });
    heardComputer(c.app.ctx, c.install.id, hostIdOf(OTHER_KEY));
    const listed = await c.listed();
    expect(listed.map(m => m.id).sort()).toEqual([c.install.id, c.joined.id].sort());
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
    expect(computerOf({}, 'i1')).toBeNull();
  });
});
