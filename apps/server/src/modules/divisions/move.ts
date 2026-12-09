import { and, asc, eq, inArray, isNull, notInArray, or, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { actorOf, employeeChangedBy } from '../../auth/session.js';
import { agents, departments, divisionLinks, divisionPipelines, divisions, divisionStages, jobs, tasks } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { ApiError } from '../../errors.js';
import { leaveCompany } from '../agents/routes.js';
import { deptName } from '../departments/templates.js';
import { note } from '../tasks/events.js';
import { leaveWork } from '../tasks/engine.js';
import { keepWakes } from '../tasks/outbox.js';
import { wakeAll } from '../tasks/wake.js';
import { stopSteps } from '../tools/outside.js';
import { CLOSED, type Tx, type Wake } from '../tasks/state.js';
import { notStep } from '../tools/steps.js';
import type { MovePart, StructureItem } from '../tools/structure.js';
import { lockCompany } from '../tasks/releases.js';
import { DEFAULT_MANAGER, hireDivisionManager, liveDivision, managerOf, newDivision, type Building, type Dept, type Division, type Left } from './build.js';

/* A place a move names: a department of the company, not a product, or one of its divisions. */
type Place = { kind: 'department'; dept: Dept } | { kind: 'division'; division: Division };

async function placeOf(db: Pick<Tx, 'select'>, companyId: string, id: string): Promise<Place | undefined> {
  const [dept] = await db.select().from(departments).where(and(eq(departments.id, id), eq(departments.companyId, companyId), isNull(departments.parentId)));
  if (dept) return { kind: 'department', dept };
  const division = await liveDivision(db, companyId, id);
  return division ? { kind: 'division', division } : undefined;
}

const nameOf = (place: Place): string => (place.kind === 'department' ? deptName(place.dept) : place.division.name);

/* A department leaves the stages it held in a division's pipelines, and the tasks that carried them keep their department
   without them: a stage is of a department of that division, and a department has none outside it (#2470). Its open stage
   work was refused before, so only finished tasks lose their stage. The pipeline stays whole: each stage that led to one of
   them leads on to where it led (#2484). */
export async function dropStagesOf(tx: Tx, companyId: string, departmentId: string): Promise<void> {
  const stages = (await tx.select(idOnly(divisionStages)).from(divisionStages).where(and(eq(divisionStages.companyId, companyId), eq(divisionStages.departmentId, departmentId)))).map(s => s.id);
  if (!stages.length) return;
  const nexts = await tx.select().from(divisionLinks).where(and(eq(divisionLinks.companyId, companyId), eq(divisionLinks.kind, 'next'), or(inArray(divisionLinks.fromStageId, stages), inArray(divisionLinks.toStageId, stages))));
  const bridges = bridgesOver(nexts, new Set(stages));
  await tx.update(tasks).set({ divisionStageId: null }).where(and(eq(tasks.companyId, companyId), inArray(tasks.divisionStageId, stages)));
  await tx.delete(divisionStages).where(inArray(divisionStages.id, stages));
  if (bridges.length) await tx.insert(divisionLinks).values(bridges.map(l => ({ companyId, ...l, kind: 'next' as const }))).onConflictDoNothing();
}

type Link = Pick<typeof divisionLinks.$inferSelect, 'pipelineId' | 'fromStageId' | 'toStageId'>;

/* The hand-offs that lead past the stages that go: from each stage that stays and led into them, to each stage that stays
   they led on to, through any run of them. */
function bridgesOver(nexts: readonly Link[], gone: ReadonlySet<string>): Link[] {
  const out: Link[] = [];
  for (const into of nexts.filter(l => !gone.has(l.fromStageId))) {
    const seen = new Set<string>();
    const reach = (id: string): void => {
      if (seen.has(id)) return;
      seen.add(id);
      for (const on of nexts.filter(l => l.fromStageId === id)) {
        if (gone.has(on.toStageId)) reach(on.toStageId);
        else if (on.toStageId !== into.fromStageId) out.push({ pipelineId: into.pipelineId, fromStageId: into.fromStageId, toStageId: on.toStageId });
      }
    };
    reach(into.toStageId);
  }
  return out;
}

/* What is wrong with a move against the company as it is, for the agent to fix, or null. */
export async function checkMove(db: Pick<Tx, 'select'>, companyId: string, item: MovePart): Promise<string | null> {
  if (item.move === item.into) return 'A department or a division cannot move into itself.';
  const from = await placeOf(db, companyId, item.move);
  if (!from) return `There is no department or division with id ${item.move}. Call company to see the current ids.`;
  const to = await placeOf(db, companyId, item.into);
  if (!to) return `There is no department or division with id ${item.into}. Call company to see the current ids.`;
  if (from.kind === 'division') {
    if (to.kind === 'department') return `${from.division.name} is a division: it moves into another division, not into a department.`;
    return mergeProblem(db, from.division, to.division);
  }
  const into = to.kind === 'division' ? to.division.id : to.dept.divisionId;
  if (into && from.dept.divisionId === into) return `${deptName(from.dept)} is in ${nameOf(to)}'s division already.`;
  return stageWorkOf(db, from.dept);
}

/* Open work at the department's stages of its division's pipelines, which would lose its stage as the department leaves. */
async function stageWorkOf(db: Pick<Tx, 'select'>, dept: Dept): Promise<string | null> {
  if (!dept.divisionId) return null;
  const [held] = await db.select({ number: tasks.number, stage: divisionStages.name }).from(tasks)
    .innerJoin(divisionStages, eq(divisionStages.id, tasks.divisionStageId))
    .where(and(eq(tasks.companyId, dept.companyId), eq(divisionStages.departmentId, dept.id), notInArray(tasks.status, [...CLOSED])))
    .orderBy(asc(tasks.number)).limit(1);
  return held ? `#${held.number} is at the stage ${held.stage} of ${deptName(dept)} in its division's pipeline. Finish it or send it on first, then move ${deptName(dept)}.` : null;
}

/* Two divisions keep one project manager: the one moving leaves when the other has one, so it must not be at work. */
async function mergeProblem(db: Pick<Tx, 'select'>, from: Division, to: Division): Promise<string | null> {
  const [leaving] = await db.select().from(agents).where(and(eq(agents.divisionId, from.id), eq(agents.kind, 'manager'), isNull(agents.removedAt)));
  const [staying] = await db.select(idOnly(agents)).from(agents).where(and(eq(agents.divisionId, to.id), eq(agents.kind, 'manager'), isNull(agents.removedAt)));
  if (!leaving || !staying) return null;
  const [running] = await db.select(idOnly(jobs)).from(jobs).where(and(eq(jobs.agentId, leaving.id), eq(jobs.status, 'running'), notStep)).limit(1);
  return running ? `${leaving.name}, the project manager of ${from.name}, is working. Stop it first, then move ${from.name}.` : null;
}

/* A department joins a division: one link changes, and its stages in the division it leaves go. Its tasks, people, turns,
   events and notebook stay where they are, as they are its own. */
async function joinDivision(b: Building, dept: Dept, division: Division): Promise<void> {
  if (dept.divisionId) await dropStagesOf(b.tx, b.me.companyId, dept.id);
  await b.tx.update(departments).set({ divisionId: division.id }).where(eq(departments.id, dept.id));
  b.divisions.push({ id: division.id, name: division.name, made: false, departments: [deptName(dept)] });
}

/* A division goes into another: its departments, pipelines and tasks go there, and so does its project manager when the
   other has none; otherwise its open tasks go to the other's manager and it leaves with its history. It is gone then, its
   history kept. */
async function mergeDivision(b: Building, from: Division, to: Division): Promise<void> {
  const { tx, me } = b;
  const moved = await tx.update(departments).set({ divisionId: to.id }).where(eq(departments.divisionId, from.id)).returning();
  const [hasDefault] = await tx.select(idOnly(divisionPipelines)).from(divisionPipelines).where(and(eq(divisionPipelines.divisionId, to.id), eq(divisionPipelines.isDefault, true), isNull(divisionPipelines.archivedAt)));
  if (hasDefault) await tx.update(divisionPipelines).set({ isDefault: false }).where(eq(divisionPipelines.divisionId, from.id));
  await tx.update(divisionPipelines).set({ divisionId: to.id }).where(eq(divisionPipelines.divisionId, from.id));
  await tx.update(tasks).set({ divisionId: to.id }).where(and(eq(tasks.companyId, me.companyId), eq(tasks.divisionId, from.id)));
  const leaving = await managerOf(tx, from.id);
  const staying = await managerOf(tx, to.id);
  if (leaving && !staying) await tx.update(agents).set({ divisionId: to.id }).where(eq(agents.id, leaving.id));
  if (leaving && staying) {
    const handed = await tx
      .update(tasks)
      .set({ assigneeAgentId: staying.id, version: sql`${tasks.version} + 1`, updatedAt: new Date() })
      .where(and(eq(tasks.companyId, me.companyId), eq(tasks.assigneeAgentId, leaving.id), notInArray(tasks.status, [...CLOSED])))
      .returning();
    for (const t of handed) await note(tx, t, { kind: 'assigned', actor: actorOf(me), text: `${from.name} went into ${to.name}, and its project manager ${leaving.name} left it, so ${staying.name} holds it now.`, data: { assignee: staying.id } });
    const wakes: Wake[] = handed.map(t => ({ agentId: staying.id, taskId: t.id, why: 'assigned' }));
    await keepWakes(tx, me.companyId, wakes);
    b.left.push({ agent: leaving, ended: await leaveCompany(tx, leaving, employeeChangedBy(me)) });
  }
  await tx.update(divisions).set({ removedAt: new Date() }).where(eq(divisions.id, from.id));
  b.divisions.push({ id: to.id, name: to.name, made: false, departments: moved.map(deptName), gone: from.name });
}

/* A split or a move checks the work in a turn and at a division's stages, which turn joins and hand-offs change under the
   company: its build takes the company first, so nothing lands there between its check and its change. */
export async function lockForMoves(tx: Tx, companyId: string, items: readonly StructureItem[]): Promise<void> {
  if (items.some(item => 'split' in item || 'move' in item)) await lockCompany(tx, companyId);
}

/* A move as the click applies it, checked again in its transaction. */
export async function moveInto(b: Building, item: MovePart): Promise<void> {
  const problem = await checkMove(b.tx, b.me.companyId, item);
  if (problem) throw new ApiError(400, 'validation', problem, 'structure_invalid');
  const from = (await placeOf(b.tx, b.me.companyId, item.move))!;
  const to = (await placeOf(b.tx, b.me.companyId, item.into))!;
  /* checkMove lets a division go only into another division. */
  if (from.kind === 'division') return mergeDivision(b, from.division, (to as Extract<Place, { kind: 'division' }>).division);
  return departmentInto(b, from.dept, to, item);
}

/* A department goes into a division by its one link, or next to a department: into that one's division, or the two of
   them make one. */
async function departmentInto(b: Building, dept: Dept, to: Place, item: MovePart): Promise<void> {
  if (to.kind === 'division') return joinDivision(b, dept, to.division);
  const there = to.dept.divisionId ? await liveDivision(b.tx, b.me.companyId, to.dept.divisionId) : undefined;
  if (there) return joinDivision(b, dept, there);
  return pairUp(b, dept, to.dept, item);
}

/* Two departments in no division make one, named after the one moved into, with a project manager when staffed. */
async function pairUp(b: Building, moved: Dept, into: Dept, item: MovePart): Promise<void> {
  const division = await newDivision(b, { name: deptName(into), about: item.note, templateKey: null });
  await b.tx.update(departments).set({ divisionId: division.id }).where(eq(departments.id, into.id));
  if (moved.divisionId) await dropStagesOf(b.tx, b.me.companyId, moved.id);
  await b.tx.update(departments).set({ divisionId: division.id }).where(eq(departments.id, moved.id));
  if (item.staff) await hireDivisionManager(b, division, DEFAULT_MANAGER);
  b.divisions.push({ id: division.id, name: division.name, made: true, departments: [deptName(into), deptName(moved)] });
}

/* Once the build is in, a manager a merge took out leaves as any removed employee does: its tool steps stopped, the stages
   it was to own handed back and its bot gone. */
export async function afterLeaving(ctx: Ctx, me: Building['me'], left: readonly Left[]): Promise<void> {
  for (const { agent, ended } of left) {
    await stopSteps(ctx, ended.filter(job => job.kind === 'tools'));
    await wakeAll(ctx, (await leaveWork(ctx, actorOf(me), agent)).wakes);
  }
  if (left.length) await ctx.telegram.refresh(left.map(l => l.agent.id));
}
