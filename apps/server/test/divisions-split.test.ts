import { TEMPLATE_KEYS } from '@hornhoof/protocol';
import { and, eq, isNull } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agentChanges, agents, departments, divisions, notebookNotes, pipelines, pipelineStages, tasks, turns } from '../src/db/schema.js';
import { SPLIT_AT, splitHints } from '../src/modules/divisions/split-hint.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* A department split by function (#2470): it becomes a division of its parts and stays one of them, with its id, turn,
   history and notebook; each named employee goes to its part with its open work. And the hint that a department in no
   division may be split (#2484). */

async function company() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const send = (payload: Record<string, unknown>) => app.inject({ method: 'POST', url: '/api/departments/build', payload, ...as(ceo) });
  const build = async (payload: Record<string, unknown>) => {
    const res = await send(payload);
    if (res.statusCode !== 201) throw new Error(res.body);
  };
  const refused = async (payload: Record<string, unknown>) => (await send(payload)).json().error?.message;
  return { app, db, build, refused };
}

/* Marketing with its people, its search specialist's open and done work, and a note in its notebook. */
async function marketing(c: Awaited<ReturnType<typeof company>>) {
  await c.build({ items: [{ template: 'marketing', staff: true }] });
  const [dept] = await c.db.select().from(departments).where(eq(departments.templateKey, 'marketing'));
  const staff = await c.db.select().from(agents).where(eq(agents.departmentId, dept!.id));
  const seo = staff.find(a => a.roleKey === 'MKT-SEO')!;
  const head = staff.find(a => a.kind === 'head')!;
  const [open, done] = await c.db.insert(tasks).values([
    { companyId: dept!.companyId, number: 1, title: 'Research the next topic', departmentId: dept!.id, assigneeAgentId: seo.id },
    { companyId: dept!.companyId, number: 2, title: 'Research the last topic', departmentId: dept!.id, status: 'done', closedAt: new Date() },
  ]).returning();
  await c.db.insert(notebookNotes).values({ companyId: dept!.companyId, number: 1, text: 'Every claim has its source', departmentId: dept!.id });
  /* Its turn, as a department that keeps a repository has one. */
  const [turn] = await c.db.insert(turns).values({ companyId: dept!.companyId, departmentId: dept!.id, number: 1, goal: 'The next release.', status: 'open' }).returning();
  return { dept: dept!, seo, head, open: open!, done: done!, turn: turn! };
}

describe('splitting a department (#2484)', () => {
  it('makes a division of its parts, itself one of them with its id, turn and notebook, renamed', async () => {
    const c = await company();
    const m = await marketing(c);
    await c.build({ items: [{ split: m.dept.id, name: 'Content', into: [{ name: 'Search', agents: [m.seo.id] }] }] });
    const [division] = await c.db.select().from(divisions);
    expect(division).toMatchObject({ name: 'Marketing', templateKey: null });
    const [stays] = await c.db.select().from(departments).where(eq(departments.id, m.dept.id));
    expect(stays).toMatchObject({ name: 'Content', divisionId: division!.id, templateKey: 'marketing' });
    expect((await c.db.select().from(turns).where(eq(turns.id, m.turn.id)))[0]).toMatchObject({ departmentId: m.dept.id, status: 'open' });
    expect(await c.db.select().from(notebookNotes)).toEqual([expect.objectContaining({ departmentId: m.dept.id })]);
    const [search] = await c.db.select().from(departments).where(eq(departments.name, 'Search'));
    expect(search).toMatchObject({ divisionId: division!.id, templateKey: 'marketing' });
  });

  it('sends each named employee to its part with its open work, and leaves its finished work and the head where they were', async () => {
    const c = await company();
    const m = await marketing(c);
    await c.db.update(tasks).set({ turnId: m.turn.id }).where(eq(tasks.id, m.open.id));
    await c.build({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] });
    const [search] = await c.db.select().from(departments).where(eq(departments.name, 'Search'));
    expect((await c.db.select().from(agents).where(eq(agents.id, m.seo.id)))[0]).toMatchObject({ departmentId: search!.id, teamId: null });
    expect((await c.db.select().from(agents).where(eq(agents.id, m.head.id)))[0]!.departmentId).toBe(m.dept.id);
    expect(await c.db.select().from(agentChanges).where(and(eq(agentChanges.agentId, m.seo.id), eq(agentChanges.field, 'department')))).toEqual([
      expect.objectContaining({ before: { department: m.dept.id, team: m.seo.teamId }, after: { department: search!.id, team: null } }),
    ]);
    /* Out of the department's turn too: the part keeps no repository, so it has no turn to release it in. */
    expect((await c.db.select().from(tasks).where(eq(tasks.id, m.open.id)))[0]).toMatchObject({ departmentId: search!.id, assigneeAgentId: m.seo.id, pipelineId: null, turnId: null });
    expect((await c.db.select().from(tasks).where(eq(tasks.id, m.done.id)))[0]!.departmentId).toBe(m.dept.id);
  });

  it('keeps a split department in the division it is in, with no second division', async () => {
    const c = await company();
    await c.build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    const [content] = await c.db.select().from(departments).where(eq(departments.name, 'Content'));
    await c.build({ items: [{ split: content!.id, into: [{ name: 'Search', agents: [] }] }] });
    expect(await c.db.select().from(divisions)).toHaveLength(1);
    expect((await c.db.select().from(departments).where(eq(departments.name, 'Search')))[0]!.divisionId).toBe(content!.divisionId);
  });

  it('refuses the head, an employee of another department, and a part named as another', async () => {
    const c = await company();
    const m = await marketing(c);
    await c.build({ items: [{ template: 'sales', staff: true }] });
    const [seller] = await c.db.select().from(agents).where(and(eq(agents.roleKey, 'SAL-HEAD'), isNull(agents.removedAt)));
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.head.id] }] }] })).toBe(`${m.head.name} is the head of Marketing and stays with it. Name the head of a new part by hiring one there.`);
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [seller!.id] }] }] })).toBe(`${seller!.id} is no employee of Marketing. Call company to see the current ids.`);
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'marketing', agents: [] }] }] })).toBe('marketing is the name of two parts; give each its own.');
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'A', agents: [m.seo.id] }, { name: 'B', agents: [m.seo.id] }] }] })).toBe('An employee is named for two parts; each goes to one.');
  });
});

describe('the hint to split a department (#2484)', () => {
  it(`names a department in no division with more than ${SPLIT_AT} employees`, async () => {
    const c = await company();
    await c.build({ items: [{ template: 'sales' }] });
    const [sales] = await c.db.select().from(departments);
    await c.db.insert(agents).values(Array.from({ length: SPLIT_AT + 1 }, (_, i) => ({ companyId: sales!.companyId, kind: i ? 'worker' as const : 'head' as const, name: `Seller ${i}`, model: 'opus', departmentId: sales!.id })));
    const hints = await splitHints(c.db, sales!.companyId);
    expect(hints).toEqual([expect.objectContaining({ department: sales!.id, employees: SPLIT_AT + 1 })]);
    expect(hints[0]!.why).toMatch(/^Sales has 11 employees, more than 10 for one head\. A split by function may serve it: propose one with propose_structure\.$/);
  });

  it('names a department whose pipelines share no role, as two functions', async () => {
    const c = await company();
    await c.build({ items: [{ template: 'support' }] });
    const [support] = await c.db.select().from(departments);
    await c.db.delete(pipelineStages);
    await c.db.update(pipelines).set({ archivedAt: new Date() });
    const two = await c.db.insert(pipelines).values([{ companyId: support!.companyId, departmentId: support!.id, name: 'Tickets' }, { companyId: support!.companyId, departmentId: support!.id, name: 'Docs' }]).returning();
    await c.db.insert(pipelineStages).values([
      { companyId: support!.companyId, pipelineId: two[0]!.id, name: 'Answer', ownerRole: 'SUP-T1' },
      { companyId: support!.companyId, pipelineId: two[1]!.id, name: 'Write', ownerRole: 'SUP-KB' },
    ]);
    /* A pipeline counts once work is on it. */
    expect(await splitHints(c.db, support!.companyId)).toEqual([]);
    await c.db.insert(tasks).values(two.map((p, i) => ({ companyId: support!.companyId, number: i + 1, title: `Work on ${p.name}`, departmentId: support!.id, pipelineId: p.id })));
    const [hint] = await splitHints(c.db, support!.companyId);
    expect(hint!.functions.map(f => f.sort()).sort()).toEqual([['Docs'], ['Tickets']]);
  });

  it('names no department in a division, and no fresh department of any template for its pipelines', async () => {
    const c = await company();
    await c.build({ items: TEMPLATE_KEYS.filter(key => key !== 'operations').map(template => ({ template })) });
    expect(await splitHints(c.db, (await c.db.select().from(departments))[0]!.companyId)).toEqual([]);
    await c.build({ items: [{ division: { template: 'marketing' } }] });
    const [division] = await c.db.select().from(divisions);
    const inside = new Set((await c.db.select().from(departments).where(eq(departments.divisionId, division!.id))).map(d => d.id));
    expect((await splitHints(c.db, division!.companyId)).filter(h => inside.has(h.department))).toEqual([]);
  });
});
