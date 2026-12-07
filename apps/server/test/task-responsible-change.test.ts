import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, companies, departments, people, requests, subscriptions, tasks, taskWaits } from '../src/db/schema.js';
import { ask, createTask } from '../src/modules/tasks/engine.js';
import { as, echelonsTurn, invitePerson, ownPlan, setUpCompany, testApp } from './helpers.js';

/* Who answers for a task is changed in place: its open questions follow, to a person or to a department head. */
async function company() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const companyId = acme!.id;
  const [sub] = await db.select().from(subscriptions);
  const [dev, sales] = await db.insert(departments).values([
    { companyId, templateKey: 'development', roleCode: 'DEV', position: 1 },
    { companyId, templateKey: 'sales', roleCode: 'SAL', position: 2 },
  ]).returning();
  const hire = async (name: string, kind: 'head' | 'worker', roleKey: string, departmentId = dev!.id) =>
    (await db.insert(agents).values({ companyId, kind, name, roleKey, departmentId, model: '', subscriptionId: sub!.id }).returning())[0]!;
  const head = await hire('Hana', 'head', 'DEV-HEAD');
  const bruno = await hire('Bruno', 'worker', 'DEV-BE');
  const oleg = await invitePerson(app, ceo, { name: 'Oleg', email: 'oleg@acme.com', access: { departments: [dev!.id] } });
  const maria = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
  await ownPlan(db, 'oleg@acme.com', bruno.id);
  await echelonsTurn(db, companyId);
  const id = async (email: string) => (await db.select({ id: people.id }).from(people).where(eq(people.email, email)))[0]!.id;
  const { task } = await createTask(app.ctx, { agentId: head.id }, { title: 'Checkout', brief: 'Pay by card.', body: '', departmentId: dev!.id, assigneeAgentId: bruno.id, executor: true, resultKind: 'code' });
  const { request } = await ask(app.ctx, bruno.id, task.id, { kind: 'question', text: 'Which cards do we take?', topic: 'task' });
  const read = async () => (await app.inject({ url: `/api/tasks/${task.id}`, ...as(ceo) })).json().task;
  const change = async (token: string, to: { responsible: string } | { responsibleAgent: string }) => {
    const now = await read();
    return app.inject({ method: 'PATCH', url: `/api/tasks/${task.id}`, payload: { version: now.version, revision: now.revision, ...to }, ...as(token) });
  };
  const asked = async () => (await db.select().from(requests).where(eq(requests.id, request.id)))[0]!;
  const waitOf = async () => (await db.select().from(taskWaits).where(eq(taskWaits.sourceKey, `request:${request.id}`)))[0];
  return { app, db, ctx: app.ctx, ceo, oleg, maria, head, bruno, task, request, read, change, asked, waitOf, ivanId: await id('ivan@acme.com'), olegId: await id('oleg@acme.com') };
}

describe('changing who answers for a task', () => {
  it('moves its open questions to another person, takes it off the list of the one before and logs who changed it', async () => {
    const { app, ceo, oleg, task, change, asked, waitOf, read, ivanId, olegId } = await company();
    expect((await read()).responsible).toMatchObject({ id: olegId });
    const res = await change(ceo, { responsible: ivanId });
    expect(res.statusCode, res.body).toBe(200);
    expect(res.json().task).toMatchObject({ responsible: { id: ivanId }, responsibleAgent: null });
    expect(await asked()).toMatchObject({ status: 'open', recipientPersonId: ivanId, triageAgentId: null });
    expect(await waitOf()).toMatchObject({ ownerPersonId: ivanId, ownerAgentId: null });
    const log = (res.json().task.log as { kind: string; data: { fields?: string[] }; by: unknown; at: string }[]).find(e => e.kind === 'edited' && e.data.fields?.includes('responsible'));
    expect(log).toMatchObject({ data: { fields: ['responsible'] }, by: { kind: 'person', id: ivanId }, at: expect.any(String) });
    const olegs = (await app.inject({ url: `/api/tasks?status=all&responsible=${olegId}`, ...as(oleg) })).json().tasks as { id: string }[];
    expect(olegs.some(t => t.id === task.id)).toBe(false);
    const olegAsked = (await app.inject({ url: '/api/requests', ...as(oleg) })).json().requests as { id: string; canAnswer: boolean }[];
    expect(olegAsked.filter(r => r.canAnswer)).toEqual([]);
  });

  it('sends its questions to a department head made responsible, and new ones too', async () => {
    const { app, ctx, db, ceo, oleg, head, bruno, task, change, asked, waitOf } = await company();
    const res = await change(ceo, { responsibleAgent: head.id });
    expect(res.statusCode, res.body).toBe(200);
    expect(res.json().task).toMatchObject({ responsible: null, responsibleAgent: { id: head.id, name: 'Hana' } });
    const [row] = await db.select().from(tasks).where(eq(tasks.id, task.id));
    expect([row!.responsiblePersonId, row!.responsibleAgentId]).toEqual([null, head.id]);
    expect(await asked()).toMatchObject({ status: 'open', recipientPersonId: null, triageAgentId: head.id, audience: 'internal' });
    expect(await waitOf()).toMatchObject({ ownerAgentId: head.id, ownerPersonId: null });
    const olegAsked = (await app.inject({ url: '/api/requests', ...as(oleg) })).json().requests as unknown[];
    expect(olegAsked).toEqual([]);
    const next = await ask(ctx, bruno.id, task.id, { kind: 'choice', text: 'Which bank?', topic: 'task', options: [{ label: 'One', image: null }, { label: 'Two', image: null }] });
    expect(next.request).toMatchObject({ triageAgentId: head.id, recipientPersonId: null });
    expect(next.wakes).toEqual([expect.objectContaining({ agentId: head.id, why: 'explain', text: next.request.id })]);
  });

  it('refuses whoever may not change the task, and an employee who is no head', async () => {
    const { maria, ceo, bruno, head, change, asked, olegId, db, task } = await company();
    const refused = await change(maria, { responsibleAgent: head.id });
    expect([403, 404]).toContain(refused.statusCode);
    const notHead = await change(ceo, { responsibleAgent: bruno.id });
    expect([notHead.statusCode, notHead.json().error.reason]).toEqual([400, 'responsible_invalid']);
    const [row] = await db.select().from(tasks).where(eq(tasks.id, task.id));
    expect([row!.responsiblePersonId, row!.responsibleAgentId]).toEqual([olegId, null]);
    expect((await asked()).triageAgentId).toBeNull();
  });
});
