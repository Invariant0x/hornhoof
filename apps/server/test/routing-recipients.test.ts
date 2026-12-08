import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, departments } from '../src/db/schema.js';
import { recipientFor, writesTo, type Sender } from '../src/modules/routing/recipients.js';
import { divisionsCompany } from './divisions-company.js';

/* Who writes to whom directly in a company with the division Marketing (Content and Video under Mira) and Sales, a
   department in no division (#2470): within a department, a head to any head and to its project manager, and anyone to
   the orchestrator; anyone else is reached through the one a letter goes to. Letters are few: one to one recipient. */
describe('who writes to whom directly', () => {
  it('lets each employee of the company write to these and to no one else', async () => {
    const c = await divisionsCompany();
    const staff: Record<string, Sender> = { wen: c.wen, cora: c.cora, vic: c.vic, val: c.val, mira: c.mira, sara: c.sara, sam: c.sam, orchestrator: c.orchestrator };
    const reach: Record<string, string[]> = {};
    for (const [name, me] of Object.entries(staff)) {
      const others = Object.entries(staff).filter(([other]) => other !== name);
      reach[name] = (await Promise.all(others.map(async ([other, target]) => ((await writesTo(c.ctx, me, target)) ? other : null)))).filter((other): other is string => other !== null);
    }
    expect(reach).toEqual({
      wen: ['cora', 'orchestrator'],
      cora: ['wen', 'vic', 'mira', 'sara', 'orchestrator'],
      vic: ['cora', 'val', 'mira', 'sara', 'orchestrator'],
      val: ['vic', 'orchestrator'],
      mira: ['cora', 'vic', 'orchestrator'],
      sara: ['cora', 'vic', 'sam', 'orchestrator'],
      sam: ['sara', 'orchestrator'],
      orchestrator: [],
    });
  });

  it("sends what Hornhoof says of an employee's machine to its head, and of a head's or a manager's to the orchestrator, never to a manager", async () => {
    const c = await divisionsCompany();
    const to = async (about: Sender) => (await recipientFor(c.ctx, { kind: 'notice', about }))?.name ?? null;
    expect([await to(c.wen), await to(c.cora), await to(c.mira), await to(c.sam), await to(c.sara)]).toEqual(['Cora', c.orchestrator.name, c.orchestrator.name, 'Sara', c.orchestrator.name]);
  });

  it("sends what Hornhoof says of a department's work to its head, and past a head who is off to the orchestrator, not to the manager", async () => {
    const c = await divisionsCompany();
    const to = async () => (await recipientFor(c.ctx, { kind: 'task', companyId: c.companyId, departmentId: c.content.id }))?.name ?? null;
    expect(await to()).toBe('Cora');
    await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.cora.id));
    expect(await to()).toBe(c.orchestrator.name);
  });

  it("sends a product's work to the head of the department the product is of, and what that head could not settle to the manager of its division", async () => {
    const c = await divisionsCompany();
    /* A product is in no division itself: it reaches one through its department. */
    const [blog, shop] = await c.db
      .insert(departments)
      .values([
        { companyId: c.companyId, name: 'Blog', roleCode: 'MKT', parentId: c.content.id },
        { companyId: c.companyId, name: 'Shop', roleCode: 'SAL', parentId: c.sales.id },
      ])
      .returning();
    const to = async (departmentId: string) => (await recipientFor(c.ctx, { kind: 'task', companyId: c.companyId, departmentId }))?.name ?? null;
    expect([await to(blog!.id), await to(shop!.id)]).toEqual(['Cora', 'Sara']);
    const up = async (from: Sender, departmentId: string) => (await recipientFor(c.ctx, { kind: 'escalation', from, companyId: c.companyId, departmentId }))?.name ?? null;
    expect([await up(c.cora, blog!.id), await up(c.sara, shop!.id)]).toEqual(['Mira', c.orchestrator.name]);
  });

  it('sends what a head of a division could not settle to its project manager at once, and to the orchestrator while the manager is off', async () => {
    const c = await divisionsCompany();
    const up = async () => (await recipientFor(c.ctx, { kind: 'escalation', from: c.cora, companyId: c.companyId, departmentId: c.content.id }))?.name ?? null;
    expect(await up()).toBe('Mira');
    await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.mira.id));
    expect(await up()).toBe(c.orchestrator.name);
  });
});
