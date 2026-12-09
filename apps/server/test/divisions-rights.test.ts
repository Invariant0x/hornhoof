import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { requireDepartmentChanger, runsDepartment } from '../src/auth/departments.js';
import { requireDivisionChanger, runsDivision } from '../src/auth/divisions.js';
import type { Person } from '../src/auth/session.js';
import { companies, departments, divisions, people, personAccess } from '../src/db/schema.js';
import { openTestDb } from './helpers-db.js';

/* (g) of #2470: a department's responsible person runs their own department and nothing next to it, in the same division
   or not; the division's own level is the CEO's, or its named owner's, who gets no department with it (#2475). */

type Db = Awaited<ReturnType<typeof openTestDb>>['db'];

const person = (id: string, companyId: string, more: Partial<Person> = {}): Person =>
  ({ id, companyId, name: 'Someone', email: null, title: '', status: 'active', scopeKind: 'listed', isOwner: false, isCeoDelegate: false, ...more });

async function company(db: Db) {
  const [acme] = await db.insert(companies).values({ name: 'Acme' }).returning();
  const [ceoRow] = await db.insert(people).values({ companyId: acme!.id, name: 'Casey', email: 'casey@example.com', status: 'active', scopeKind: 'company', isOwner: true }).returning();
  const [ownerRow] = await db.insert(people).values({ companyId: acme!.id, name: 'Olga', email: 'olga@example.com', status: 'active', scopeKind: 'listed' }).returning();
  const [leadRow] = await db.insert(people).values({ companyId: acme!.id, name: 'Lena', email: 'lena@example.com', status: 'active', scopeKind: 'listed' }).returning();
  const [marketing] = await db.insert(divisions).values({ companyId: acme!.id, name: 'Marketing', ownerPersonId: leadRow!.id }).returning();
  /* Another division of the same company, which nobody is named for. */
  const [sales] = await db.insert(divisions).values({ companyId: acme!.id, name: 'Sales' }).returning();
  const [content] = await db.insert(departments).values({ companyId: acme!.id, name: 'Content', roleCode: 'MKT', divisionId: marketing!.id, ownerPersonId: ownerRow!.id }).returning();
  const [video] = await db.insert(departments).values({ companyId: acme!.id, name: 'Video', roleCode: 'VID', divisionId: marketing!.id }).returning();
  await db.insert(personAccess).values({ companyId: acme!.id, personId: ownerRow!.id, departmentId: content!.id });
  return {
    marketing: marketing!, sales: sales!, content: content!, video: video!,
    ceo: person(ceoRow!.id, acme!.id, { scopeKind: 'company', isOwner: true }),
    owner: person(ownerRow!.id, acme!.id),
    lead: person(leadRow!.id, acme!.id),
    /* A database holds one company, so the CEO of another is a person no row of this one names. */
    stranger: person('00000000-0000-4000-8000-0000000000e1', '00000000-0000-4000-8000-0000000000e2', { scopeKind: 'company', isOwner: true }),
  };
}

describe('the rights of a department in a division (#2475)', () => {
  it('lets the responsible person run their own department and not the one next to it in the same division', async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect(await runsDepartment(db, f.owner, f.content.id)).toBe(true);
    expect(await runsDepartment(db, f.owner, f.video.id)).toBe(false);
    await expect(requireDepartmentChanger(db, f.owner, f.video.id)).rejects.toMatchObject({ status: 403 });
  });

  it('gives the responsible person of a department nothing of the division it is in', async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect(await runsDivision(db, f.owner, f.marketing.id)).toBe(false);
    await expect(requireDivisionChanger(db, f.owner, f.marketing.id)).rejects.toMatchObject({ status: 403 });
  });

  it("lets the division's named owner run its own level and none of its departments", async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect(await runsDivision(db, f.lead, f.marketing.id)).toBe(true);
    await expect(requireDivisionChanger(db, f.lead, f.marketing.id)).resolves.toBeUndefined();
    expect(await runsDepartment(db, f.lead, f.content.id)).toBe(false);
    expect(await runsDepartment(db, f.lead, f.video.id)).toBe(false);
  });

  it("gives the division's named owner nothing of another division of the company", async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect([await runsDivision(db, f.lead, f.marketing.id), await runsDivision(db, f.lead, f.sales.id)]).toEqual([true, false]);
    await expect(requireDivisionChanger(db, f.lead, f.sales.id)).rejects.toMatchObject({ status: 403 });
    /* The CEO, and whoever sees the whole company, change it. */
    await expect(requireDivisionChanger(db, f.ceo, f.sales.id)).resolves.toBeUndefined();
  });

  it('keeps the division for the CEO, and from a named owner who is no longer active or whose division is gone', async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect(await runsDivision(db, f.ceo, f.marketing.id)).toBe(true);
    expect(await runsDivision(db, { ...f.lead, status: 'disabled' }, f.marketing.id)).toBe(false);
    await db.update(divisions).set({ removedAt: new Date() }).where(eq(divisions.id, f.marketing.id));
    expect(await runsDivision(db, f.lead, f.marketing.id)).toBe(false);
  });

  it("never lets anyone of another company run the division, not even that company's CEO", async () => {
    const { db } = await openTestDb();
    const f = await company(db);
    expect(await runsDivision(db, f.stranger, f.marketing.id)).toBe(false);
    await expect(requireDivisionChanger(db, f.stranger, f.marketing.id)).rejects.toMatchObject({ status: 404 });
  });
});
