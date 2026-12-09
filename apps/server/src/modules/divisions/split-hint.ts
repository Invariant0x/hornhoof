import { and, eq, inArray, isNull, notInArray } from 'drizzle-orm';
import type { Db } from '../../db/client.js';
import { agents, departments, pipelines, pipelineStages, tasks } from '../../db/schema.js';
import { CLOSED } from '../tasks/state.js';
import { deptName } from '../departments/templates.js';

/* When a department in no division has outgrown one head (#2470): more employees than one head leads well, or pipelines
   at work whose stages no role shares, each a function of its own. A pipeline counts while open work is on it: a template
   may bring pipelines of its own functions that the department does not run yet. The orchestrator reads it in company and
   may propose a split by function as a structure card; nothing changes by itself. */
export const SPLIT_AT = 10;

export type SplitHint = {
  department: string;
  name: string;
  employees: number;
  /* The department's pipelines at work grouped by the roles that hold their stages: two groups or more are two functions. */
  functions: string[][];
  why: string;
};

/* Pipelines that share a role are one function; the rest are functions of their own. */
function functionsOf(stages: readonly { pipeline: string; role: string }[]): string[][] {
  const groups: { pipelines: Set<string>; roles: Set<string> }[] = [];
  for (const name of new Set(stages.map(s => s.pipeline))) {
    const roles = new Set(stages.filter(s => s.pipeline === name).map(s => s.role));
    const joined = groups.filter(g => [...roles].some(role => g.roles.has(role)));
    const group = { pipelines: new Set([name, ...joined.flatMap(g => [...g.pipelines])]), roles: new Set([...roles, ...joined.flatMap(g => [...g.roles])]) };
    for (const g of joined) groups.splice(groups.indexOf(g), 1);
    groups.push(group);
  }
  return groups.map(g => [...g.pipelines]);
}

export async function splitHints(db: Pick<Db, 'select'>, companyId: string): Promise<SplitHint[]> {
  const alone = await db.select().from(departments).where(and(eq(departments.companyId, companyId), isNull(departments.parentId), isNull(departments.divisionId)));
  if (!alone.length) return [];
  const ids = alone.map(d => d.id);
  const staff = await db.select({ departmentId: agents.departmentId }).from(agents).where(and(inArray(agents.departmentId, ids), isNull(agents.removedAt)));
  const atWork = db.select({ id: tasks.pipelineId }).from(tasks).where(and(eq(tasks.companyId, companyId), inArray(tasks.departmentId, ids), notInArray(tasks.status, [...CLOSED])));
  const stages = await db
    .select({ departmentId: pipelines.departmentId, pipeline: pipelines.name, role: pipelineStages.ownerRole })
    .from(pipelineStages)
    .innerJoin(pipelines, eq(pipelines.id, pipelineStages.pipelineId))
    .where(and(inArray(pipelines.departmentId, ids), isNull(pipelines.archivedAt), inArray(pipelines.id, atWork)));
  const hints: SplitHint[] = [];
  for (const dept of alone) {
    const employees = staff.filter(a => a.departmentId === dept.id).length;
    const functions = functionsOf(stages.flatMap(s => (s.departmentId === dept.id && s.role ? [{ pipeline: s.pipeline, role: s.role }] : [])));
    const big = employees > SPLIT_AT;
    if (!big && functions.length < 2) continue;
    const why = [
      ...(big ? [`${employees} employees, more than ${SPLIT_AT} for one head`] : []),
      ...(functions.length > 1 ? [`${functions.length} pipelines that share no role: ${functions.map(f => f.join(', ')).join('; ')}`] : []),
    ].join(', and ');
    hints.push({ department: dept.id, name: deptName(dept), employees, functions, why: `${deptName(dept)} has ${why}. A split by function may serve it: propose one with propose_structure.` });
  }
  return hints;
}
