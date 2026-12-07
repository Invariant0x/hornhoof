import { eq, sql } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { agents, departments, machineDepartments, machines, people, personAccess, teams } from '../src/db/schema.js';
import { DEFAULT_AREA_BYTES } from '../src/modules/files/area.js';
import { as, invitePerson } from './helpers.js';
import { backupCompany, GIB, MACHINE_ID } from './helpers-backups.js';

/* The area of each machine's disk that the company's files may take, as the Machines screen shows it and its owner sets
   it. Synthetic machines only. */

type Store = { id: string; limitBytes: number | null; areaBytes: number; usedBytes: number; diskFree: number | null } | null;
type Dept = { id: string; name: string | null; templateKey: string | null };
type Listed = { machines: { id: string; fileStore: Store; departments: string[]; departmentsIdle?: string[] }[]; builtin: { fileStore?: Store } | null; departments: Dept[]; withoutMachine: Dept[] };

async function stand() {
  const c = await backupCompany();
  const [own] = await c.db.select().from(machines).where(eq(machines.networkId, MACHINE_ID));
  const eli = await invitePerson(c.app, c.ceo, { name: 'Eli', email: 'eli@acme.com', access: { whole: true } });
  const [eliRow] = await c.db.select({ id: people.id }).from(people).where(eq(people.name, 'Eli'));
  const list = async (who = c.ceo) => (await c.app.inject({ url: '/api/machines', ...as(who) })).json() as Listed;
  const set = (id: string, payload: object, who: object = as(c.ceo)) => c.app.inject({ method: 'PATCH', url: `/api/machines/${id}`, payload, ...who });
  const limitOf = async (id: string) => (await c.db.select().from(machines).where(eq(machines.id, id)))[0]!.fileStoreLimitBytes;
  return { ...c, own: own!, eli, eliId: eliRow!.id, list, set, limitOf };
}

describe("the area each machine gives the company's files", () => {
  it('shows what each machine with a keeper gives the files, what they take and what its disk has free, and none for one without', async () => {
    const s = await stand();
    const two = await s.worker('two', { fileStoreLimitBytes: 5 * GIB, fileStoreUsedBytes: GIB, filesDiskFree: 40 * GIB });
    const plain = await s.worker('plain', { networkId: null, role: null });
    const listed = await s.list();
    const card = (id: string) => listed.machines.find(m => m.id === id)!;
    expect(card(two).fileStore).toEqual({ id: two, limitBytes: 5 * GIB, areaBytes: 5 * GIB, usedBytes: GIB, diskFree: 40 * GIB });
    expect(card(plain).fileStore).toBeNull();
    /* The server's own row, which no card shows, is the built-in card's: its keeper's disk where it said no other. */
    expect(listed.builtin!.fileStore).toMatchObject({ id: s.own.id, limitBytes: null, areaBytes: DEFAULT_AREA_BYTES });
  });

  it("takes a machine's area from its owner: a number of bytes, none, or the default again", async () => {
    const s = await stand();
    const two = await s.worker('two');
    expect((await s.set(two, { fileStoreLimitBytes: 5 * GIB })).statusCode).toBe(200);
    expect(await s.limitOf(two)).toBe(5 * GIB);
    expect((await s.set(two, { fileStoreLimitBytes: 0 })).statusCode).toBe(200);
    expect(await s.limitOf(two)).toBe(0);
    expect((await s.set(two, { fileStoreLimitBytes: null })).statusCode).toBe(200);
    expect(await s.limitOf(two)).toBeNull();
    /* With the ticks in one word. */
    expect((await s.set(two, { fileStoreLimitBytes: GIB, lendsTests: false })).json()).toMatchObject({ lendsTests: false, fileStoreLimitBytes: GIB });
    for (const wrong of [-1, 1.5, 2 ** 53, '5'])
      expect((await s.set(two, { fileStoreLimitBytes: wrong })).statusCode, String(wrong)).toBe(400);
    expect(await s.limitOf(two)).toBe(GIB);
  });

  it('gives no area to a machine without a keeper, which keeps no files', async () => {
    const s = await stand();
    const plain = await s.worker('plain', { networkId: null, role: null });
    expect((await s.set(plain, { fileStoreLimitBytes: GIB })).statusCode).toBe(400);
    expect(await s.limitOf(plain)).toBeNull();
  });

  it("lets only the CEO give another person's machine more, while its owner sets their own and anyone who sees the company gives less", async () => {
    const s = await stand();
    const ceos = await s.worker('ceos', { fileStoreLimitBytes: 5 * GIB });
    const elis = await s.worker('elis', { personId: s.eliId, fileStoreLimitBytes: 5 * GIB });
    /* Eli sees the whole company: less on the CEO's machine, never more, and the default is more than 5 GiB. */
    expect((await s.set(ceos, { fileStoreLimitBytes: 2 * GIB }, as(s.eli))).statusCode).toBe(200);
    for (const more of [3 * GIB, null]) {
      const refused = await s.set(ceos, { fileStoreLimitBytes: more }, as(s.eli));
      expect([refused.statusCode, (refused.json() as { error: { reason: string } }).error.reason], String(more)).toEqual([403, 'not_owner_session']);
    }
    expect(await s.limitOf(ceos)).toBe(2 * GIB);
    /* Their own machine, more as well; and the CEO, on anyone's. */
    expect((await s.set(elis, { fileStoreLimitBytes: 50 * GIB }, as(s.eli))).statusCode).toBe(200);
    expect((await s.set(elis, { fileStoreLimitBytes: 80 * GIB })).statusCode).toBe(200);
    expect(await s.limitOf(elis)).toBe(80 * GIB);
  });

  it("lets the CEO, or the orchestrator for him, set the server's own area, and no head acting for anyone set any", async () => {
    const s = await stand();
    expect((await s.set(s.own.id, { fileStoreLimitBytes: 20 * GIB })).statusCode).toBe(200);
    expect(await s.limitOf(s.own.id)).toBe(20 * GIB);
    const [orchestrator] = await s.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    expect((await s.set(s.own.id, { fileStoreLimitBytes: 30 * GIB }, { headers: orchestratorHeaders(s.owner.id, orchestrator!.id) })).statusCode).toBe(200);
    expect(await s.limitOf(s.own.id)).toBe(30 * GIB);
    /* Only the area: the server's own row has no ticks of a card, and nobody else changes it. */
    expect((await s.set(s.own.id, { lendsTests: true })).statusCode).toBe(404);
    expect((await s.set(s.own.id, { fileStoreLimitBytes: GIB, lendsTests: true })).statusCode).toBe(404);
    expect((await s.set(s.own.id, { fileStoreLimitBytes: GIB }, as(s.eli))).statusCode).toBe(403);
    /* A head carries out a person's decision, and this one is not theirs to make, on any machine. */
    const [sales] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales', roleCode: 'SAL' }).returning();
    const [head] = await s.db.insert(agents).values({ companyId: s.acme.id, departmentId: sales!.id, kind: 'head', name: 'Sales head', model: 'claude-opus-5-5' }).returning();
    const two = await s.worker('two');
    for (const id of [s.own.id, two]) expect((await s.set(id, { fileStoreLimitBytes: GIB }, { headers: orchestratorHeaders(s.owner.id, head!.id) })).statusCode).toBe(403);
    expect([await s.limitOf(s.own.id), await s.limitOf(two)]).toEqual([30 * GIB, null]);
  });
});

describe('the departments each machine works for', () => {
  /* A top-level department with an employee in it, or with none. */
  const department = async (s: Awaited<ReturnType<typeof stand>>, name: string, staffed = true) => {
    const [dept] = await s.db.insert(departments).values({ companyId: s.acme.id, name, roleCode: name.slice(0, 3).toUpperCase() }).returning();
    if (staffed) await s.db.insert(agents).values({ companyId: s.acme.id, departmentId: dept!.id, kind: 'head', name: `${name} head`, model: 'claude-opus-5-5' });
    return dept!.id;
  };
  const named = (list: Dept[], ids: string[]) => list.filter(d => ids.includes(d.id)).map(d => d.name);

  it('shows the departments with employees that no machine works for, and takes the departments of a machine from its owner or the CEO', async () => {
    const s = await stand();
    const [sales, marketing, empty] = [await department(s, 'Sales'), await department(s, 'Marketing'), await department(s, 'Empty', false)];
    const ours = [sales, marketing, empty];
    const two = await s.worker('two');
    const card = async () => (await s.list()).machines.find(m => m.id === two)!;
    let listed = await s.list();
    expect(named(listed.withoutMachine, ours)).toEqual(['Sales', 'Marketing']);
    expect(named(listed.departments, ours)).toEqual(['Sales', 'Marketing', 'Empty']);
    expect((await card()).departments).toEqual([]);

    const set = await s.set(two, { departments: [sales, sales] });
    expect([set.statusCode, set.json().departments]).toEqual([200, [sales]]);
    listed = await s.list();
    expect(named(listed.withoutMachine, ours)).toEqual(['Marketing']);
    expect(listed.machines.find(m => m.id === two)!.departments).toEqual([sales]);
    /* A sales department's own product is a part of it, not a department of its own to give a machine. */
    const [product] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales app', roleCode: 'SAP', parentId: sales }).returning();
    await s.db.insert(agents).values({ companyId: s.acme.id, departmentId: product!.id, kind: 'worker', name: 'App seller', model: 'claude-opus-5-5' });
    expect(named((await s.list()).withoutMachine, [...ours, product!.id])).toEqual(['Marketing']);
    expect((await s.set(two, { departments: [product!.id] })).statusCode).toBe(403);

    /* A machine let go of: its departments have no machine again. */
    expect((await s.set(two, { departments: [] })).json().departments).toEqual([]);
    expect(named((await s.list()).withoutMachine, ours)).toEqual(['Sales', 'Marketing']);
    await s.set(two, { departments: [marketing] });
    await s.db.update(machines).set({ revokedAt: new Date() }).where(eq(machines.id, two));
    expect(named((await s.list()).withoutMachine, ours)).toEqual(['Sales', 'Marketing']);
  });

  it('lets a person tick only the departments they have, on a machine of their own, and keeps the ones they may not name', async () => {
    const s = await stand();
    const [sales, marketing] = [await department(s, 'Sales'), await department(s, 'Marketing')];
    const ann = await invitePerson(s.app, s.ceo, { name: 'Ann', email: 'ann@acme.com', access: { departments: [sales] } });
    const [annRow] = await s.db.select({ id: people.id }).from(people).where(eq(people.name, 'Ann'));
    const anns = await s.worker('anns', { personId: annRow!.id });
    const ceos = await s.worker('ceos');
    /* Not even the CEO ticks a department the machine's owner does not have: such a tick would never count. */
    const lacking = await s.set(anns, { departments: [marketing] });
    expect([lacking.statusCode, lacking.json().error?.reason, lacking.json().error?.message]).toEqual([
      409, 'machine_owner_lacks_department', "The machine's owner does not see this department. Give them the department or choose another machine.",
    ]);
    /* A tick from before Ann came to lack Marketing. */
    await s.db.insert(machineDepartments).values({ machineId: anns, departmentId: marketing, companyId: s.acme.id });
    /* Ann names Sales only: Marketing, which she does not have, stays, and she sees only hers. */
    const mine = await s.set(anns, { departments: [sales] }, as(ann));
    expect([mine.statusCode, mine.json().departments]).toEqual([200, [sales]]);
    expect((await s.list(ann)).machines.find(m => m.id === anns)!.departments).toEqual([sales]);
    expect((await s.list()).machines.find(m => m.id === anns)!.departments.sort()).toEqual([sales, marketing].sort());
    const refused = await s.set(anns, { departments: [marketing] }, as(ann));
    expect([refused.statusCode, refused.json().error.reason]).toEqual([403, 'not_your_department']);
    /* Nobody's machine but her own, and no list of the company's departments without a machine for her. */
    expect((await s.set(ceos, { departments: [sales] }, as(ann))).statusCode).toBe(403);
    const hers = await s.list(ann);
    expect([named(hers.departments, [sales, marketing]), hers.withoutMachine]).toEqual([['Sales'], []]);
  });

  it('counts a tick of any department on the machine of someone who sees the whole company: the CEO, or one given all of it', async () => {
    const s = await stand();
    const [sales, marketing] = [await department(s, 'Sales'), await department(s, 'Marketing')];
    const ceos = await s.worker('ceos');
    const elis = await s.worker('elis', { personId: s.eliId });
    expect((await s.set(ceos, { departments: [sales] })).json().departments).toEqual([sales]);
    const eliSet = await s.set(elis, { departments: [marketing] }, as(s.eli));
    expect([eliSet.statusCode, eliSet.json().departments]).toEqual([200, [marketing]]);
    const listed = await s.list();
    expect(listed.machines.filter(m => [ceos, elis].includes(m.id)).map(m => m.departmentsIdle)).toEqual([[], []]);
    expect(named(listed.withoutMachine, [sales, marketing])).toEqual([]);
  });

  it('lets only someone who has the department itself tick it: a team of it or a product of it is not enough', async () => {
    const s = await stand();
    const sales = await department(s, 'Sales');
    const [product] = await s.db.insert(departments).values({ companyId: s.acme.id, name: 'Sales app', roleCode: 'SAP', parentId: sales }).returning();
    const [team] = await s.db.insert(teams).values({ companyId: s.acme.id, departmentId: sales, name: 'Sales north' }).returning();
    const person = async (name: string, access: { departments: string[]; teams: string[] }) => {
      const token = await invitePerson(s.app, s.ceo, { name, email: `${name.toLowerCase()}@acme.com`, access });
      const [row] = await s.db.select({ id: people.id }).from(people).where(eq(people.name, name));
      return { token, machine: await s.worker(name.toLowerCase(), { personId: row!.id }) };
    };
    for (const one of [await person('Tom', { departments: [], teams: [team!.id] }), await person('Pat', { departments: [product!.id], teams: [] })]) {
      const refused = await s.set(one.machine, { departments: [sales] }, as(one.token));
      expect([refused.statusCode, refused.json().error?.reason]).toEqual([403, 'not_your_department']);
      expect(named((await s.list(one.token)).departments, [sales])).toEqual([]);
      /* Nor does the CEO tick it there: its owner sees a part of Sales, not Sales. */
      expect((await s.set(one.machine, { departments: [sales] })).json().error?.reason).toBe('machine_owner_lacks_department');
    }
    const sam = await person('Sam', { departments: [sales], teams: [] });
    expect((await s.set(sam.machine, { departments: [sales] }, as(sam.token))).json().departments).toEqual([sales]);
  });

  it("shows a tick that no longer counts once the machine's owner lost the department, and counts it again once they have it back", async () => {
    const s = await stand();
    const [sales, marketing] = [await department(s, 'Sales'), await department(s, 'Marketing')];
    await invitePerson(s.app, s.ceo, { name: 'Ann', email: 'ann@acme.com', access: { departments: [sales, marketing] } });
    const [annRow] = await s.db.select({ id: people.id }).from(people).where(eq(people.name, 'Ann'));
    const anns = await s.worker('anns', { personId: annRow!.id });
    expect((await s.set(anns, { departments: [sales, marketing] })).statusCode).toBe(200);
    const card = async () => (await s.list()).machines.find(m => m.id === anns)!;
    expect([(await card()).departments.sort(), (await card()).departmentsIdle, named((await s.list()).withoutMachine, [sales, marketing])]).toEqual([[sales, marketing].sort(), [], []]);
    /* Ann keeps Marketing only: her machine works for Sales no more, and Sales has no machine again. */
    await s.db.delete(personAccess).where(eq(personAccess.departmentId, sales));
    expect([(await card()).departments.sort(), (await card()).departmentsIdle, named((await s.list()).withoutMachine, [sales, marketing])]).toEqual([[sales, marketing].sort(), [sales], ['Sales']]);
    /* Changing the ticks of her machine leaves the one that does not count as it is. */
    expect((await s.set(anns, { departments: [sales] })).json().departments).toEqual([sales]);
    expect((await card()).departmentsIdle).toEqual([sales]);
    await s.db.insert(personAccess).values({ companyId: s.acme.id, personId: annRow!.id, departmentId: sales });
    expect([(await card()).departmentsIdle, named((await s.list()).withoutMachine, [sales, marketing])]).toEqual([[], ['Marketing']]);
    /* One whose owner is no longer active counts for nothing either. */
    await s.db.update(people).set({ status: 'disabled' }).where(eq(people.id, annRow!.id));
    expect(named((await s.list()).withoutMachine, [sales, marketing])).toEqual(['Sales', 'Marketing']);
  });

  it("names a department whose machines keep none of its files: one with no keeper, or the one the store's backup keeps apart", async () => {
    const s = await stand();
    const [sales, marketing] = [await department(s, 'Sales'), await department(s, 'Marketing')];
    const plain = await s.worker('plain', { networkId: null, role: null });
    expect((await s.set(plain, { departments: [sales] })).statusCode).toBe(200);
    expect(named((await s.list()).withoutMachine, [sales, marketing])).toEqual(['Sales', 'Marketing']);
    const [two, vault] = [await s.worker('two'), await s.worker('vault')];
    await s.set(two, { departments: [sales] });
    await s.set(vault, { departments: [marketing] });
    expect(named((await s.list()).withoutMachine, [sales, marketing])).toEqual([]);
    /* The store's backup is on vault, apart from the live copies, which the leading machine and two keep. */
    await s.db.execute(sql`INSERT INTO net.file_backup_settings (machine_id) VALUES (${vault}) ON CONFLICT (one) DO UPDATE SET machine_id = EXCLUDED.machine_id`);
    expect(named((await s.list()).withoutMachine, [sales, marketing])).toEqual(['Marketing']);
  });

  it("takes no departments for the server's own row, nor from a head acting for anyone", async () => {
    const s = await stand();
    const sales = await department(s, 'Sales');
    const [head] = await s.db.select().from(agents).where(eq(agents.departmentId, sales));
    const two = await s.worker('two');
    expect((await s.set(s.own.id, { departments: [sales] })).statusCode).toBe(404);
    expect((await s.set(two, { departments: [sales] }, { headers: orchestratorHeaders(s.owner.id, head!.id) })).statusCode).toBe(403);
    for (const wrong of [['not-an-id'], 'x', [1]]) expect((await s.set(two, { departments: wrong })).statusCode, JSON.stringify(wrong)).toBe(400);
    expect((await s.list()).machines.find(m => m.id === two)!.departments).toEqual([]);
  });
});
