import { and, eq, inArray } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { actsAsCeo } from '../../auth/decisions.js';
import { runsDepartment } from '../../auth/departments.js';
import type { Db } from '../../db/client.js';
import { agents, companies, people, taskRoutes, tasks, teams } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { ApiError } from '../../errors.js';
import { CLOSED, loadTask, refuse, type Actor, type Moved, type Task, type Tx } from './state.js';
import { note, published } from './events.js';
import { freePeers, type Work } from './role-peers.js';
import { jumpQueue } from './slots.js';

/* Whether work is urgent is data: the CEO, a department's owner, its head or the orchestrator says so, and nothing
   is read from its words. Work under a task is as urgent as it is. A team may take urgent work only, and who is in it says
   who that holds for. */

/* What the filters that give out work ask. It looks at nothing but these two, and leaves work a holder already has alone. */
export const mayHoldTask = ({ urgent }: Pick<Task, 'urgent'>, { urgentOnly }: { urgentOnly: boolean }): boolean => urgent || !urgentOnly;

/* Those of these agents in a team that takes only urgent work, as they stand now. */
export async function urgentOnlyAgents(db: Db | Tx, companyId: string, agentIds: readonly string[]): Promise<ReadonlySet<string>> {
  if (!agentIds.length) return new Set();
  const rows = await db
    .select(idOnly(agents))
    .from(agents)
    .innerJoin(teams, and(eq(teams.id, agents.teamId), eq(teams.companyId, companyId)))
    .where(and(eq(agents.companyId, companyId), inArray(agents.id, [...agentIds]), eq(teams.urgentOnly, true)));
  return new Set(rows.map(row => row.id));
}

/* A person acting as the CEO sees everyone, as agents who give out work do. Anyone else may not see who works where. */
async function seesEveryone(db: Db | Tx, companyId: string, actor: Actor): Promise<boolean> {
  if (actor.agentId !== undefined) return true;
  const [person] = await db.select().from(people).where(and(eq(people.id, actor.personId), eq(people.companyId, companyId)));
  return Boolean(person && actsAsCeo(person));
}

const TAKES_ONLY_URGENT = 'takes only urgent work';
const NOT_URGENT = `${TAKES_ONLY_URGENT}, and this work is not urgent`;

async function notForThem(ctx: Ctx, actor: Actor, companyId: string, work: Work, agentId: string): Promise<ApiError> {
  if (!(await seesEveryone(ctx.db, companyId, actor))) return new ApiError(409, 'conflict', `The team of this employee ${NOT_URGENT}.`, 'urgent_only_team');
  const [found] = await ctx.db.select({ agent: agents, team: teams.name }).from(agents).innerJoin(teams, eq(teams.id, agents.teamId)).where(eq(agents.id, agentId));
  const { agent, team } = found!;
  const free = agent.departmentId && agent.roleKey ? await freePeers(ctx, { id: agent.id, departmentId: agent.departmentId, roleKey: agent.roleKey }, work) : [];
  const who = free.length ? `Free now in the same role: ${free.map(p => `${p.name} (${p.id})`).join(', ')}.` : 'Nobody else in the same role is free now.';
  return new ApiError(409, 'conflict', `${agent.name} is in ${team}, which ${NOT_URGENT}. ${who}`, 'urgent_only_team', { free });
}

/* The one check of everything that gives work to someone new, before it is written. A change of urgency or of the team on
   its way ends the same as when the work came just before it: what someone holds stays theirs. */
export async function refuseNotUrgent(ctx: Ctx, actor: Actor, companyId: string, work: Work & Pick<Task, 'urgent'>, takers: readonly string[], db: Db | Tx = ctx.db): Promise<void> {
  const only = await urgentOnlyAgents(db, companyId, takers);
  const who = takers.find(id => !mayHoldTask(work, { urgentOnly: only.has(id) }));
  if (who) throw await notForThem(ctx, actor, companyId, work, who);
}

/* Stages a task still has to run: their owners hold its work as much as its holder does. */
const STILL_TO_RUN: ReadonlySet<string> = new Set(['pending', 'active']);

type Held = { agentId: string; number: number };

/* Who has open work of these tasks: its holder, its executor and the owners of its stages still to run. */
async function holdersOf(tx: Tx, companyId: string, rows: readonly Task[]): Promise<Held[]> {
  const open = rows.filter(row => !CLOSED.includes(row.status));
  if (!open.length) return [];
  const routes = await tx.select({ taskId: taskRoutes.taskId, state: taskRoutes.state }).from(taskRoutes).where(and(eq(taskRoutes.companyId, companyId), inArray(taskRoutes.taskId, open.map(row => row.id))));
  const owners = new Map(routes.map(route => [route.taskId, route.state.stages.filter(stage => STILL_TO_RUN.has(stage.status)).map(stage => stage.ownerAgentId)]));
  return open.flatMap(row => [row.assigneeAgentId, row.executorAgentId, ...(owners.get(row.id) ?? [])].filter((id): id is string => Boolean(id)).map(agentId => ({ agentId, number: row.number })));
}

const HAND_ON = 'Give that work to someone else first, then clear urgent. Nothing was changed.';

async function stillHeld(tx: Tx, actor: Actor, companyId: string, held: Held): Promise<ApiError> {
  if (!(await seesEveryone(tx, companyId, actor))) return new ApiError(409, 'conflict', `Someone in a team that ${TAKES_ONLY_URGENT} has work of this tree. ${HAND_ON}`, 'urgent_only_team');
  const [found] = await tx.select({ name: agents.name, team: teams.name }).from(agents).innerJoin(teams, eq(teams.id, agents.teamId)).where(eq(agents.id, held.agentId));
  return new ApiError(409, 'conflict', `${found!.name} is in ${found!.team}, which ${TAKES_ONLY_URGENT}, and holds #${held.number} of this tree. ${HAND_ON}`, 'urgent_only_team');
}

/* Work stops being urgent only once nobody in a team that takes urgent work only has any of it: they hand it on first, so
   that team never keeps ordinary work unseen. rows: the tree as the change wrote it, rows locked by this transaction. */
export async function refuseHeldUrgentWork(tx: Tx, actor: Actor, companyId: string, rows: readonly Task[]): Promise<void> {
  const held = await holdersOf(tx, companyId, rows);
  const only = await urgentOnlyAgents(tx, companyId, held.map(h => h.agentId));
  const first = held.find(h => only.has(h.agentId));
  if (first) throw await stillHeld(tx, actor, companyId, first);
}

const notAllowed = () => refuse(403, 'urgent_not_allowed', 'Only the CEO, the CEO delegate, the department\'s owner, its head or the orchestrator says that work is urgent. Nothing was changed.');

async function agentMaySayUrgent(db: Db | Tx, companyId: string, agentId: string, departmentId: string | null): Promise<boolean> {
  const [agent] = await db
    .select({ kind: agents.kind, departmentId: agents.departmentId, removedAt: agents.removedAt, switchedOffAt: agents.switchedOffAt })
    .from(agents)
    .where(and(eq(agents.id, agentId), eq(agents.companyId, companyId)));
  if (!agent || agent.removedAt !== null || agent.switchedOffAt !== null) return false;
  if (agent.kind === 'orchestrator') return true;
  return agent.kind === 'head' && departmentId !== null && agent.departmentId === departmentId;
}

/* The orchestrator acts for any task of the company, and a live head for its own department's work. */
async function maySayUrgent(db: Db | Tx, companyId: string, actor: Actor, departmentId: string | null): Promise<boolean> {
  if (actor.agentId !== undefined) return agentMaySayUrgent(db, companyId, actor.agentId, departmentId);
  const [person] = await db.select().from(people).where(and(eq(people.id, actor.personId), eq(people.companyId, companyId)));
  return Boolean(person && (await runsDepartment(db, person, departmentId)));
}

/* A new task with nothing above it is urgent when someone who may says so; under a task it is what that task is. */
export async function urgencyOfNew(db: Db | Tx, companyId: string, actor: Actor, parent: Pick<Task, 'urgent'> | null, asked: boolean | undefined, departmentId: string | null): Promise<boolean> {
  if (parent) return parent.urgent;
  if (asked && !(await maySayUrgent(db, companyId, actor, departmentId))) throw notAllowed();
  return asked === true;
}

export async function requireUrgentChange(db: Db | Tx, task: Pick<Task, 'companyId' | 'departmentId' | 'parentId' | 'number'>, actor: Actor): Promise<void> {
  if (!(await maySayUrgent(db, task.companyId, actor, task.departmentId))) throw notAllowed();
  if (task.parentId) throw refuse(409, 'urgent_follows_parent', `#${task.number} is as urgent as the task above it. Change the top of its tree.`);
}

export async function propagateUrgentUnder(tx: Tx, taskId: string, urgent: boolean): Promise<Task[]> {
  const below: Task[] = [];
  for (let level = [taskId]; level.length;) {
    const rows = await tx.update(tasks).set({ urgent, updatedAt: new Date() }).where(inArray(tasks.parentId, level)).returning();
    below.push(...rows);
    level = rows.map(row => row.id);
  }
  return below;
}

/* All that is under a task goes with it, closed work too: a tree has one urgency. Tasks are made one at a time in a company,
   so with the company held none comes up under it meanwhile. Nobody is woken, as it changes nothing of the work. Who may say
   so is asked again in the transaction that writes it, of the task as it stands then. */
export async function setUrgent(ctx: Pick<Ctx, 'db' | 'bus'>, actor: Actor, taskId: string, urgent: boolean): Promise<Moved> {
  const task = await loadTask(ctx.db, taskId);
  await requireUrgentChange(ctx.db, task, actor);
  if (CLOSED.includes(task.status)) throw refuse(409, 'task_invalid', `#${task.number} is closed.`);
  const row = await ctx.db.transaction(async tx => {
    await tx.select(idOnly(companies)).from(companies).where(eq(companies.id, task.companyId)).for('no key update');
    const [changed] = await tx.update(tasks).set({ urgent, updatedAt: new Date() }).where(eq(tasks.id, task.id)).returning();
    await requireUrgentChange(tx, changed!, actor);
    const below = await propagateUrgentUnder(tx, task.id, urgent);
    if (!urgent) await refuseHeldUrgentWork(tx, actor, task.companyId, [changed!, ...below]);
    await note(tx, changed!, { kind: 'updated', actor, data: { fields: ['urgent'], urgent } });
    const moved = urgent ? await jumpQueue(tx, changed!, actor) : { task: changed!, wakes: [] };
    return { ...moved, below };
  });
  published(ctx, row.task);
  for (const child of row.below) published(ctx, child);
  return { task: row.task, wakes: row.wakes };
}
