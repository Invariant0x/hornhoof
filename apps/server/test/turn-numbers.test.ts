import { asc, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { companies, departments, taskEvents, tasks, turns } from '../src/db/schema.js';
import { nextTurnNumber } from '../src/modules/tasks/numbers.js';
import { findingTurnReport } from '../src/modules/tasks/review-findings.js';
import { ensureOpenTurn } from '../src/modules/tasks/turn-department.js';
import { createRoute } from '../src/modules/tasks/echelons-store.js';
import { developmentStages } from './templates-once.js';
import { call, company, text } from './turns-company.js';

type Company = Awaited<ReturnType<typeof company>>;

const SHOP = 'https://github.com/acme/shop.git';
const repo = (c: Company, departmentId: string, url: string) => c.db.update(departments).set({ repoUrl: url }).where(eq(departments.id, departmentId));
/* Opens the department's turn, releases it and says which number it had. */
const release = async (c: Company, departmentId: string) => {
  const turn = (await c.db.transaction(tx => ensureOpenTurn(tx, c.companyId, departmentId)))!;
  await c.db.update(turns).set({ status: 'closed', closedAt: new Date() }).where(eq(turns.id, turn.id));
  return turn.number;
};
const seed = async (c: Company, departmentId: string, number: number, status: 'open' | 'closed', minutes = 0, title = `Turn ${number} of ${departmentId}`) => {
  const at = new Date(Date.parse('2026-11-04T10:00:00.000Z') + minutes * 60_000);
  const [row] = await c.db.insert(turns).values({ companyId: c.companyId, departmentId, number, title, goal: title, status, openedAt: at, createdAt: at, closedAt: status === 'closed' ? new Date(at.getTime() + 30_000) : null }).returning();
  return row!;
};
const titles = async (c: Company) => (await c.db.select({ d: turns.departmentId, n: turns.number, title: turns.title }).from(turns).orderBy(asc(turns.createdAt))).map(t => t.title);

describe('turn numbers of a department', () => {
  it('start at one in each department and go on within it alone', async () => {
    const c = await company();
    await repo(c, c.dev.id, SHOP);
    await repo(c, c.sales.id, 'https://github.com/acme/site.git');
    const given: number[] = [];
    for (const department of [c.dev, c.dev, c.sales, c.dev, c.sales]) given.push(await release(c, department.id));
    expect(given).toEqual([1, 2, 1, 3, 2]);
  });

  it('go on after the last turn of that department, whatever another department or the company reached', async () => {
    const c = await company();
    await repo(c, c.dev.id, SHOP);
    await repo(c, c.sales.id, 'https://github.com/acme/site.git');
    await seed(c, c.dev.id, 45, 'closed');
    await seed(c, c.sales.id, 41, 'closed', 1);
    await seed(c, c.sales.id, 46, 'open', 2);
    await c.db.update(companies).set({ turnNumbersUsed: 60 });
    expect(await release(c, c.dev.id)).toBe(46);
    expect(await release(c, c.dev.id)).toBe(47);
  });

  it('skip a number another department gave in the same repository, where the branch turn-N is one', async () => {
    const c = await company();
    await repo(c, c.dev.id, SHOP);
    await repo(c, c.sales.id, 'https://github.com/Acme/Shop/');
    expect(await release(c, c.dev.id)).toBe(1);
    expect(await release(c, c.sales.id)).toBe(2);
    expect(await release(c, c.dev.id)).toBe(3);
  });

  it('go on after its own last for a department that left its repository', async () => {
    const c = await company();
    await repo(c, c.sales.id, SHOP);
    await seed(c, c.dev.id, 7, 'closed');
    expect(await c.db.transaction(tx => nextTurnNumber(tx, { id: c.dev.id, companyId: c.companyId, repoUrl: null }))).toBe(8);
  });

  it('are unique within a department and free in every other', async () => {
    const c = await company();
    await seed(c, c.dev.id, 46, 'closed');
    await seed(c, c.sales.id, 46, 'closed');
    await expect(seed(c, c.dev.id, 46, 'open')).rejects.toMatchObject({ cause: { constraint: 'turns_department_number' } });
  });
});

describe('a turn named by its number', () => {
  it('is the one of the department named, where departments share the number', async () => {
    const c = await company();
    await seed(c, c.dev.id, 46, 'open', 0, 'Dev work');
    await seed(c, c.sales.id, 46, 'open', 1, 'Sales work');
    const boss = await c.tools(c.orchestrator);
    const vague = await call(boss, 'edit_turn', { turn: 46, title: 'Which' });
    expect(vague.isError).toBe(true);
    expect(text(vague)).toContain(c.dev.id);
    expect(text(vague)).toContain(c.sales.id);
    expect((await call(boss, 'edit_turn', { turn: 46, department: c.sales.id, title: 'Launch' })).isError).toBeFalsy();
    expect(await titles(c)).toEqual(['Dev work', 'Launch']);
    const nowhere = await call(boss, 'edit_turn', { turn: 46, department: c.design.id, title: 'None' });
    expect(nowhere.isError).toBe(true);
    expect(text(nowhere)).toMatch(/no turn 46/);
  });

  it('is its own for a head, who changes no other department', async () => {
    const c = await company();
    await seed(c, c.dev.id, 46, 'open', 0, 'Dev work');
    await seed(c, c.sales.id, 46, 'open', 1, 'Sales work');
    await seed(c, c.sales.id, 45, 'closed', 2, 'Sales past');
    const head = await c.tools(c.hana);
    expect((await call(head, 'edit_turn', { turn: 46, title: 'Payments' })).isError).toBeFalsy();
    for (const foreign of [{ turn: 46, department: c.sales.id, title: 'Mine' }, { turn: 45, title: 'Mine' }]) {
      const refused = await call(head, 'edit_turn', foreign);
      expect(refused.isError).toBe(true);
      expect(text(refused)).toMatch(/your own department/);
    }
    expect(await titles(c)).toEqual(['Payments', 'Sales work', 'Sales past']);
  });

  it('is the open one where only one open turn has the number', async () => {
    const c = await company();
    await seed(c, c.dev.id, 5, 'closed', 0, 'Dev past');
    await seed(c, c.sales.id, 5, 'open', 1, 'Sales now');
    expect((await call(await c.tools(c.orchestrator), 'edit_turn', { turn: 5, title: 'Sales next' })).isError).toBeFalsy();
    expect(await titles(c)).toEqual(['Dev past', 'Sales next']);
  });

  it('reads in the pipeline report the turn of the department named, with its own findings', async () => {
    const c = await company();
    await seed(c, c.dev.id, 5, 'open', 0, 'Dev five');
    const sales = await seed(c, c.sales.id, 5, 'open', 1, 'Sales five');
    const [task] = await c.db.insert(tasks).values({ companyId: c.companyId, number: 90, turnId: sales.id, departmentId: c.sales.id, title: 'Legacy review', brief: '', body: '', status: 'done', closedAt: new Date() }).returning();
    await c.db.transaction(tx => createRoute(tx, task!, {}, developmentStages()));
    await c.db.insert(taskEvents).values({ companyId: c.companyId, taskId: task!.id, kind: 'verdict', agentId: c.sara.id, text: 'Legacy', data: { pass: true, findings: 7 } });
    const boss = await c.tools(c.orchestrator);
    const vague = await call(boss, 'pipeline_report', { turn: 5 });
    expect(vague.isError).toBe(true);
    expect(text(vague)).toContain(c.sales.id);
    const read = async (department: string) => JSON.parse(text(await call(boss, 'pipeline_report', { turn: 5, department }))) as { turn: { title: string }; reviewFindings: { current: { status: string } } };
    expect([await read(c.dev.id), await read(c.sales.id)].map(r => [r.turn.title, r.reviewFindings.current.status])).toEqual([['Dev five', 'recorded'], ['Sales five', 'unavailable']]);
    const screen = async (department: string) => (await c.get(c.ceoToken, `/api/departments/${department}/pipeline?turn=5`)).json().report.turn.title as string;
    expect([await screen(c.dev.id), await screen(c.sales.id)]).toEqual(['Dev five', 'Sales five']);
  });

  it('reads no findings as one turn where removed departments both had the number', async () => {
    const c = await company();
    const removed = async (title: string, minutes: number) => {
      const turn = await seed(c, c.design.id, 9, 'closed', minutes, title);
      await c.db.update(turns).set({ departmentId: null }).where(eq(turns.id, turn.id));
      return turn;
    };
    const one = await removed('Design nine', 0);
    await c.db.insert(tasks).values({ companyId: c.companyId, number: 91, turnId: one.id, departmentId: null, title: 'Gone work', brief: '', body: '', status: 'done', closedAt: new Date() });
    expect(await findingTurnReport(c.db, c.companyId, null, 9)).toMatchObject({ status: 'recorded' });
    await removed('Sales nine', 1);
    await expect(findingTurnReport(c.db, c.companyId, null, 9)).rejects.toMatchObject({ status: 409 });
    expect(await findingTurnReport(c.db, c.companyId, c.dev.id, 9)).toMatchObject({ status: 'recorded' });
  });
});

describe('the list of turns', () => {
  it('puts released turns by when they came out, then the open ones by when they opened, whatever their numbers', async () => {
    const c = await company();
    await seed(c, c.dev.id, 45, 'closed', 0, 'Dev 45');
    await seed(c, c.sales.id, 2, 'closed', 10, 'Sales 2');
    await seed(c, c.dev.id, 46, 'open', 20, 'Dev 46');
    await seed(c, c.sales.id, 3, 'open', 30, 'Sales 3');
    const list = (await c.get(c.ceoToken, '/api/turns')).json().turns as { title: string }[];
    expect(list.map(t => t.title)).toEqual(['Dev 45', 'Sales 2', 'Dev 46', 'Sales 3']);
    expect((await c.get(c.ceoToken, '/api/turns/current')).json().turn.title).toBe('Dev 46');
  });
});
