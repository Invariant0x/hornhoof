import { and, asc, eq, inArray, isNotNull, isNull, notInArray, or } from 'drizzle-orm';
import { accessOf } from '../../auth/access.js';
import { actorOf, employeeChangedBy } from '../../auth/session.js';
import { agentChanges, agentFallbacks, agents, departments, people, subscriptions, tasks } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { deptName } from '../departments/templates.js';
import { note } from '../tasks/events.js';
import { CLOSED, type Tx } from '../tasks/state.js';
import type { SplitPart } from '../tools/structure.js';
import { nextRevision } from '../tracker/revision.js';
import { DEFAULT_MANAGER, hireDivisionManager, liveDivision, newDepartment, newDivision, type Building, type Dept, type Division } from './build.js';

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
type Agent = typeof agents.$inferSelect;

/* The named employees, as a split may take them: live employees of the department itself, not its head, who stays with
   it, nor one of its products', which stay with it, none of them holding open work that stays with it, and each on a plan
   that may serve a new part. */
async function checkSplitAgents(db: Pick<Tx, 'select'>, dept: Dept, ids: string[]): Promise<string | null> {
  if (new Set(ids).size !== ids.length) return 'An employee is named for two parts; each goes to one.';
  if (!ids.length) return null;
  const found = await db.select().from(agents).where(and(inArray(agents.id, ids), eq(agents.companyId, dept.companyId), isNull(agents.removedAt)));
  const missing = ids.find(id => !found.some(a => a.id === id && a.departmentId === dept.id));
  if (missing) return `${missing} is no employee of ${deptName(dept)}. Call company to see the current ids.`;
  const head = found.find(a => a.kind === 'head');
  if (head) return `${head.name} is the head of ${deptName(dept)} and stays with it. Name the head of a new part by hiring one there.`;
  const onProduct = found.find(a => a.productId);
  if (onProduct) return `${onProduct.name} serves a product of ${deptName(dept)}, which stays with it.`;
  return (await workThatStays(db, dept, found)) ?? planProblem(db, dept, found);
}

/* Open work of the named employees that stays with the department: on a product, in its turn, which a new part has none of
   to take it into, or at a stage of its division's pipeline, which is the department's. Moving it would drop it from there. */
async function workThatStays(db: Pick<Tx, 'select'>, dept: Dept, found: readonly Agent[]): Promise<string | null> {
  const [held] = await db.select({ number: tasks.number, assigneeAgentId: tasks.assigneeAgentId, productId: tasks.productId, turnId: tasks.turnId }).from(tasks)
    .where(and(eq(tasks.companyId, dept.companyId), eq(tasks.departmentId, dept.id), inArray(tasks.assigneeAgentId, found.map(a => a.id)), notInArray(tasks.status, [...CLOSED]),
      or(isNotNull(tasks.productId), isNotNull(tasks.turnId), isNotNull(tasks.divisionStageId))))
    .orderBy(asc(tasks.number)).limit(1);
  if (!held) return null;
  const where = held.productId ? 'on a product of' : held.turnId ? 'in the turn of' : 'at a stage of the division pipeline of';
  return `#${held.number} of ${found.find(a => a.id === held.assigneeAgentId)!.name} is ${where} ${deptName(dept)}, which stays with it. Finish it or hand it on first.`;
}

/* A part is a new department, which only a plan for the whole company serves: an API key for any place, or a personal plan
   of someone who reaches the whole company. An employee on a plan for this department alone would work on it elsewhere, and
   so would one on a fallback whose own plan, which Hornhoof puts it back on once that plan has room, is such a plan. */
async function planProblem(db: Pick<Tx, 'select'>, dept: Dept, found: readonly Agent[]): Promise<string | null> {
  const planned = found.filter(a => a.subscriptionId);
  if (!planned.length) return null;
  /* A fallback counts while the employee is still on it, as fallbackOf reads it. */
  const homes = await db.select({ agentId: agentFallbacks.agentId, on: agentFallbacks.subscriptionId, plan: agentFallbacks.homeSubscriptionId }).from(agentFallbacks)
    .where(inArray(agentFallbacks.agentId, planned.map(a => a.id)));
  const homeOf = (agent: Agent) => homes.find(h => h.agentId === agent.id && h.on === agent.subscriptionId)?.plan;
  const serves = await wholeCompanyPlans(db, [...planned.map(a => a.subscriptionId!), ...homes.map(h => h.plan)]);
  const there = deptName(dept);
  for (const agent of planned) {
    if (!serves.has(agent.subscriptionId!)) return `${agent.name} works on a plan that does not serve a new part of ${there}. Give ${agent.name} a plan for the whole company first, or leave ${agent.name} with ${there}.`;
    const home = homeOf(agent);
    if (home && !serves.has(home)) return `${agent.name} is on a fallback and goes back to its own plan, which does not serve a new part of ${there}. Give ${agent.name} a plan for the whole company first, or leave ${agent.name} with ${there}.`;
  }
  return null;
}

/* Of these plans, those that serve the whole company. */
async function wholeCompanyPlans(db: Pick<Tx, 'select'>, ids: readonly string[]): Promise<Set<string>> {
  const plans = await db.select({ id: subscriptions.id, kind: subscriptions.kind, targetKind: subscriptions.targetKind, owner: { id: people.id, scopeKind: people.scopeKind } })
    .from(subscriptions).innerJoin(people, eq(people.id, subscriptions.ownerPersonId)).where(inArray(subscriptions.id, [...new Set(ids)]));
  const wide = new Set<string>();
  for (const plan of plans) if (plan.kind === 'personal' ? (await accessOf(db, plan.owner)).whole : plan.targetKind === 'any') wide.add(plan.id);
  return wide;
}

/* What is wrong with a split against the company as it is, for the agent to fix, or null. */
export async function checkSplit(db: Pick<Tx, 'select'>, companyId: string, item: SplitPart): Promise<string | null> {
  const [dept] = await db.select().from(departments).where(and(eq(departments.id, item.split), eq(departments.companyId, companyId), isNull(departments.parentId)));
  if (!dept) return `There is no department with id ${item.split}. Call company to see the current ids.`;
  if (dept.templateKey === 'operations') return 'Operations stays one department.';
  const names = [item.name ?? deptName(dept), ...item.into.map(part => part.name)];
  const twice = names.find((name, i) => names.findIndex(other => same(other, name)) !== i);
  if (twice) return `${twice} is the name of two parts; give each its own.`;
  const untemplated = item.into.find(part => !part.template && !dept.templateKey);
  if (untemplated) return `${untemplated.name} needs a template, as ${deptName(dept)} was made from none.`;
  return checkSplitAgents(db, dept, item.into.flatMap(part => part.agents));
}

/* Employees go from the department to a part with their open work there, off the department's pipelines, which stay with
   it, and each move is in the employee's history and the task's log. Work in its turn or at a stage of its division's
   pipeline was refused before, as a new part has neither to take it into. */
async function moveEmployees(b: Building, from: Dept, to: Dept, ids: string[]): Promise<void> {
  if (!ids.length) return;
  const { tx, me } = b;
  const moving = await tx.select({ id: agents.id, teamId: agents.teamId }).from(agents).where(inArray(agents.id, ids));
  await tx.update(agents).set({ departmentId: to.id, teamId: null }).where(inArray(agents.id, ids));
  await tx.insert(agentChanges).values(moving.map(a => ({ companyId: me.companyId, agentId: a.id, ...employeeChangedBy(me), field: 'department' as const, before: { department: from.id, team: a.teamId }, after: { department: to.id, team: null } })));
  const open = and(eq(tasks.companyId, me.companyId), eq(tasks.departmentId, from.id), inArray(tasks.assigneeAgentId, ids), notInArray(tasks.status, [...CLOSED]));
  const moved = await tx.update(tasks).set({ departmentId: to.id, pipelineId: null, pipelineStageId: null, trackerRevision: nextRevision(), updatedAt: new Date() }).where(open).returning();
  for (const t of moved) await note(tx, t, { kind: 'updated', actor: actorOf(me), text: `${deptName(from)} was split, and its holder went to ${deptName(to)} with it.`, data: { department: { from: from.id, to: to.id } } });
}

/* A department split by function, as the click applies it, checked again in its transaction. It becomes a division of its
   parts, or its parts join the division it is in; it stays one of them, with its id, turn, history and notebook. */
export async function splitDepartment(b: Building, item: SplitPart): Promise<void> {
  const problem = await checkSplit(b.tx, b.me.companyId, item);
  if (problem) throw new ApiError(400, 'validation', problem, 'structure_invalid');
  const [dept] = await b.tx.select().from(departments).where(eq(departments.id, item.split)).for('update');
  const { division, made } = await divisionOfSplit(b, dept!, item);
  const [stays] = await b.tx.update(departments).set({ divisionId: division.id, ...(item.name ? { name: item.name } : {}) }).where(eq(departments.id, dept!.id)).returning();
  const parts = [deptName(stays!), ...(await makeParts(b, stays!, division, item.into))];
  b.divisions.push({ id: division.id, name: division.name, made, departments: parts });
}

/* The division a split makes its parts in: the one the department is in, or a new one named after it, with a project
   manager when staffed. */
async function divisionOfSplit(b: Building, dept: Dept, item: SplitPart): Promise<{ division: Division; made: boolean }> {
  const there = dept.divisionId ? await liveDivision(b.tx, b.me.companyId, dept.divisionId) : undefined;
  if (there) return { division: there, made: false };
  const division = await newDivision(b, { name: deptName(dept), about: item.note || dept.about, templateKey: null });
  if (item.staff) await hireDivisionManager(b, division, DEFAULT_MANAGER);
  return { division, made: true };
}

/* Each part a department of its own in the division, of the department's template unless it names another, with the
   employees named for it. */
async function makeParts(b: Building, stays: Dept, division: Division, into: SplitPart['into']): Promise<string[]> {
  const names: string[] = [];
  for (const part of into) {
    const made = await newDepartment(b, { template: part.template ?? stays.templateKey!, name: part.name, note: '', divisionId: division.id });
    await moveEmployees(b, stays, made, part.agents);
    names.push(deptName(made));
  }
  return names;
}
