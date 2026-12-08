import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { requests, tasks } from '../src/db/schema.js';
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
    expect((await c.queued(c.mira.id)).map(j => j.taskId)).toEqual([task!.id]);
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

  it('take a head to its project manager, who passes on what goes to the department next to it', async () => {
    const c = await divisionsCompany();
    const up = await send(c, c.cora, c.mira);
    expect(up.isError, text(up)).toBeFalsy();
    const next = await send(c, c.cora, c.vic);
    expect(next.isError).toBe(true);
    expect(text(next)).toContain('Mira');
    const down = await send(c, c.mira, c.vic);
    expect(down.isError, text(down)).toBeFalsy();
  });

  it('send a head of a department in no division to the orchestrator for another department, as before', async () => {
    const c = await divisionsCompany();
    const across = await send(c, c.sara, c.cora);
    expect(across.isError).toBe(true);
    expect(text(across)).toContain('orchestrator');
  });
});
