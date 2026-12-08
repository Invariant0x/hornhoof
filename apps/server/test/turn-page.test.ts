import { describe, expect, it } from 'vitest';
import { agents, companies, departments, taskRoutes, tasks, turns } from '../src/db/schema.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* #2437: a turn that ran long holds a thousand goals, and its card opens as fast as one of ten: the newest goals come a page
   at a time, with the tasks under them, and how many there are in all. Made-up work. */
const GOALS = 1000;
const FIRST = 10_001;
const LAST = FIRST + GOALS - 1;

type Line = { number: number; parentId: string | null; title: string };
type Page = { tasks: Line[]; next: number | null; total: number };

/* Turn 47 of Development with a thousand done goals, numbered FIRST to LAST. The newest goal is the work of another person's
   assistant's own agent, which nobody else knows of; the five newest that everyone sees have a task under them each, one of which
   is that assistant's too. A goal of another turn and one of no turn stay out. */
async function longTurn() {
  const { app, db } = await testApp();
  const ceoToken = await setUpCompany(app);
  const [company] = await db.select().from(companies);
  const companyId = company!.id;
  const [dept] = await db.insert(departments).values({ companyId, templateKey: 'development', roleCode: 'DEV', repoUrl: 'https://github.com/acme/shop.git' }).returning();
  const [turn, other] = await db.insert(turns).values([
    { companyId, departmentId: dept!.id, number: 47, goal: 'A long turn', status: 'open', openedAt: new Date() },
    { companyId, departmentId: dept!.id, number: 46, goal: 'The turn before', status: 'closed', openedAt: new Date(), closedAt: new Date() },
  ]).returning();
  const [helper] = await db.insert(agents).values({ companyId, kind: 'assistant', name: 'Helper of another person', model: '' }).returning();
  const closedAt = new Date();
  const done = { companyId, departmentId: dept!.id, status: 'done' as const, closedAt };
  const goals = await db.insert(tasks).values(Array.from({ length: GOALS }, (_, i) => ({
    ...done, number: FIRST + i, title: `Goal ${FIRST + i}`, turnId: turn!.id, ...(FIRST + i === LAST ? { assigneeAgentId: helper!.id } : {}),
  }))).returning();
  const newest = goals.filter(g => g.number < LAST).sort((a, b) => b.number - a.number).slice(0, 5);
  const parts = await db.insert(tasks).values(newest.map((goal, i) => ({ ...done, number: 20_000 + i, title: `Part of ${goal.number}`, parentId: goal.id, turnId: turn!.id, ...(i === 4 ? { assigneeAgentId: helper!.id } : {}) }))).returning();
  const away = await db.insert(tasks).values([
    { ...done, number: 30_000, title: 'Of the turn before', turnId: other!.id },
    { ...done, number: 30_001, title: 'Of no turn' },
  ]).returning();
  /* Each task keeps its route, closed as the work ended. */
  const state: typeof taskRoutes.$inferInsert['state'] = { kind: 'development_echelons', version: 1, resultKind: 'coordination', stage: null, phase: 'done', candidateId: null, assignment: null, stages: [], abilities: {}, security: { required: false, reason: null, addedBy: null } };
  await db.insert(taskRoutes).values([...goals, ...parts, ...away].map(task => ({ taskId: task.id, companyId, state, paths: [] })));
  const page = async (query = '') => {
    const res = await app.inject({ method: 'GET', url: `/api/turns/${turn!.id}/tasks${query}`, ...as(ceoToken) });
    return { status: res.statusCode, body: res.json() as Page };
  };
  return { app, ceoToken, turn: turn!, newest, page };
}

const numbers = (lines: Line[]) => lines.filter(l => !l.parentId).map(l => l.number);
const goalsFrom = (top: number, count: number) => Array.from({ length: count }, (_, i) => top - i);

describe('what went into a long turn, a page at a time (#2437)', () => {
  it('gives the newest fifty goals of a thousand at once, with the tasks under them and how many there are', async () => {
    const f = await longTurn();
    const started = performance.now();
    const { status, body } = await f.page();
    const took = performance.now() - started;
    expect(status).toBe(200);
    /* The newest goal is the work of another person's assistant: neither it nor the count knows of it. */
    expect(numbers(body.tasks)).toEqual(goalsFrom(LAST - 1, 50));
    expect(body.total).toBe(GOALS - 1);
    expect(body.next).toBe(LAST - 50);
    /* The tasks under the goals of the page come with them, but that assistant's. */
    expect(body.tasks.filter(l => l.parentId).map(l => l.title).sort()).toEqual(f.newest.slice(0, 4).map(g => `Part of ${g.number}`).sort());
    expect(body.tasks.map(l => l.title)).not.toContain('Of the turn before');
    expect(body.tasks.map(l => l.title)).not.toContain('Of no turn');
    expect(JSON.stringify(body)).not.toContain('Helper of another person');
    expect(took).toBeLessThan(3_000);
  });

  it('goes on from where a page ended until the last, which says there is no other, each goal once', async () => {
    const f = await longTurn();
    const seen: number[] = [];
    let query = '?limit=100';
    for (let pages = 0; pages < 20; pages++) {
      const { status, body } = await f.page(query);
      expect(status).toBe(200);
      expect(numbers(body.tasks).length).toBeLessThanOrEqual(100);
      seen.push(...numbers(body.tasks));
      if (body.next === null) break;
      query = `?limit=100&before=${body.next}`;
    }
    expect(seen).toEqual(goalsFrom(LAST - 1, GOALS - 1));
  });

  it('takes a page of a hundred at most, and knows no turn of another company or none', async () => {
    const f = await longTurn();
    expect((await f.page('?limit=101')).status).toBe(400);
    expect((await f.page('?limit=0')).status).toBe(400);
    expect((await f.page('?after=3')).status).toBe(400);
    const res = await f.app.inject({ method: 'GET', url: '/api/turns/00000000-0000-4000-8000-000000002437/tasks', ...as(f.ceoToken) });
    expect(res.statusCode).toBe(404);
  });
});
