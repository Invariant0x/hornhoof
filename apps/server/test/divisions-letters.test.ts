import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, requests, tasks } from '../src/db/schema.js';
import { brokeDown } from '../src/modules/tasks/engine.js';
import { divisionsCompany } from './divisions-company.js';
import { call, text, work } from './turns-company.js';

/* The letter path of #2470 ((б) and (в) of #2476): an employee writes to the head of its own department; a task of a
   department, and what Hornhoof says of it, go to that department's head; a task of a division goes to its project manager;
   up go only what a department did not settle itself, head to project manager to orchestrator, and the manager's summary. */

const triageOf = async (c: Awaited<ReturnType<typeof divisionsCompany>>, taskId: string) =>
  (await c.db.select({ to: requests.triageAgentId }).from(requests).where(eq(requests.taskId, taskId)))[0]?.to ?? null;

describe('a task given to a division (б)', () => {
  it("goes to the division's project manager, who is woken for it, and to no department", async () => {
    const c = await divisionsCompany();
    const given = await call(await c.tools(c.orchestrator), 'add_tasks', { tasks: [{ ...work('', 'Spring campaign'), department: undefined, division: c.marketing.id }] });
    expect(given.isError, text(given)).toBeFalsy();
    const [task] = await c.db.select().from(tasks).where(eq(tasks.title, 'Spring campaign'));
    expect(task).toMatchObject({ divisionId: c.marketing.id, departmentId: null, assigneeAgentId: c.mira.id });
    const woken = await c.woken(c.mira.id);
    expect(woken.map(j => j.taskId)).toEqual([task!.id]);
    expect(woken[0]!.prompt).toContain('is a division task: hand it to the heads by stage, and report when everything is accepted.');
  });

  it("is handed by the project manager to the heads of the division's departments, and to no department outside it", async () => {
    const c = await divisionsCompany();
    const mira = await c.tools(c.mira);
    const handed = await call(mira, 'add_tasks', { tasks: [work(c.content.id, 'Campaign script'), work(c.video.id, 'Campaign cut')] });
    expect(handed.isError, text(handed)).toBeFalsy();
    const given = await c.db.select().from(tasks).where(eq(tasks.createdByAgentId, c.mira.id));
    expect(given.map(t => [t.title, t.departmentId, t.divisionId, t.assigneeAgentId]).sort()).toEqual([
      ['Campaign cut', c.video.id, null, c.vic.id],
      ['Campaign script', c.content.id, null, c.cora.id],
    ]);
    const outside = await call(mira, 'add_tasks', { tasks: [work(c.sales.id, 'Price list')] });
    expect(outside.isError).toBe(true);
    expect(text(outside)).toContain('division');
    expect(await c.db.select().from(tasks).where(eq(tasks.title, 'Price list'))).toEqual([]);
  });

  it('is given by the head of a department of the division as a request, and refused to the head of a department outside it', async () => {
    const c = await divisionsCompany();
    const asked = await call(await c.tools(c.vic), 'add_tasks', { tasks: [{ ...work('', 'Teaser cut'), department: undefined, division: c.marketing.id }] });
    expect(asked.isError, text(asked)).toBeFalsy();
    const [task] = await c.db.select().from(tasks).where(eq(tasks.title, 'Teaser cut'));
    expect(task).toMatchObject({ divisionId: c.marketing.id, departmentId: null, assigneeAgentId: c.mira.id });
    const outside = await call(await c.tools(c.sara), 'add_tasks', { tasks: [{ ...work('', 'Price list'), department: undefined, division: c.marketing.id }] });
    expect(outside.isError).toBe(true);
    expect(await c.db.select().from(tasks).where(eq(tasks.title, 'Price list'))).toEqual([]);
  });
  it('is refused while its project manager is switched off, and does not fall to the orchestrator', async () => {
    const c = await divisionsCompany();
    await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.mira.id));
    const given = await call(await c.tools(c.orchestrator), 'add_tasks', { tasks: [{ ...work('', 'Spring campaign'), department: undefined, division: c.marketing.id }] });
    expect(given.isError).toBe(true);
    expect(text(given)).toContain('switched off');
    expect(await c.db.select().from(tasks).where(eq(tasks.title, 'Spring campaign'))).toEqual([]);
  });
});

describe("what Hornhoof says of a department's task (в)", () => {
  it("goes to the head of the task's department, not to the head of the department next to it its holder comes from", async () => {
    const c = await divisionsCompany();
    const task = await c.taskOf({ departmentId: c.content.id }, c.val, 'Script for the teaser');
    await brokeDown(c.ctx, c.val.id, task, 'The program would not start three times.');
    expect(await triageOf(c, task.id)).toBe(c.cora.id);
  });

  it('goes from the head of a department in a division to its project manager, and from the manager to the orchestrator', async () => {
    const c = await divisionsCompany();
    const own = await c.taskOf({ departmentId: c.content.id }, c.cora, 'Editorial plan');
    await brokeDown(c.ctx, c.cora.id, own, 'Stuck.');
    expect(await triageOf(c, own.id)).toBe(c.mira.id);
    const plan = await c.taskOf({ divisionId: c.marketing.id }, c.mira, 'Division plan');
    await brokeDown(c.ctx, c.mira.id, plan, 'Stuck.');
    expect(await triageOf(c, plan.id)).toBe(c.orchestrator.id);
  });

  it('is answered by the project manager it went to, with a comment on the task of a department it is not in', async () => {
    const c = await divisionsCompany();
    const own = await c.taskOf({ departmentId: c.content.id }, c.cora, 'Editorial plan');
    await brokeDown(c.ctx, c.cora.id, own, 'Which budget holds?');
    const answered = await call(await c.tools(c.mira), 'comment', { task: own.number, text: 'The spring budget holds; go on.' });
    expect(answered.isError, text(answered)).toBeFalsy();
    expect(await c.db.select({ status: requests.status, answer: requests.answer }).from(requests).where(eq(requests.taskId, own.id))).toEqual([{ status: 'resolved_internal', answer: 'The spring budget holds; go on.' }]);
  });

  it('lets the project manager read the task only while the stuck request is still its to answer', async () => {
    const c = await divisionsCompany();
    await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.cora.id));
    const task = await c.taskOf({ departmentId: c.content.id }, c.wen, 'Teaser copy');
    await brokeDown(c.ctx, c.wen.id, task, 'Which tone holds?');
    expect(await triageOf(c, task.id)).toBe(c.mira.id);
    const read = await call(await c.tools(c.mira), 'task', { task: task.number });
    expect(read.isError, text(read)).toBeFalsy();
    /* Its head is back, so the request is the head's to answer now, and the manager no longer reads the department's task. */
    await c.db.update(agents).set({ switchedOffAt: null }).where(eq(agents.id, c.cora.id));
    const stale = await call(await c.tools(c.mira), 'task', { task: task.number });
    expect(stale.isError).toBe(true);
  });

  it("keeps a task a person's own assistant gave out from the project manager a stuck request went to", async () => {
    const c = await divisionsCompany();
    const own = await c.taskOf({ departmentId: c.content.id }, c.cora, 'A brief from Ava');
    await brokeDown(c.ctx, c.cora.id, own, 'Stuck.');
    expect(await triageOf(c, own.id)).toBe(c.mira.id);
    expect((await call(await c.tools(c.mira), 'task', { task: own.number })).isError).toBeFalsy();
    /* Work an assistant gave out goes back to it when stuck, so the task is made the assistant's after the request is open. */
    const [assistant] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Ava', kind: 'assistant', model: '' }).returning();
    await c.db.update(tasks).set({ createdByAgentId: assistant!.id }).where(eq(tasks.id, own.id));
    const read = await call(await c.tools(c.mira), 'task', { task: own.number });
    expect(read.isError).toBe(true);
  });

  it('goes from the head of a department in no division to the orchestrator, as before', async () => {
    const c = await divisionsCompany();
    const own = await c.taskOf({ departmentId: c.sales.id }, c.sara, 'Price list');
    await brokeDown(c.ctx, c.sara.id, own, 'Stuck.');
    expect(await triageOf(c, own.id)).toBe(c.orchestrator.id);
  });
});

describe('letters between employees of a division', () => {
  const send = async (c: Awaited<ReturnType<typeof divisionsCompany>>, from: { id: string }, to: { id: string }) =>
    call(await c.tools(from), 'message_employee', { employee: to.id, text: 'Can you look at the script?' });

  it('take an employee to the head of its own department, and send it there for a department next to it', async () => {
    const c = await divisionsCompany();
    const own = await send(c, c.wen, c.cora);
    expect(own.isError, text(own)).toBeFalsy();
    const next = await send(c, c.wen, c.vic);
    expect(next.isError).toBe(true);
    expect(text(next)).toContain('Cora');
    expect(text(next)).not.toContain('orchestrator');
  });

  it('send an employee whose head is off to the orchestrator, whom it writes to, not to the project manager', async () => {
    const c = await divisionsCompany();
    await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.cora.id));
    const next = await send(c, c.wen, c.val);
    expect(next.isError).toBe(true);
    expect(text(next)).toContain('write to the orchestrator');
    expect(text(next)).not.toContain('Mira');
  });

  it('take a head to its project manager and to the head next to it, and send it to the manager for an employee next to it', async () => {
    const c = await divisionsCompany();
    const up = await send(c, c.cora, c.mira);
    expect(up.isError, text(up)).toBeFalsy();
    const head = await send(c, c.cora, c.vic);
    expect(head.isError, text(head)).toBeFalsy();
    const next = await send(c, c.cora, c.val);
    expect(next.isError).toBe(true);
    expect(text(next)).toContain('Mira');
    const down = await send(c, c.mira, c.vic);
    expect(down.isError, text(down)).toBeFalsy();
  });

  it("take what a head of a division tells up to its project manager, and the manager's summary to the orchestrator", async () => {
    const c = await divisionsCompany();
    const tell = async (from: { id: string }, words: string) => call(await c.tools(from), 'tell_orchestrator', { text: words });
    const head = await tell(c.cora, 'The editorial plan needs a decision on the budget.');
    expect(text(head)).toBe('Told Mira, the project manager of your division.');
    expect((await c.woken(c.mira.id)).map(j => j.prompt)).toEqual([expect.stringContaining('The editorial plan needs a decision on the budget.')]);
    const summary = await tell(c.mira, 'Daily summary: the campaign is on time.');
    expect(text(summary)).toBe('Told the orchestrator.');
    expect((await c.woken(c.orchestrator.id)).map(j => j.prompt)).toEqual([expect.stringContaining('Daily summary: the campaign is on time.')]);
    expect(text(await tell(c.sara, 'The price list is late.'))).toBe('Told the orchestrator.');
  });

  /* New by Ivan's word of 08.12: heads of departments talk to each other directly on substance, a few well-weighed letters.
     Before, a head wrote only within its own department and to the orchestrator. */
  it('take a head of a department in no division straight to the head of another department, and send it to the orchestrator for its employee', async () => {
    const c = await divisionsCompany();
    const head = await send(c, c.sara, c.cora);
    expect(head.isError, text(head)).toBeFalsy();
    const across = await send(c, c.sara, c.wen);
    expect(across.isError).toBe(true);
    expect(text(across)).toContain('orchestrator');
  });
});
