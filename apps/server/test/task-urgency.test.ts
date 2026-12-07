import { cp, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PGlite } from '@electric-sql/pglite';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { and, eq } from 'drizzle-orm';
import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import type { SqlMode } from '../src/db/agent-sql.js';
import { MIGRATIONS } from '../src/db/client.js';
import { agents, companies, departments, jobs, people, subscriptions, taskEvents, tasks, teams, turns } from '../src/db/schema.js';
import { applyTeams } from '../src/modules/departments/routes.js';
import { cancel, createTask, report, submit, updateTask, type NewTask } from '../src/modules/tasks/engine.js';
import { routeOf, routeSnapshot } from '../src/modules/tasks/echelons-store.js';
import { mayHoldTask, setUrgent, urgentOnlyAgents } from '../src/modules/tasks/urgency.js';
import { BASE, HEAD } from './development-echelons-fixture.js';
import { agentSqlOn, as, createTestDb, invitePerson, listen, mcp, setUpCompany, testApp } from './helpers.js';

type Res = { content: { text: string }[]; isError?: boolean };
const call = async (c: Client, name: string, args: Record<string, unknown>) => (await c.callTool({ name, arguments: args })) as Res;
const text = (r: Res) => r.content[0]!.text;
const reason = (p: Promise<unknown>) => p.then(() => 'ok', (err: { reason?: string }) => err.reason);

async function company() {
  const { app, db } = await testApp();
  await listen(app);
  const ceoToken = await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const companyId = acme!.id;
  const [ceo] = await db.select().from(people);
  const [sub] = await db.select().from(subscriptions);
  const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  const [dev, sales] = await db
    .insert(departments)
    .values([
      { companyId, templateKey: 'development', roleCode: 'DEV', position: 1 },
      { companyId, templateKey: 'sales', roleCode: 'SAL', position: 2 },
    ])
    .returning();
  const hire = async (name: string, kind: 'head' | 'worker', roleKey: string, departmentId = dev!.id) =>
    (await db.insert(agents).values({ companyId, kind, name, roleKey, departmentId, model: '', subscriptionId: sub!.id }).returning())[0]!;
  const head = await hire('Hana', 'head', 'DEV-HEAD');
  const sal = await hire('Sal', 'head', 'SAL-HEAD', sales!.id);
  const bruno = await hire('Bruno', 'worker', 'DEV-BE');
  const robin = await hire('Robin', 'worker', 'DEV-BE');
  const [quick] = await db.insert(teams).values({ companyId, departmentId: dev!.id, name: 'Quick' }).returning();
  await db.update(agents).set({ teamId: quick!.id }).where(eq(agents.id, robin.id));
  let n = 0;
  /* Hornhoof's tools as a running turn of this agent sees them; a turn the CEO started answers the CEO. */
  const tools = async (agent: { id: string }, answersCeo = false) => {
    const token = `tool-token-${++n}-0123456789abcdef0123456789`;
    await db.insert(jobs).values({ companyId, subscriptionId: sub!.id, agentId: agent.id, kind: 'conversation', prompt: 'hi', timeoutMs: 900000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(token), answersCeo, createdBy: answersCeo ? ceo!.id : null });
    return mcp(app, token);
  };
  const CEO = { personId: ceo!.id };
  const root = async (more: Partial<NewTask> = {}, actor: Parameters<typeof createTask>[1] = CEO) =>
    (await createTask(app.ctx, actor, { title: 'Payments', brief: '', body: '', departmentId: dev!.id, assigneeAgentId: head.id, ...more })).task;
  const under = async (parentId: string, more: Partial<NewTask> = {}) =>
    (await createTask(app.ctx, { agentId: head.id }, { title: 'Checkout', brief: '', body: '', departmentId: dev!.id, parentId, assigneeAgentId: bruno.id, executor: true, resultKind: 'code', ...more })).task;
  const read = async (id: string) => (await db.select().from(tasks).where(eq(tasks.id, id)))[0]!;
  const elsewhere = async () => {
    const [other] = await db.insert(companies).values({ name: 'Other', singleton: false }).returning();
    const [theirs] = await db.insert(departments).values({ companyId: other!.id, templateKey: 'development', roleCode: 'DEV' }).returning();
    const [team] = await db.insert(teams).values({ companyId: other!.id, departmentId: theirs!.id, name: 'Theirs', urgentOnly: true }).returning();
    const [agent] = await db.insert(agents).values({ companyId: other!.id, kind: 'worker', name: 'Olga', roleKey: 'DEV-BE', departmentId: theirs!.id, teamId: team!.id, model: '' }).returning();
    const [task] = await db.insert(tasks).values({ companyId: other!.id, number: 1, title: 'Theirs', departmentId: theirs!.id }).returning();
    return { company: other!, department: theirs!, team: team!, agent: agent!, task: task! };
  };
  return { app, db, ctx: app.ctx, companyId, ceoToken, ceo: ceo!, CEO, orchestrator: orchestrator!, dev: dev!, sales: sales!, head, sal, bruno, robin, quick: quick!, tools, root, under, read, elsewhere };
}

const makeTurn = (db: Awaited<ReturnType<typeof company>>['db'], companyId: string, departmentId: string) =>
  db.insert(turns).values({ companyId, departmentId, number: 4, title: 'Payments', goal: 'Card payments.', status: 'open', openedAt: new Date() });

describe('a new task', () => {
  it('is not urgent unless someone who may says so, whatever its title says', async () => {
    const c = await company();
    expect((await c.root({ title: 'URGENT: срочно, critical' }, { agentId: c.head.id })).urgent).toBe(false);
    const parent = await c.root();
    const client = await c.tools(c.head);
    const res = await call(client, 'create_task', { title: 'URGENT', brief: 'срочно', body: 'urgent', executor: c.robin.id, parent: parent.number, subtaskReason: 'other_owner', urgent: true });
    expect(res.isError, text(res)).toBeFalsy();
    const [made] = await c.db.select().from(tasks).where(eq(tasks.title, 'URGENT'));
    expect(made!.urgent).toBe(false);
  });

  it('under an urgent task is urgent, at every depth', async () => {
    const c = await company();
    const top = await c.root({ urgent: true });
    const part = await c.under(top.id);
    const inner = await c.under(part.id, { title: 'Inner' });
    expect([top.urgent, part.urgent, inner.urgent]).toEqual([true, true, true]);
  });

  it('under a task that is not urgent is not urgent, whatever is asked', async () => {
    const c = await company();
    expect((await c.under((await c.root()).id, { urgent: true })).urgent).toBe(false);
  });

  it('keeps urgent executable work urgent when its candidate moves to required Review', async () => {
    const c = await company();
    await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git' }).where(eq(departments.id, c.dev.id));
    await c.db.update(agents).set({ model: 'claude-opus-5-5' }).where(eq(agents.id, c.bruno.id));
    const [rita] = await c.db.insert(agents).values({ companyId: c.companyId, kind: 'worker', name: 'Rita', roleKey: 'DEV-REV', departmentId: c.dev.id, model: 'claude-opus-5-5', subscriptionId: c.bruno.subscriptionId, skills: c.ctx.templates.roles.get('DEV-REV')!.skills.filter(s => s.on).map(s => s.id) }).returning();
    c.ctx.readCommit = async (_repo, want) => ({ branch: 'task' in want ? `task-${want.task}` : want.branch, commitSha: HEAD });
    c.ctx.readCompare = async (_repo, want) => ({ complete: true, baseSha: want.base, headSha: want.head, paths: ['logic/totals.ts'], diff: '@@ -1 +1 @@\n-old\n+new' });
    await makeTurn(c.db, c.companyId, c.dev.id);
    const top = await c.root({ urgent: true, riskClass: 'access' });
    const code = await c.under(top.id, { small: true, paths: ['logic/totals.ts'], reviewerAgentId: rita!.id });
    const moved = await submit(c.ctx, c.bruno.id, code.id, { summary: 'Done.', evidence: 'Changed total tests.', review: { baseCommit: BASE } });
    expect(moved.task).toMatchObject({ urgent: true, assigneeAgentId: rita!.id, status: 'review' });
    expect(routeSnapshot(await routeOf(c.db, moved.task), rita!.id)).toMatchObject({ stage: 'review', phase: 'active', ownerAgentId: rita!.id });
    expect(await c.db.select().from(tasks).where(and(eq(tasks.companyId, c.companyId), eq(tasks.title, 'Review of turn 4')))).toEqual([]);
  });

  it.each(['other_head', 'worker'] as const)('with nothing above it is refused as urgent from a %s', async who => {
    const c = await company();
    const actor = { agentId: who === 'other_head' ? c.sal.id : c.bruno.id };
    expect(await reason(c.root({ urgent: true }, actor))).toBe('urgent_not_allowed');
  });

  it('with nothing above it is urgent when the department head, the orchestrator or the CEO says so', async () => {
    const c = await company();
    expect((await c.root({ urgent: true }, { agentId: c.head.id })).urgent).toBe(true);
    expect((await c.root({ urgent: true }, { agentId: c.orchestrator.id })).urgent).toBe(true);
    expect((await c.root({ urgent: true })).urgent).toBe(true);
    expect(await reason(c.root({ urgent: true, departmentId: null }, { agentId: c.head.id }))).toBe('urgent_not_allowed');
  });

  it('is refused as urgent from people and agents of another company', async () => {
    const c = await company();
    const { agent } = await c.elsewhere();
    const [theirOrchestrator] = await c.db.insert(agents).values({ companyId: agent.companyId, kind: 'orchestrator', name: 'Theirs', roleKey: 'ORCH', model: '' }).returning();
    expect(await reason(c.root({ urgent: true }, { agentId: theirOrchestrator!.id }))).toBe('urgent_not_allowed');
  });
});

describe('the task route', () => {
  it("takes urgent only from the CEO, the CEO delegate or the department's people", async () => {
    const c = await company();
    const post = (token: string, urgent?: unknown) => c.app.inject({ method: 'POST', url: '/api/tasks', payload: { title: 'Fix', department: c.dev.id, ...(urgent === undefined ? {} : { urgent }) }, ...as(token) });
    const whole = await invitePerson(c.app, c.ceoToken, { name: 'Wes', email: 'wes@acme.com', access: { whole: true } });
    const listed = await invitePerson(c.app, c.ceoToken, { name: 'Lee', email: 'lee@acme.com', access: { departments: [c.dev.id] } });
    const made = await post(c.ceoToken, true);
    expect(made.statusCode).toBe(201);
    expect(made.json().task.urgent).toBe(true);
    expect((await post(c.ceoToken)).json().task.urgent).toBe(false);
    expect((await post(whole, true)).statusCode).toBe(403);
    expect((await post(listed)).json().task.urgent).toBe(false);
    expect((await post(listed, true)).json().task.urgent).toBe(true);
    expect((await post(c.ceoToken, 'yes')).statusCode).toBe(400);
  });

  it('sets a task urgent for the CEO, and for nobody else or in another company', async () => {
    const c = await company();
    const top = await c.root();
    const put = (id: string, token: string, urgent: unknown = true) => c.app.inject({ method: 'PUT', url: `/api/tasks/${id}/urgent`, payload: { urgent }, ...as(token) });
    const whole = await invitePerson(c.app, c.ceoToken, { name: 'Wes', email: 'wes@acme.com', access: { whole: true } });
    expect((await put(top.id, whole)).statusCode).toBe(403);
    expect((await c.read(top.id)).urgent).toBe(false);
    expect((await put((await c.elsewhere()).task.id, c.ceoToken)).statusCode).toBe(404);
    expect((await put(top.id, c.ceoToken, 'yes')).statusCode).toBe(400);
    const set = await put(top.id, c.ceoToken);
    expect(set.statusCode).toBe(200);
    expect(set.json().task.urgent).toBe(true);
  });
});

describe('the orchestrator', () => {
  const item = (c: Awaited<ReturnType<typeof company>>, title: string, urgent?: boolean) => ({ department: c.dev.id, title, brief: '', body: '', ...(urgent === undefined ? {} : { urgent }) });

  it('gives out urgent tasks in any turn, as the owner in a turn nobody\'s words opened', async () => {
    const c = await company();
    const woken = await c.tools(c.orchestrator);
    const urgent = await call(woken, 'add_tasks', { tasks: [item(c, 'Woken', true)] });
    expect(urgent.isError, text(urgent)).toBeFalsy();
    const plain = await call(woken, 'add_tasks', { tasks: [item(c, 'Plain work')] });
    expect(plain.isError, text(plain)).toBeFalsy();
    const rows = await c.db.select().from(tasks);
    expect(rows.find(t => t.title === 'Woken')!.urgent).toBe(true);
    expect(rows.find(t => t.title === 'Plain work')!.urgent).toBe(false);
  });

  it('alone has set_urgent, and set_team_urgent_only beside heads, who mark their own sub-units', async () => {
    const c = await company();
    const names = async (agent: { id: string }) => (await (await c.tools(agent)).listTools()).tools.map(t => t.name);
    expect(await names(c.orchestrator)).toEqual(expect.arrayContaining(['set_urgent', 'set_team_urgent_only']));
    const head = await names(c.head);
    expect(head).not.toContain('set_urgent');
    expect(head).toContain('set_team_urgent_only');
    const worker = await names(c.bruno);
    expect(worker).not.toContain('set_urgent');
    expect(worker).not.toContain('set_team_urgent_only');
  });

  it('sets a task urgent in any turn, with all that is under it', async () => {
    const c = await company();
    const top = await c.root();
    const part = await c.under(top.id);
    const res = await call(await c.tools(c.orchestrator), 'set_urgent', { task: top.number, urgent: true });
    expect(res.isError, text(res)).toBeFalsy();
    expect([(await c.read(top.id)).urgent, (await c.read(part.id)).urgent]).toEqual([true, true]);
  });

  it('sets a team to urgent work only in any turn', async () => {
    const c = await company();
    const args = { department: c.dev.id, team: c.quick.id, urgentOnly: true };
    const res = await call(await c.tools(c.orchestrator), 'set_team_urgent_only', args);
    expect(res.isError, text(res)).toBeFalsy();
    expect((await c.db.select().from(teams).where(eq(teams.id, c.quick.id)))[0]!.urgentOnly).toBe(true);
  });
});

describe('setting a task urgent', () => {
  it('takes all that is under it along, both ways, closed work too, and what comes later follows', async () => {
    const c = await company();
    const top = await c.root();
    const part = await c.under(top.id);
    const inner = await c.under(part.id, { title: 'Inner' });
    const closed = await c.under(top.id, { title: 'Closed' });
    await cancel(c.ctx, c.CEO, closed.id, 'Not needed.');
    await setUrgent(c.ctx, c.CEO, top.id, true);
    const urgency = async () => Promise.all([top, part, inner, closed].map(async t => (await c.read(t.id)).urgent));
    expect(await urgency()).toEqual([true, true, true, true]);
    expect((await c.under(inner.id, { title: 'Later' })).urgent).toBe(true);
    await setUrgent(c.ctx, c.CEO, top.id, false);
    expect(await urgency()).toEqual([false, false, false, false]);
  });

  it('wakes nobody and takes no move from those who read the task, and the log says who did it', async () => {
    const c = await company();
    const top = await c.root();
    const moved = await setUrgent(c.ctx, { agentId: c.orchestrator.id }, top.id, true);
    expect(moved.wakes).toEqual([]);
    const after = await c.read(top.id);
    expect(after.version).toBe(top.version);
    expect(after.assigneeAgentId).toBe(top.assigneeAgentId);
    const log = await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, top.id)).orderBy(taskEvents.id);
    expect(log.at(-1)).toMatchObject({ kind: 'updated', agentId: c.orchestrator.id, data: { fields: ['urgent'], urgent: true } });
  });

  it('leaves the rest of the company as it is', async () => {
    const c = await company();
    const other = await c.root({ title: 'Other work' });
    const { task } = await c.elsewhere();
    await setUrgent(c.ctx, c.CEO, (await c.root()).id, true);
    expect((await c.read(other.id)).urgent).toBe(false);
    expect((await c.read(task.id)).urgent).toBe(false);
  });

  it('is refused for work under another task, which follows the task above it', async () => {
    const c = await company();
    const part = await c.under((await c.root()).id);
    expect(await reason(setUrgent(c.ctx, c.CEO, part.id, true))).toBe('urgent_follows_parent');
    expect((await c.read(part.id)).urgent).toBe(false);
  });

  it('is refused for a closed task', async () => {
    const c = await company();
    const top = await c.root();
    await cancel(c.ctx, c.CEO, top.id, 'Not needed.');
    expect(await reason(setUrgent(c.ctx, c.CEO, top.id, true))).toBe('task_invalid');
  });

  it('is allowed to the department head, and refused to another head, a worker and a person who does not act as the CEO', async () => {
    const c = await company();
    const top = await c.root();
    const [person] = await c.db.insert(people).values({ companyId: c.companyId, name: 'Wes', email: 'wes@acme.com', status: 'active', scopeKind: 'company' }).returning();
    for (const actor of [{ agentId: c.sal.id }, { agentId: c.bruno.id }, { personId: person!.id }]) {
      expect(await reason(setUrgent(c.ctx, actor, top.id, true))).toBe('urgent_not_allowed');
    }
    expect((await c.read(top.id)).urgent).toBe(false);
    await setUrgent(c.ctx, { agentId: c.head.id }, top.id, true);
    expect((await c.read(top.id)).urgent).toBe(true);
    const log = await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, top.id)).orderBy(taskEvents.id);
    expect(log.at(-1)).toMatchObject({ kind: 'updated', agentId: c.head.id, data: { fields: ['urgent'], urgent: true } });
  });

  it('is refused for a task of another company, and from another company', async () => {
    const c = await company();
    const { task } = await c.elsewhere();
    expect(await reason(setUrgent(c.ctx, c.CEO, task.id, true))).toBe('urgent_not_allowed');
    expect((await c.read(task.id)).urgent).toBe(false);
  });
});

describe('what people and agents read', () => {
  it('tells of a task\'s urgency in its line and in full', async () => {
    const c = await company();
    const top = await c.root({ urgent: true });
    const client = await c.tools(c.orchestrator);
    expect(JSON.parse(text(await call(client, 'task', { task: top.number }))).urgent).toBe(true);
    expect((JSON.parse(text(await call(client, 'tasks', {}))) as { number: number; urgent: boolean }[]).find(t => t.number === top.number)!.urgent).toBe(true);
    expect((await c.app.inject({ url: `/api/tasks/${top.id}`, ...as(c.ceoToken) })).json().task.urgent).toBe(true);
  });

  it('tells of a team\'s urgency in the company and the map', async () => {
    const c = await company();
    await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
    const inCompany = JSON.parse(text(await call(await c.tools(c.head), 'company', {}))) as { departments: { id: string; teams: { id: string; urgentOnly: boolean }[] }[] };
    expect(inCompany.departments.find(d => d.id === c.dev.id)!.teams).toEqual([{ id: c.quick.id, name: 'Quick', urgentOnly: true, turnkey: false }]);
    const org = (await c.app.inject({ url: '/api/org', ...as(c.ceoToken) })).json() as { departments: { id: string; teams: { id: string; urgentOnly: boolean }[] }[] };
    expect(org.departments.find(d => d.id === c.dev.id)!.teams[0]!.urgentOnly).toBe(true);
  });
});

describe('a team that takes only urgent work', () => {
  const teamUrl = (c: Awaited<ReturnType<typeof company>>, department = c.dev.id, team = c.quick.id) => `/api/departments/${department}/teams/${team}`;

  it('is not one unless set, also when made new', async () => {
    const c = await company();
    const made = await c.app.inject({ method: 'POST', url: `/api/departments/${c.dev.id}/teams`, payload: { name: 'New' }, ...as(c.ceoToken) });
    expect(made.json().team.urgentOnly).toBe(false);
  });

  it('is set and cleared by whoever may change the team, and keeps its name', async () => {
    const c = await company();
    const on = await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { urgentOnly: true }, ...as(c.ceoToken) });
    expect(on.statusCode).toBe(200);
    expect(on.json().team).toMatchObject({ name: 'Quick', urgentOnly: true });
    const off = await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { urgentOnly: false }, ...as(c.ceoToken) });
    expect(off.json().team).toMatchObject({ name: 'Quick', urgentOnly: false });
  });

  it('keeps it when renamed, by the route and by a change of structure', async () => {
    const c = await company();
    await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
    const renamed = await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { name: 'Faster' }, ...as(c.ceoToken) });
    expect(renamed.json().team).toMatchObject({ name: 'Faster', urgentOnly: true });
    await applyTeams(c.db, c.ceo, c.dev.id, [{ id: c.quick.id, name: 'Fastest' }]);
    expect((await c.db.select().from(teams).where(eq(teams.id, c.quick.id)))[0]).toMatchObject({ name: 'Fastest', urgentOnly: true });
  });

  it('refuses a person with only the team, an empty change and another word for yes', async () => {
    const c = await company();
    const teamed = await invitePerson(c.app, c.ceoToken, { name: 'Tia', email: 'tia@acme.com', access: { teams: [c.quick.id] } });
    const listed = await invitePerson(c.app, c.ceoToken, { name: 'Lee', email: 'lee@acme.com', access: { departments: [c.dev.id] } });
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { urgentOnly: true }, ...as(teamed) })).statusCode).toBe(403);
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: {}, ...as(c.ceoToken) })).statusCode).toBe(400);
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { urgentOnly: 'yes' }, ...as(c.ceoToken) })).statusCode).toBe(400);
    expect((await c.db.select().from(teams).where(eq(teams.id, c.quick.id)))[0]!.urgentOnly).toBe(false);
    /* A person of the department runs it, its teams with it. */
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c), payload: { urgentOnly: true }, ...as(listed) })).statusCode).toBe(200);
  });

  it('is not reached through another department or company', async () => {
    const c = await company();
    const { department, team } = await c.elsewhere();
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c, c.sales.id), payload: { urgentOnly: true }, ...as(c.ceoToken) })).statusCode).toBe(404);
    expect((await c.app.inject({ method: 'PATCH', url: teamUrl(c, department.id, team.id), payload: { urgentOnly: false }, ...as(c.ceoToken) })).statusCode).toBe(404);
    expect((await c.db.select().from(teams).where(eq(teams.id, team.id)))[0]!.urgentOnly).toBe(true);
  });
});

describe('who may hold what', () => {
  it.each([
    [false, false, true],
    [true, false, true],
    [true, true, true],
    [false, true, false],
  ])('a task urgent %s and a holder urgent only %s: %s', (urgent, urgentOnly, may) => {
    expect(mayHoldTask({ urgent }, { urgentOnly })).toBe(may);
  });

  it('follows the team an agent is in now, and that team\'s flag', async () => {
    const c = await company();
    const only = () => urgentOnlyAgents(c.db, c.companyId, [c.robin.id, c.bruno.id]);
    expect([...(await only())]).toEqual([]);
    await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
    expect([...(await only())]).toEqual([c.robin.id]);
    await c.db.update(agents).set({ teamId: c.quick.id }).where(eq(agents.id, c.bruno.id));
    expect([...(await only())].sort()).toEqual([c.robin.id, c.bruno.id].sort());
    await c.db.update(agents).set({ teamId: null }).where(eq(agents.id, c.robin.id));
    expect([...(await only())]).toEqual([c.bruno.id]);
    await c.db.update(teams).set({ urgentOnly: false }).where(eq(teams.id, c.quick.id));
    expect([...(await only())]).toEqual([]);
  });

  it('asks nothing of no agents, and stays in its company', async () => {
    const c = await company();
    const { agent } = await c.elsewhere();
    expect([...(await urgentOnlyAgents(c.db, c.companyId, []))]).toEqual([]);
    expect([...(await urgentOnlyAgents(c.db, c.companyId, [agent.id]))]).toEqual([]);
    expect([...(await urgentOnlyAgents(c.db, agent.companyId, [agent.id]))]).toEqual([agent.id]);
  });
});

describe('the SQL roles', () => {
  async function roles() {
    const sql = agentSqlOn((await createTestDb()).$client);
    return (mode: SqlMode, statement: string) => sql.run(statement, mode);
  }

  it('let both read urgency, and only the orchestrator change it, as Hornhoof itself', async () => {
    const run = await roles();
    for (const mode of ['write', 'read'] as const) {
      expect((await run(mode, 'SELECT urgent FROM tasks'))[0]!.rows).toEqual([]);
      expect((await run(mode, 'SELECT urgent_only FROM teams'))[0]!.rows).toEqual([]);
    }
    for (const write of [
      'UPDATE tasks SET urgent = true WHERE false',
      'INSERT INTO tasks (company_id, number, title, urgent) SELECT company_id, number, title, true FROM tasks WHERE false',
      'UPDATE teams SET urgent_only = true WHERE false',
      'INSERT INTO teams (company_id, department_id, name, urgent_only) SELECT company_id, department_id, name, true FROM teams WHERE false',
    ]) {
      await expect(run('read', write), write).rejects.toThrow(/permission denied|read-only/);
      await expect(run('write', write), write).resolves.toBeDefined();
    }
  });

  it('keep the orchestrator\'s other rights on tasks and teams', async () => {
    const run = await roles();
    for (const write of [
      "UPDATE tasks SET title = 'x', status = 'open' WHERE false",
      'INSERT INTO tasks (company_id, number, title) SELECT company_id, number, title FROM tasks WHERE false',
      'DELETE FROM tasks WHERE false',
      "UPDATE teams SET name = 'x' WHERE false",
      'INSERT INTO teams (company_id, department_id, name) SELECT company_id, department_id, name FROM teams WHERE false',
      'DELETE FROM teams WHERE false',
    ]) await expect(run('write', write)).resolves.toBeDefined();
  });
});

describe('the migration', () => {
  it('leaves old rows as they were, none of them urgent, and names no company', async () => {
    const directory = await mkdtemp(join(tmpdir(), 'hh-urgent-upgrade-'));
    onTestFinished(() => rm(directory, { recursive: true, force: true }));
    await cp(MIGRATIONS, directory, { recursive: true });
    const file = join(directory, 'meta/_journal.json');
    const journal = JSON.parse(await readFile(file, 'utf8')) as { entries: { tag: string }[] };
    const at = journal.entries.findIndex(entry => entry.tag.endsWith('_urgent_work'));
    expect(at).toBeGreaterThan(0);
    const target = journal.entries.slice(0, at + 1);
    journal.entries = target.slice(0, -1);
    await writeFile(file, JSON.stringify(journal));
    const client = new PGlite();
    onTestFinished(() => client.close());
    await migrate(drizzle(client), { migrationsFolder: directory });
    const ids = { company: '00000000-0000-4000-8000-000000000001', department: '00000000-0000-4000-8000-000000000002', team: '00000000-0000-4000-8000-000000000003' };
    const teamMarker = 'FixtureUrgentTeam';
    await client.exec(`
      INSERT INTO companies (id, name) VALUES ('${ids.company}', 'Retained');
      INSERT INTO departments (id, company_id, template_key, role_code, name) VALUES ('${ids.department}', '${ids.company}', 'development', 'DEV', 'Retained');
      INSERT INTO teams (id, company_id, department_id, name, about, stage, gate) VALUES ('${ids.team}', '${ids.company}', '${ids.department}', '${teamMarker}', 'kept', 2, true);
      INSERT INTO tasks (company_id, number, title, brief, body, department_id, work_kind) VALUES ('${ids.company}', 7, 'URGENT old', 'срочно', 'kept', '${ids.department}', 'bug');
    `);
    const rows = async () => ({
      tasks: (await client.query<{ row: Record<string, unknown> }>('SELECT to_jsonb(t) AS row FROM tasks t')).rows.map(({ row }) => row),
      teams: (await client.query<{ row: Record<string, unknown> }>('SELECT to_jsonb(t) AS row FROM teams t')).rows.map(({ row }) => row),
    });
    const before = await rows();
    journal.entries = target;
    await writeFile(file, JSON.stringify(journal));
    await migrate(drizzle(client), { migrationsFolder: directory });
    const after = await rows();
    expect(after.tasks).toEqual(before.tasks.map(row => ({ ...row, urgent: false })));
    expect(after.teams).toEqual(before.teams.map(row => ({ ...row, urgent_only: false })));
    const sql = await readFile(join(directory, `${target.at(-1)!.tag}.sql`), 'utf8');
    expect(sql).not.toMatch(new RegExp(`INSERT|UPDATE|${teamMarker}|[0-9a-f]{8}-[0-9a-f]{4}`, 'i'));
  });
});

describe('work for someone in a team that takes only urgent work', () => {
  type Urgent = Awaited<ReturnType<typeof company>>;
  type Refusal = { reason?: string; message: string; details?: { free?: { id: string; name: string }[] } };
  const TAKES_ONLY_URGENT = 'takes only urgent work';
  const part = (c: Urgent, title = 'Examples') => ({ title, brief: '', body: 'Write examples.', executor: c.robin.id });

  /* ready: everyone is signed in, on a machine that is on, so who is free is a real answer. */
  const only = async (ready = false) => {
    const c = await company();
    await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
    if (ready) {
      await c.db.update(subscriptions).set({ status: 'ready' }).where(eq(subscriptions.id, c.bruno.subscriptionId!));
      vi.spyOn(c.ctx.hub, 'isReady').mockReturnValue(true);
      vi.spyOn(c.ctx.hub, 'isOnline').mockReturnValue(true);
      vi.spyOn(c.ctx.hub, 'hasTerminals').mockReturnValue(true);
    }
    return c;
  };
  const toRobin = (c: Urgent) => ({ assigneeAgentId: c.robin.id });
  const fromHead = (c: Urgent) => ({ agentId: c.head.id });
  const refusal = (p: Promise<unknown>) => p.then(() => { throw new Error('It was not refused.'); }, (err: Refusal) => err);
  const made = async (c: Urgent, title: string) => (await c.db.select().from(tasks).where(eq(tasks.title, title)))[0];

  describe('is refused when it is not urgent', () => {
    it('from a head, with who is free named', async () => {
      const c = await only(true);
      const top = await c.root();
      const res = await call(await c.tools(c.head), 'create_task', { title: 'Ordinary', brief: '', body: 'x', executor: c.robin.id, parent: top.number, subtaskReason: 'other_owner' });
      expect(res.isError, text(res)).toBe(true);
      expect(text(res)).toContain('Robin');
      expect(text(res)).toContain('Quick');
      expect(text(res)).toContain(TAKES_ONLY_URGENT);
      expect(text(res)).toContain(`Bruno (${c.bruno.id})`);
      expect(await made(c, 'Ordinary')).toBeUndefined();
    });

    it('whatever its title says', async () => {
      const c = await only();
      expect(await reason(c.root({ title: 'URGENT: срочно', ...toRobin(c) }, fromHead(c)))).toBe('urgent_only_team');
    });

    it('when someone who may not says it is urgent', async () => {
      const c = await only();
      for (const actor of [{ agentId: c.bruno.id }, { agentId: c.sal.id }]) {
        expect(await reason(c.root({ urgent: true, ...toRobin(c) }, actor))).toBe('urgent_not_allowed');
      }
    });

    it('even when tracker priority is urgent without the urgent flag (#2395)', async () => {
      const c = await only();
      await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git' }).where(eq(departments.id, c.dev.id));
      const client = await c.tools(c.head);
      const created = await call(client, 'create_task', { paths: ['apps/**'], title: 'Disk pressure', brief: '', body: 'x', executor: c.robin.id, priority: 'urgent' });
      expect(created.isError, text(created)).toBe(true);
      expect(text(created)).toContain(TAKES_ONLY_URGENT);
      expect(await made(c, 'Disk pressure')).toBeUndefined();

      const plain = await call(client, 'create_task', { paths: ['apps/**'], title: 'Disk check', brief: '', body: 'x', executor: c.bruno.id });
      expect(plain.isError, text(plain)).toBeFalsy();
      const row = await made(c, 'Disk check');
      const handed = await call(client, 'update_task', { task: row!.number, executor: c.robin.id, priority: 'urgent' });
      expect(handed.isError, text(handed)).toBe(true);
      expect(text(handed)).toContain(TAKES_ONLY_URGENT);
      expect(await c.read(row!.id)).toMatchObject({ urgent: false, priority: null, assigneeAgentId: c.bruno.id, executorAgentId: c.bruno.id });
    });

    it('under a task that is not urgent, whatever is asked', async () => {
      const c = await only();
      expect(await reason(c.under((await c.root()).id, { urgent: true, ...toRobin(c) }))).toBe('urgent_only_team');
    });

    it('when a head or the orchestrator hands it on', async () => {
      const c = await only();
      const task = await c.under((await c.root()).id);
      for (const who of [c.head, c.orchestrator]) {
        const res = await call(await c.tools(who), 'update_task', { task: task.number, executor: c.robin.id });
        expect(res.isError, text(res)).toBe(true);
        expect(text(res)).toContain(TAKES_ONLY_URGENT);
      }
      expect(await c.read(task.id)).toMatchObject({ assigneeAgentId: c.bruno.id, executorAgentId: c.bruno.id });
    });

    it('as the independent part of a task, made with it or later', async () => {
      const c = await only();
      const top = await c.root();
      const first = await c.under(top.id);
      expect(await reason(c.under(top.id, { title: 'With a part', after: [first.id], independentPart: part(c) }))).toBe('urgent_only_team');
      expect(await made(c, 'With a part')).toBeUndefined();
      const later = await c.under(top.id);
      expect(await reason(updateTask(c.ctx, c.head.id, later.id, { after: [first.id], independentPart: part(c) }))).toBe('urgent_only_team');
      expect(await made(c, 'Examples')).toBeUndefined();
    });

    it('when work is given to a head in such a team', async () => {
      const c = await only();
      await c.db.update(agents).set({ teamId: c.quick.id }).where(eq(agents.id, c.head.id));
      const item = (title: string, urgent?: boolean) => ({ department: c.dev.id, title, brief: '', body: '', ...(urgent === undefined ? {} : { urgent }) });
      const client = await c.tools(c.orchestrator, true);
      const plain = await call(client, 'add_tasks', { tasks: [item('Plain')] });
      expect(plain.isError, text(plain)).toBe(true);
      expect(text(plain)).toContain(TAKES_ONLY_URGENT);
      expect(await made(c, 'Plain')).toBeUndefined();
      const urgent = await call(client, 'add_tasks', { tasks: [item('Real', true)] });
      expect(urgent.isError, text(urgent)).toBeFalsy();
      const mixed = await call(client, 'add_tasks', { tasks: [item('Real again', true), item('Plain again')] });
      expect(mixed.isError, text(mixed)).toBe(true);
      expect(await made(c, 'Plain again')).toBeUndefined();
      expect(await made(c, 'Real again')).toBeUndefined();
    });

    it('on the web route, with names only for someone who sees everyone', async () => {
      const c = await only(true);
      await c.db.update(agents).set({ teamId: c.quick.id }).where(eq(agents.id, c.head.id));
      const [vera] = await c.db.insert(agents).values({ companyId: c.companyId, kind: 'worker', name: 'Vera', roleKey: 'DEV-HEAD', departmentId: c.dev.id, model: '', subscriptionId: c.bruno.subscriptionId }).returning();
      const post = (token: string, urgent?: boolean) => c.app.inject({ method: 'POST', url: '/api/tasks', payload: { title: 'Fix', department: c.dev.id, ...(urgent === undefined ? {} : { urgent }) }, ...as(token) });
      const lee = await invitePerson(c.app, c.ceoToken, { name: 'Lee', email: 'lee@acme.com', access: { departments: [c.dev.id] } });
      const ceo = await post(c.ceoToken);
      expect(ceo.statusCode).toBe(409);
      expect(ceo.json().error).toMatchObject({ reason: 'urgent_only_team', details: { free: [{ id: vera!.id, name: 'Vera' }] } });
      expect(ceo.json().error.message).toContain('Vera');
      const theirs = await post(lee);
      expect(theirs.statusCode).toBe(409);
      expect(theirs.json().error.reason).toBe('urgent_only_team');
      expect(theirs.body).not.toContain('Vera');
      expect(theirs.body).not.toContain('Hana');
      expect(await made(c, 'Fix')).toBeUndefined();
      expect((await post(c.ceoToken, true)).statusCode).toBe(201);
    });
  });

  describe('names', () => {
    it('only those free now, of the same role and department, outside every team, who may take its product', async () => {
      const c = await only(true);
      const [shop] = await c.db.insert(departments).values({ companyId: c.companyId, name: 'Shop', roleCode: 'DEV', parentId: c.dev.id }).returning();
      const worker = async (name: string, more: Partial<typeof agents.$inferInsert> = {}) =>
        (await c.db.insert(agents).values({ companyId: c.companyId, kind: 'worker', name, roleKey: 'DEV-BE', departmentId: c.dev.id, model: '', subscriptionId: c.bruno.subscriptionId, ...more }).returning())[0]!;
      const kai = await worker('Kai');
      await worker('Rita', { roleKey: 'DEV-REV' });
      await worker('Tom', { teamId: c.quick.id });
      await worker('Olaf', { switchedOffAt: new Date() });
      await worker('Gus', { removedAt: new Date() });
      await worker('Nell', { subscriptionId: null });
      await worker('Sam', { departmentId: c.sales.id });
      const pam = await worker('Pam', { productId: shop!.id });
      for (const [name, status] of [['Bo', 'running'], ['Wes', 'queued']] as const) {
        const busy = await worker(name);
        await c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.bruno.subscriptionId!, agentId: busy.id, kind: 'conversation', prompt: 'Other work', timeoutMs: 1000, status, ...(status === 'running' ? { startedAt: new Date() } : {}) });
      }
      const free = [{ id: c.bruno.id, name: 'Bruno' }, { id: kai.id, name: 'Kai' }];
      const plain = await refusal(c.root(toRobin(c), fromHead(c)));
      expect(plain.reason).toBe('urgent_only_team');
      expect(plain.details?.free).toEqual(free);
      expect(plain.message).toContain(`Kai (${kai.id})`);
      expect(plain.message).not.toContain('Tom');
      const inShop = await refusal(c.root({ ...toRobin(c), productId: shop!.id }, fromHead(c)));
      expect(inShop.details?.free).toEqual([...free, { id: pam.id, name: 'Pam' }]);
    });

    it('nobody when nobody is free, and says so', async () => {
      const c = await only();
      const err = await refusal(c.root(toRobin(c), fromHead(c)));
      expect(err.details?.free).toEqual([]);
      expect(err.message).toContain('Nobody else in the same role is free now');
    });
  });

  describe('passes when it is urgent', () => {
    it('from the CEO straight to them', async () => {
      const c = await only();
      expect(await c.root({ urgent: true, ...toRobin(c) })).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
    });

    it('from the department head or orchestrator in create_task straight to them, taking no slot and passing urgency down', async () => {
      const c = await only();
      await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git', slotCap: 1 }).where(eq(departments.id, c.dev.id));
      await makeTurn(c.db, c.companyId, c.dev.id);
      const headTools = await c.tools(c.head);
      const created = await call(headTools, 'create_task', { paths: ['apps/**'], title: 'Hotfix disk', brief: 'Throttle.', body: 'Lower cap.', executor: c.robin.id, urgent: true });
      expect(created.isError, text(created)).toBeFalsy();
      const hotfix = await made(c, 'Hotfix disk');
      expect(hotfix).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id, executorAgentId: c.robin.id, queuedAt: null, createdByAgentId: c.head.id });
      const child = await call(headTools, 'create_task', { paths: ['apps/**'], title: 'Hotfix probe', brief: 'Probe.', body: 'Read PSI.', executor: c.robin.id, parent: hotfix!.number, subtaskReason: 'other_owner' });
      expect(child.isError, text(child)).toBeFalsy();
      expect(await made(c, 'Hotfix probe')).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });

      /* Urgent top-level work takes no developer slot, so the single ordinary slot is still open. */
      const ordinary = await call(headTools, 'add_tasks', { tasks: [{ title: 'Ordinary slot', brief: 'x', body: '' }] });
      expect(ordinary.isError, text(ordinary)).toBeFalsy();
      expect((await made(c, 'Ordinary slot'))!.queuedAt).toBeNull();

      /* The orchestrator can also create an urgent task for that department through use_tool. */
      const orchTools = await c.tools(c.orchestrator);
      const viaOrch = await call(orchTools, 'use_tool', { name: 'create_task', department: c.dev.id, arguments: { paths: ['apps/**'], title: 'Orch hotfix', brief: '', body: 'x', executor: c.robin.id, urgent: true } });
      expect(viaOrch.isError, text(viaOrch)).toBeFalsy();
      expect(await made(c, 'Orch hotfix')).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id, createdByAgentId: c.orchestrator.id });
    });

    it('in a single update_task call with urgent and executor from the department head or orchestrator, logged with who did it', async () => {
      const c = await only();
      await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git' }).where(eq(departments.id, c.dev.id));
      const headTools = await c.tools(c.head);
      await call(headTools, 'create_task', { paths: ['apps/**'], title: 'Stability', brief: '', body: 'Fix IO.', executor: c.bruno.id });
      const stability = await made(c, 'Stability');
      const handed = await call(headTools, 'update_task', { task: stability!.number, urgent: true, priority: 'urgent', executor: c.robin.id });
      expect(handed.isError, text(handed)).toBeFalsy();
      expect(await c.read(stability!.id)).toMatchObject({ urgent: true, priority: 'urgent', assigneeAgentId: c.robin.id, executorAgentId: c.robin.id });
      const headLog = await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, stability!.id)).orderBy(taskEvents.id);
      expect(headLog.filter(e => e.kind === 'updated')).toEqual(expect.arrayContaining([
        expect.objectContaining({ agentId: c.head.id, data: expect.objectContaining({ fields: expect.arrayContaining(['urgent', 'executor']), urgent: true }) }),
      ]));

      await call(headTools, 'create_task', { paths: ['apps/**'], title: 'Second stability', brief: '', body: 'Fix temp.', executor: c.bruno.id });
      const second = await made(c, 'Second stability');
      const byOrch = await call(await c.tools(c.orchestrator), 'update_task', { task: second!.number, urgent: true, executor: c.robin.id });
      expect(byOrch.isError, text(byOrch)).toBeFalsy();
      expect(await c.read(second!.id)).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id, executorAgentId: c.robin.id });
      const orchLog = await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, second!.id)).orderBy(taskEvents.id);
      expect(orchLog.at(-1)).toMatchObject({ kind: 'updated', agentId: c.orchestrator.id, data: expect.objectContaining({ fields: expect.arrayContaining(['urgent', 'executor']), urgent: true }) });
    });

    it('as a part of urgent work, at any depth, given or handed on', async () => {
      const c = await only();
      const top = await c.root({ urgent: true });
      const client = await c.tools(c.head);
      const res = await call(client, 'create_task', { title: 'Hot', brief: '', body: 'x', executor: c.robin.id, parent: top.number, subtaskReason: 'other_owner' });
      expect(res.isError, text(res)).toBeFalsy();
      const hot = await made(c, 'Hot');
      expect(hot).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
      expect(await c.under(hot!.id, { title: 'Inner', ...toRobin(c) })).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
      const other = await c.under(top.id);
      const handed = await call(client, 'update_task', { task: other.number, executor: c.robin.id });
      expect(handed.isError, text(handed)).toBeFalsy();
      expect(await c.read(other.id)).toMatchObject({ urgent: true, executorAgentId: c.robin.id });
    });

    it('as the independent part of urgent work, which is urgent too, made with it or later', async () => {
      const c = await only();
      const top = await c.root({ urgent: true });
      const first = await c.under(top.id);
      await c.under(top.id, { title: 'With a part', after: [first.id], independentPart: part(c) });
      expect(await made(c, 'Examples')).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
      const later = await c.under(top.id, { title: 'Without one yet' });
      await updateTask(c.ctx, c.head.id, later.id, { after: [first.id], independentPart: part(c, 'Later examples') });
      expect(await made(c, 'Later examples')).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
    });
  });

  describe('leaves what someone holds with them', () => {
    it('still refuses new independent work for the same existing holder after its team takes only urgent work', async () => {
      const c = await company();
      const top = await c.root();
      const prerequisite = await c.under(top.id);
      const held = await c.under(top.id, toRobin(c));
      await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
      await expect(updateTask(c.ctx, c.head.id, held.id, { after: [prerequisite.id], independentPart: { title: 'More examples', brief: 'Independent.', body: 'Write additional examples.', executor: c.robin.id } })).rejects.toMatchObject({ reason: 'urgent_only_team' });
      expect(await c.db.select().from(tasks).where(eq(tasks.parentId, held.id))).toEqual([]);
      expect(await c.read(held.id)).toMatchObject({ assigneeAgentId: c.robin.id, after: [] });
    });

    it('when their team took only urgent work after they got it', async () => {
      const c = await company();
      await makeTurn(c.db, c.companyId, c.dev.id);
      const top = await c.root();
      const held = await c.under(top.id, toRobin(c));
      const withArchitect = await c.under(top.id, { ...toRobin(c), architectAgentId: c.bruno.id });
      await c.db.update(teams).set({ urgentOnly: true }).where(eq(teams.id, c.quick.id));
      await updateTask(c.ctx, c.head.id, held.id, { body: 'Now this.' });
      await updateTask(c.ctx, c.head.id, held.id, { executor: c.robin.id });
      expect(await c.read(held.id)).toMatchObject({ body: 'Now this.', executorAgentId: c.robin.id, assigneeAgentId: c.robin.id });
      expect(routeSnapshot(await routeOf(c.db, held), c.robin.id)).toMatchObject({ stage: 'development', phase: 'active', ownerAgentId: c.robin.id });
      const planned = await report(c.ctx, c.bruno.id, withArchitect.id, { done: true, summary: 'Change the checkout and verify the changed behavior.' });
      expect(routeSnapshot(await routeOf(c.db, planned.task), c.robin.id)).toMatchObject({ stage: 'development', phase: 'active', ownerAgentId: c.robin.id });
    });

    it('and refuses to stop the work being urgent while they hold it, until it is handed on', async () => {
      const c = await only();
      const top = await c.root({ urgent: true });
      const held = await c.under(top.id, toRobin(c));
      const refused = await refusal(setUrgent(c.ctx, c.CEO, top.id, false));
      expect(refused).toMatchObject({ reason: 'urgent_only_team' });
      expect(refused.message).toContain(`Robin is in Quick, which ${TAKES_ONLY_URGENT}, and holds #${held.number} of this tree.`);
      expect(refused.message).toContain('Give that work to someone else first, then clear urgent.');
      expect((await Promise.all([top, held].map(t => c.read(t.id)))).map(t => t.urgent)).toEqual([true, true]);
      await updateTask(c.ctx, c.head.id, held.id, { executor: c.bruno.id });
      await setUrgent(c.ctx, c.CEO, top.id, false);
      expect(await c.read(held.id)).toMatchObject({ urgent: false, assigneeAgentId: c.bruno.id });
    });

    it('and refuses to stop the work being urgent while they own a stage of it still to run, closed work aside', async () => {
      const c = await only();
      const top = await c.root({ urgent: true });
      const checked = await c.under(top.id, { reviewerAgentId: c.robin.id });
      const done = await c.under(top.id, toRobin(c));
      await cancel(c.ctx, { agentId: c.head.id }, done.id, 'Not needed.');
      expect(await reason(setUrgent(c.ctx, c.CEO, top.id, false))).toBe('urgent_only_team');
      expect((await c.read(checked.id)).urgent).toBe(true);
      await cancel(c.ctx, { agentId: c.head.id }, checked.id, 'Not needed.');
      await setUrgent(c.ctx, c.CEO, top.id, false);
      expect((await Promise.all([top, checked, done].map(t => c.read(t.id)))).map(t => t.urgent)).toEqual([false, false, false]);
    });

    it('and tells a person who does not see everyone only to hand the work on first', async () => {
      const c = await only();
      const top = await c.root({ urgent: true });
      await c.under(top.id, toRobin(c));
      const lee = await invitePerson(c.app, c.ceoToken, { name: 'Lee', email: 'lee@acme.com', access: { departments: [c.dev.id] } });
      const refused = await c.app.inject({ method: 'PUT', url: `/api/tasks/${top.id}/urgent`, payload: { urgent: false }, ...as(lee) });
      expect(refused.statusCode).toBe(409);
      expect(refused.json().error.reason).toBe('urgent_only_team');
      expect(refused.body).not.toContain('Robin');
      expect(refused.json().error.message).toContain('Give that work to someone else first, then clear urgent.');
      expect((await c.read(top.id)).urgent).toBe(true);
    });

    it('and gives a team without that mark any work', async () => {
      const c = await company();
      expect(await c.under((await c.root()).id, toRobin(c))).toMatchObject({ urgent: false, assigneeAgentId: c.robin.id });
    });
  });

  describe('urgent in update_task, worker boundaries and guidance (#2397)', () => {
    it('sets and clears urgent across the task tree, sends queued work past the queue, and records who changed it', async () => {
      const c = await only();
      await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git', slotCap: 1 }).where(eq(departments.id, c.dev.id));
      await makeTurn(c.db, c.companyId, c.dev.id);
      const headTools = await c.tools(c.head);

      /* Fill the single slot, then queue two tasks. */
      await call(headTools, 'add_tasks', { tasks: [{ title: 'Busy slot', brief: 'x', body: '' }] });
      await call(headTools, 'add_tasks', { tasks: [{ title: 'Queued one', brief: 'x', body: '' }, { title: 'Queued two', brief: 'x', body: '' }] });
      const q1 = await made(c, 'Queued one');
      const q2 = await made(c, 'Queued two');
      expect(q1!.queuedAt).toBeInstanceOf(Date);
      expect(q2!.queuedAt).toBeInstanceOf(Date);

      /* Making a queued task urgent via update_task (alone or with tracker priority) moves it past the queue to its head. */
      const jumped1 = await call(headTools, 'update_task', { task: q1!.number, urgent: true });
      expect(jumped1.isError, text(jumped1)).toBeFalsy();
      expect(await c.read(q1!.id)).toMatchObject({ urgent: true, queuedAt: null, assigneeAgentId: c.head.id });
      const jumped2 = await call(headTools, 'update_task', { task: q2!.number, urgent: true, priority: 'urgent' });
      expect(jumped2.isError, text(jumped2)).toBeFalsy();
      expect(await c.read(q2!.id)).toMatchObject({ urgent: true, priority: 'urgent', queuedAt: null, assigneeAgentId: c.head.id });

      /* Tree propagation both ways and log provenance when setting and clearing urgent via update_task. */
      const top = await c.root();
      const child = await c.under(top.id);
      const inner = await c.under(child.id, { title: 'Deep child' });
      expect((await call(headTools, 'update_task', { task: top.number, urgent: true })).isError).toBeFalsy();
      expect(await Promise.all([top, child, inner].map(async t => (await c.read(t.id)).urgent))).toEqual([true, true, true]);
      const heldByRobin = await c.under(top.id, { title: 'Robin child', ...toRobin(c) });
      expect(heldByRobin.urgent).toBe(true);

      /* Clearing urgent on a child task is refused. On the root it is refused while a member of an urgent-only team holds
         work of the tree, and once that work is handed on it clears the whole tree, keeping current holders. */
      const childRefused = await call(headTools, 'update_task', { task: child.number, urgent: false });
      expect(childRefused.isError, text(childRefused)).toBe(true);
      expect(text(childRefused)).toContain('top of its tree');
      const heldRefused = await call(headTools, 'update_task', { task: top.number, urgent: false, body: 'Calm now.' });
      expect(heldRefused.isError, text(heldRefused)).toBe(true);
      expect(text(heldRefused)).toContain(`Robin is in Quick, which ${TAKES_ONLY_URGENT}, and holds #${heldByRobin.number} of this tree.`);
      expect(text(heldRefused)).toContain('Give that work to someone else first, then clear urgent.');
      expect(await Promise.all([top, child, inner, heldByRobin].map(async t => (await c.read(t.id)).urgent))).toEqual([true, true, true, true]);
      expect((await c.read(top.id)).body).not.toBe('Calm now.');
      const handedOn = await call(headTools, 'update_task', { task: heldByRobin.number, executor: c.bruno.id });
      expect(handedOn.isError, text(handedOn)).toBeFalsy();
      expect((await call(headTools, 'update_task', { task: top.number, urgent: false })).isError).toBeFalsy();
      expect(await Promise.all([top, child, inner, heldByRobin].map(async t => (await c.read(t.id)).urgent))).toEqual([false, false, false, false]);
      expect((await c.read(heldByRobin.id)).assigneeAgentId).toBe(c.bruno.id);

      const events = await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, top.id)).orderBy(taskEvents.id);
      expect(events.filter(e => e.kind === 'updated').map(e => ({ agentId: e.agentId, urgent: e.data.urgent }))).toEqual([
        { agentId: c.head.id, urgent: true },
        { agentId: c.head.id, urgent: false },
      ]);

      /* Clearing urgent while simultaneously assigning a new urgent-only executor is refused. */
      const urgentCode = await c.root({ urgent: true, assigneeAgentId: c.bruno.id, executor: true, resultKind: 'code', paths: ['apps/**'] });
      const clearToRobin = await call(headTools, 'update_task', { task: urgentCode.number, urgent: false, executor: c.robin.id });
      expect(clearToRobin.isError, text(clearToRobin)).toBe(true);
      expect(text(clearToRobin)).toContain(TAKES_ONLY_URGENT);
      expect(await c.read(urgentCode.id)).toMatchObject({ urgent: true, assigneeAgentId: c.bruno.id });
    });

    it('writes the move past the queue in the name of whoever made the work urgent', async () => {
      const c = await only();
      await c.db.update(departments).set({ repoUrl: 'https://github.com/acme/shop.git', slotCap: 1 }).where(eq(departments.id, c.dev.id));
      await makeTurn(c.db, c.companyId, c.dev.id);
      const headTools = await c.tools(c.head);
      await call(headTools, 'add_tasks', { tasks: [{ title: 'Busy slot', brief: 'x', body: '' }] });
      await call(headTools, 'add_tasks', { tasks: [{ title: 'Queued one', brief: 'x', body: '' }, { title: 'Queued two', brief: 'x', body: '' }] });
      const q1 = (await made(c, 'Queued one'))!;
      const q2 = (await made(c, 'Queued two'))!;
      expect([q1.createdByAgentId, q2.createdByAgentId]).toEqual([c.head.id, c.head.id]);
      const byOrchestrator = await call(await c.tools(c.orchestrator), 'update_task', { task: q1.number, urgent: true, body: 'Now.' });
      expect(byOrchestrator.isError, text(byOrchestrator)).toBeFalsy();
      await setUrgent(c.ctx, c.CEO, q2.id, true);
      const jumps = async (id: string) =>
        (await c.db.select().from(taskEvents).where(and(eq(taskEvents.taskId, id), eq(taskEvents.kind, 'assigned'))))
          .filter(e => e.text === 'It is urgent, so it goes past the queue.')
          .map(e => ({ agentId: e.agentId, personId: e.personId }));
      expect(await jumps(q1.id)).toEqual([{ agentId: c.orchestrator.id, personId: null }]);
      expect(await jumps(q2.id)).toEqual([{ agentId: null, personId: c.ceo.id }]);
    });

    it('refuses workers and heads of other departments from setting or clearing urgent', async () => {
      const c = await only();
      const top = await c.root();
      const urgentTop = await c.root({ urgent: true });
      const workerTools = await c.tools(c.bruno);
      const salTools = await c.tools(c.sal);
      const workerNames = (await workerTools.listTools()).tools.map(t => t.name);
      expect(workerNames).not.toContain('create_task');
      expect(workerNames).not.toContain('update_task');
      expect((await call(workerTools, 'create_task', { title: 'Sneak', brief: '', body: 'x', executor: c.robin.id, urgent: true })).isError).toBe(true);
      expect((await call(workerTools, 'update_task', { task: top.number, urgent: true })).isError).toBe(true);
      expect((await call(workerTools, 'update_task', { task: urgentTop.number, urgent: false })).isError).toBe(true);
      expect((await call(salTools, 'create_task', { title: 'Cross', brief: '', body: 'x', executor: c.robin.id, urgent: true })).isError).toBe(true);
      expect((await call(salTools, 'update_task', { task: top.number, urgent: true })).isError).toBe(true);
      expect((await call(salTools, 'update_task', { task: urgentTop.number, urgent: false })).isError).toBe(true);
      for (const who of [c.bruno.id, c.sal.id]) {
        expect(await reason(updateTask(c.ctx, who, top.id, { urgent: true }))).toBe('urgent_not_allowed');
        expect(await reason(updateTask(c.ctx, who, top.id, { urgent: true, executor: c.robin.id }))).toBe('urgent_not_allowed');
        expect(await reason(updateTask(c.ctx, who, urgentTop.id, { urgent: false }))).toBe('urgent_not_allowed');
        expect(await reason(updateTask(c.ctx, who, urgentTop.id, { urgent: false, body: 'Calm.' }))).toBe('urgent_not_allowed');
      }
      await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, c.head.id));
      expect(await reason(updateTask(c.ctx, c.head.id, top.id, { urgent: true }))).toBe('urgent_not_allowed');
      expect(await reason(setUrgent(c.ctx, { agentId: c.head.id }, urgentTop.id, false))).toBe('urgent_not_allowed');
      expect((await c.read(top.id)).urgent).toBe(false);
      expect((await c.read(urgentTop.id)).urgent).toBe(true);
    });

    it('wakes a new urgent-only executor assigned with urgent, and wakes nobody when only urgent and tracker priority change', async () => {
      const c = await only();
      const silent = await c.root({ assigneeAgentId: c.bruno.id, executor: true, resultKind: 'code', paths: ['apps/**'] });
      const silentMoved = await updateTask(c.ctx, c.head.id, silent.id, { urgent: true }, { priority: 'urgent' });
      expect(silentMoved.task).toMatchObject({ urgent: true, priority: 'urgent', assigneeAgentId: c.bruno.id });
      expect(silentMoved.wakes).toEqual([]);

      const handed = await c.root({ assigneeAgentId: c.bruno.id, executor: true, resultKind: 'code', paths: ['apps/**'] });
      const handedMoved = await updateTask(c.ctx, c.head.id, handed.id, { urgent: true, executor: c.robin.id });
      expect(handedMoved.task).toMatchObject({ urgent: true, assigneeAgentId: c.robin.id });
      expect(handedMoved.wakes).toMatchObject([{ agentId: c.robin.id, taskId: handed.id, why: 'assigned' }]);
    });

    it('documents urgent in create_task, update_task and hh-lead-tasks', async () => {
      const c = await company();
      const listed = (await (await c.tools(c.head)).listTools()).tools;
      for (const name of ['create_task', 'update_task', 'add_tasks'] as const) {
        const tool = listed.find(t => t.name === name)!;
        expect(tool, name).toBeDefined();
        const props = (tool.inputSchema as { properties?: Record<string, { type?: string; description?: string; items?: { properties?: Record<string, { type?: string; description?: string }> } }> }).properties ?? {};
        const urgentProp = name === 'add_tasks' ? props.tasks?.items?.properties?.urgent : props.urgent;
        expect(urgentProp, `${name} inputSchema.urgent`).toMatchObject({ type: 'boolean', description: expect.stringMatching(/urgent/i) });
        if (name !== 'add_tasks') expect(tool.description, `${name} description`).toMatch(/\burgent\b/);
      }
      const leadSkill = c.ctx.templates.skills.get('hh-lead-tasks')!.body;
      expect(leadSkill).toMatch(/create_task[\s\S]*update_task[\s\S]*urgent|urgent[\s\S]*create_task[\s\S]*update_task/);
    });
  });
});
