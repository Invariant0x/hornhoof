import { TEMPLATE_KEYS } from '@hornhoof/protocol';
import { and, eq, isNull } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agentChanges, agentFallbacks, agents, departments, divisions, divisionStages, notebookNotes, pipelines, pipelineStages, subscriptions, tasks, turns } from '../src/db/schema.js';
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
    await c.build({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] });
    const [search] = await c.db.select().from(departments).where(eq(departments.name, 'Search'));
    expect((await c.db.select().from(agents).where(eq(agents.id, m.seo.id)))[0]).toMatchObject({ departmentId: search!.id, teamId: null });
    expect((await c.db.select().from(agents).where(eq(agents.id, m.head.id)))[0]!.departmentId).toBe(m.dept.id);
    expect(await c.db.select().from(agentChanges).where(and(eq(agentChanges.agentId, m.seo.id), eq(agentChanges.field, 'department')))).toEqual([
      expect.objectContaining({ before: { department: m.dept.id, team: m.seo.teamId }, after: { department: search!.id, team: null } }),
    ]);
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

describe('a split loses no work and no plan (#2484)', () => {
  it("refuses an employee whose open work is in the department's turn, which a new part has none of, and changes nothing", async () => {
    const c = await company();
    const m = await marketing(c);
    await c.db.update(tasks).set({ turnId: m.turn.id }).where(eq(tasks.id, m.open.id));
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] })).toBe(`#1 of ${m.seo.name} is in the turn of Marketing, which stays with it. Finish it or hand it on first.`);
    expect((await c.db.select().from(tasks).where(eq(tasks.id, m.open.id)))[0]).toMatchObject({ departmentId: m.dept.id, turnId: m.turn.id });
    expect(await c.db.select().from(divisions)).toEqual([]);
  });

  it("refuses an employee whose open work is at a stage of its division's pipeline", async () => {
    const c = await company();
    await c.build({ items: [{ division: { template: 'marketing' }, staff: true }] });
    const [stage] = await c.db.select().from(divisionStages).where(eq(divisionStages.name, 'Text'));
    const [content] = await c.db.select().from(departments).where(eq(departments.id, stage!.departmentId));
    const [worker] = await c.db.insert(agents).values({ companyId: content!.companyId, kind: 'worker', name: 'Writer', model: 'opus', departmentId: content!.id }).returning();
    await c.db.insert(tasks).values({ companyId: content!.companyId, number: 7, title: 'Text: spring', departmentId: content!.id, divisionStageId: stage!.id, assigneeAgentId: worker!.id });
    expect(await c.refused({ items: [{ split: content!.id, into: [{ name: 'Search', agents: [worker!.id] }] }] })).toBe(`#7 of ${worker!.name} is at a stage of the division pipeline of Content, which stays with it. Finish it or hand it on first.`);
  });

  it('refuses an employee on a plan for the department alone, which would not serve its new part', async () => {
    const c = await company();
    const m = await marketing(c);
    const [plan] = await c.db.select().from(subscriptions);
    const [key] = await c.db.insert(subscriptions).values({ companyId: m.dept.companyId, provider: 'claude', kind: 'api_key', label: "Marketing's key", status: 'ready', ownerPersonId: plan!.ownerPersonId, targetKind: 'department', targetId: m.dept.id }).returning();
    await c.db.update(agents).set({ subscriptionId: key!.id }).where(eq(agents.id, m.seo.id));
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] })).toBe(`${m.seo.name} works on a plan that does not serve a new part of Marketing. Give ${m.seo.name} a plan for the whole company first, or leave ${m.seo.name} with Marketing.`);
    await c.db.update(subscriptions).set({ targetKind: 'any', targetId: null }).where(eq(subscriptions.id, key!.id));
    await c.build({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] });
    expect((await c.db.select().from(agents).where(eq(agents.id, m.seo.id)))[0]!.subscriptionId).toBe(key!.id);
  });

  it('refuses an employee on a fallback for the whole company whose own plan serves the department alone, as it goes back to that plan', async () => {
    const c = await company();
    const m = await marketing(c);
    const [plan] = await c.db.select().from(subscriptions);
    const keys = await c.db.insert(subscriptions).values([
      { companyId: m.dept.companyId, provider: 'claude', kind: 'api_key', label: "Marketing's key", status: 'ready', ownerPersonId: plan!.ownerPersonId, targetKind: 'department', targetId: m.dept.id },
      { companyId: m.dept.companyId, provider: 'claude', kind: 'api_key', label: 'Any key', status: 'ready', ownerPersonId: plan!.ownerPersonId, targetKind: 'any' },
    ]).returning();
    const [own, any] = keys;
    await c.db.update(agents).set({ subscriptionId: any!.id }).where(eq(agents.id, m.seo.id));
    await c.db.insert(agentFallbacks).values({ agentId: m.seo.id, companyId: m.dept.companyId, homeSubscriptionId: own!.id, homeModel: m.seo.model, subscriptionId: any!.id });
    expect(await c.refused({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] })).toBe(`${m.seo.name} is on a fallback and goes back to its own plan, which does not serve a new part of Marketing. Give ${m.seo.name} a plan for the whole company first, or leave ${m.seo.name} with Marketing.`);
    expect((await c.db.select().from(agents).where(eq(agents.id, m.seo.id)))[0]!.departmentId).toBe(m.dept.id);
    /* A fallback it has left by now is no way back. */
    await c.db.update(agentFallbacks).set({ subscriptionId: own!.id }).where(eq(agentFallbacks.agentId, m.seo.id));
    await c.build({ items: [{ split: m.dept.id, into: [{ name: 'Search', agents: [m.seo.id] }] }] });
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
