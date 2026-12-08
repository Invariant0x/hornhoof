import { and, asc, eq, inArray, isNotNull, isNull, notInArray, sql } from 'drizzle-orm';
import { actorOf, employeeChangedBy } from '../../auth/session.js';
import { agentChanges, agents, departments, tasks } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { deptName } from '../departments/templates.js';
import { note } from '../tasks/events.js';
import { CLOSED, type Tx } from '../tasks/state.js';
import { ensureOpenTurn } from '../tasks/turn-department.js';
import type { SplitPart } from '../tools/structure.js';
import { nextRevision } from '../tracker/revision.js';
import { DEFAULT_MANAGER, hireDivisionManager, liveDivision, newDepartment, newDivision, type Building, type Dept, type Division } from './build.js';

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/* The named employees, as a split may take them: live employees of the department itself, not its head, who stays with
   it, nor one of its products', which stay with it, and none of them holding open work on a product. */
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
  const [held] = await db.select({ number: tasks.number, assigneeAgentId: tasks.assigneeAgentId }).from(tasks)
    .where(and(eq(tasks.companyId, dept.companyId), eq(tasks.departmentId, dept.id), inArray(tasks.assigneeAgentId, ids), isNotNull(tasks.productId), notInArray(tasks.status, [...CLOSED])))
    .orderBy(asc(tasks.number)).limit(1);
  if (held) return `#${held.number} of ${found.find(a => a.id === held.assigneeAgentId)!.name} is on a product of ${deptName(dept)}, which stays with it. Finish it or hand it on first.`;
  return null;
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

/* Employees go from the department to a part with their open work there: their tasks go into the part's open turn, or into
   none while the part keeps no repository to release, off the department's pipelines, which stay with it, and each move is
   in the employee's history and the task's log. */
async function moveEmployees(b: Building, from: Dept, to: Dept, ids: string[]): Promise<void> {
  if (!ids.length) return;
  const { tx, me } = b;
  const turnId = (await ensureOpenTurn(tx, me.companyId, to.id))?.id ?? null;
  const moving = await tx.select({ id: agents.id, teamId: agents.teamId }).from(agents).where(inArray(agents.id, ids));
  await tx.update(agents).set({ departmentId: to.id, teamId: null }).where(inArray(agents.id, ids));
  await tx.insert(agentChanges).values(moving.map(a => ({ companyId: me.companyId, agentId: a.id, ...employeeChangedBy(me), field: 'department' as const, before: { department: from.id, team: a.teamId }, after: { department: to.id, team: null } })));
  const open = and(eq(tasks.companyId, me.companyId), eq(tasks.departmentId, from.id), inArray(tasks.assigneeAgentId, ids), notInArray(tasks.status, [...CLOSED]));
  /* A task in the department's turn goes into the part's, or into none where the part keeps no repository to release. */
  const turn = sql`case when ${tasks.turnId} is null then null else ${turnId}::uuid end`;
  const moved = await tx.update(tasks).set({ departmentId: to.id, turnId: turn, pipelineId: null, pipelineStageId: null, divisionStageId: null, trackerRevision: nextRevision(), updatedAt: new Date() }).where(open).returning();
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
