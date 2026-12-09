import { and, eq, isNotNull, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { ownsPlace, type AgentViewer } from '../../auth/agent-view.js';
import { agents, departments, tasks, turnReleases, turns, type DeadlineCi } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { loggable } from '../../errors.js';
import type { CiAt } from '../testruns/github-ci.js';
import { DEFAULT_TURN_HOURS } from '../departments/approval-policy.js';
import { deptName } from '../departments/templates.js';
import { cancel, createTask } from './engine.js';
import { CLOSED } from './state.js';
import { ciLine, readCiOf } from './release-ci.js';
import { BranchProofUnavailable, headOf, integrationTarget, type IntegrationTarget } from './turn-integration.js';
import { seesTask } from './visibility.js';
import { wakeAll } from './wake.js';

/* #2437: a turn of a department that keeps a repository runs at most as many hours as the people who run the department set,
   48 unless they set 12 to 336, from the moment it opened. Past that, once anything was accepted into it, Hornhoof gives the
   department's head one task to release what was accepted. A second comes only in place of one closed while no release of
   the turn was recorded, and a few hours after that one closed, so a turn past its deadline never stands with nobody asked to
   release it, and a head who lets it go while CI is red is not asked again every minute. The release goes the one way every
   release goes (releases.ts): the record of its exact commit on the repository's green CI and the department's commit rule or
   autonomous release, main fast-forwarded and tagged. Its tag closes the turn and opens the next at once, and what the release
   leaves out and the work still going on go into that one, as every release does. Nothing here records, approves or tags. While
   no release comes, the turn stays open, and what the repository's CI says of the head of its branch shows on it, read again
   every few minutes. A turn with nothing accepted has nothing to release: it waits for its first accepted result, or closes
   with no version where it holds nothing (turn-ends.ts). A patch of a release outside the turn neither closes it nor moves its
   deadline. */

const HOUR_MS = 3_600_000;
/* How long what CI said of a turn past its deadline stands before it is read again. */
const CI_AGAIN_MS = 5 * 60_000;
/* How long after its release task closed with no release a turn is asked again: never once a minute (#2437 Security). */
const ASK_AGAIN_MS = 6 * HOUR_MS;

type Turn = typeof turns.$inferSelect;
type Department = typeof departments.$inferSelect;

/* When the turn runs past its department's limit: hours after it opened. */
export const turnDeadline = (turn: Pick<Turn, 'openedAt' | 'createdAt'>, hours: number | null): Date =>
  new Date((turn.openedAt ?? turn.createdAt).getTime() + (hours ?? DEFAULT_TURN_HOURS) * HOUR_MS);

/* Every minute: each open turn of a department that keeps a repository and ran past its deadline. One turn's trouble keeps no
   other from it. */
export async function turnDeadlineRound(ctx: Ctx, now = new Date()): Promise<void> {
  const open = await ctx.db.select({ turn: turns, department: departments }).from(turns).innerJoin(departments, eq(departments.id, turns.departmentId))
    .where(and(eq(turns.status, 'open'), isNull(departments.parentId), isNotNull(departments.repoUrl)));
  for (const { turn, department } of open) {
    if (turnDeadline(turn, department.turnMaxHours) > now) continue;
    await pastDeadline(ctx, turn, department, now).catch((err: unknown) => {
      if (!(err instanceof BranchProofUnavailable)) ctx.log.error({ error: loggable(err), companyId: turn.companyId, turn: turn.number }, 'Releasing a turn past its deadline failed.');
    });
  }
}

/* A turn past its deadline that holds an accepted result has an open release task, and then what CI says of its branch. */
async function pastDeadline(ctx: Ctx, turn: Turn, department: Department, now: Date): Promise<void> {
  if (!(await releaseAsked(ctx, turn, now)) && !(await askRelease(ctx, turn, department))) return;
  await noteCi(ctx, turn, now);
}

/* Whether the turn's release is in hand: its release task is open or closed only lately, or a release of the turn was
   recorded and waits for its tag, whatever became of the task since. */
async function releaseAsked(ctx: Pick<Ctx, 'db'>, turn: Turn, now: Date): Promise<boolean> {
  if (!turn.deadlineTaskId) return false;
  const [task] = await ctx.db.select({ status: tasks.status, closedAt: tasks.closedAt }).from(tasks).where(eq(tasks.id, turn.deadlineTaskId));
  if (task && !letGoLongAgo(task, now)) return true;
  return (await ctx.db.select(idOnly(turnReleases)).from(turnReleases).where(eq(turnReleases.turnId, turn.id)).limit(1)).length > 0;
}

/* A release task closed at least a few hours ago. */
const letGoLongAgo = (task: Pick<typeof tasks.$inferSelect, 'status' | 'closedAt'>, now: Date): boolean =>
  CLOSED.includes(task.status) && now.getTime() - (task.closedAt?.getTime() ?? 0) >= ASK_AGAIN_MS;

/* The release task of a turn that holds an accepted result: the first, or a new one in place of one closed with no release. */
const askRelease = async (ctx: Ctx, turn: Turn, department: Department): Promise<boolean> =>
  (await holdsAccepted(ctx, turn)) && giveRelease(ctx, turn, department);

const holdsAccepted = async (ctx: Pick<Ctx, 'db'>, turn: Turn): Promise<boolean> =>
  (await ctx.db.select(idOnly(tasks)).from(tasks).where(and(eq(tasks.companyId, turn.companyId), eq(tasks.turnId, turn.id))).limit(1)).length > 0;

/* The task for the department's head, outside its slots. It is the turn's only open one: where another round gave the turn one
   first, or the turn was released meanwhile, this one is cancelled. A department with no head at work gets none yet. */
async function giveRelease(ctx: Ctx, turn: Turn, department: Department): Promise<boolean> {
  const [head] = await ctx.db.select(idOnly(agents)).from(agents)
    .where(and(eq(agents.companyId, turn.companyId), eq(agents.departmentId, department.id), eq(agents.kind, 'head'), isNull(agents.removedAt), isNull(agents.switchedOffAt))).limit(1);
  if (!head) return false;
  const actor = { agentId: head.id };
  const moved = await createTask(ctx, actor, {
    title: `Release Turn ${turn.number} by its deadline`, brief: `Turn ${turn.number} ran past its deadline: release what was accepted into it.`, body: releaseBody(turn, department),
    departmentId: department.id, assigneeAgentId: head.id, executor: false, resultKind: 'coordination', small: true, riskClass: 'none',
  });
  const before = turn.deadlineTaskId ? eq(turns.deadlineTaskId, turn.deadlineTaskId) : isNull(turns.deadlineTaskId);
  const [kept] = await ctx.db.update(turns).set({ deadlineTaskId: moved.task.id }).where(and(eq(turns.id, turn.id), eq(turns.status, 'open'), before)).returning(idOnly(turns));
  if (!kept) {
    await cancel(ctx, actor, moved.task.id, `Turn ${turn.number} has its release task by its deadline already, or was released meanwhile.`);
    return false;
  }
  await wakeAll(ctx, moved.wakes);
  ctx.bus.publish(turn.companyId, { type: 'org' });
  ctx.log.info({ companyId: turn.companyId, turn: turn.number, task: moved.task.number }, `Turn ${turn.number} ran past its deadline: #${moved.task.number} releases it.`);
  return true;
}

/* What the head of the department does with the task: the release as every release goes, with the hotfix outside the turn
   taken in first. */
function releaseBody(turn: Turn, department: Department): string {
  const branch = `turn-${turn.number}`;
  const hours = department.turnMaxHours ?? DEFAULT_TURN_HOURS;
  return [
    `Turn ${turn.number} of ${deptName(department)} ran past its limit of ${hours} hours at ${turnDeadline(turn, department.turnMaxHours).toISOString()}. Release what was accepted into it now, as every release goes, and leave the rest to the next turn:`,
    `1. Where main holds a commit ${branch} lacks, as the tag of a hotfix made outside the turn does, take main into ${branch} first.`,
    `2. Record the release with release_turn on this task and the head of ${branch}. It takes the repository's green CI on that exact commit and the department's commit rule or autonomous release, as every release does.`,
    `3. Fast-forward main to it and tag it vX.Y.Z. The tag closes Turn ${turn.number} and opens the next turn at once; what the release leaves out and the work still going on go into it.`,
    `Add nothing to the release once it is recorded. While CI is red or still running there is no release: the turn stays open, and its card under Turns and releases says why. Have CI fixed through the work of the turn, then record the release again.`,
  ].join('\n\n');
}

/* What CI says of the head of the turn's branch, kept on the turn and read again every few minutes. A read that failed keeps
   what was said before. */
async function noteCi(ctx: Ctx, turn: Turn, now: Date): Promise<void> {
  if (saidLately(turn, now)) return;
  const head = await turnHead(ctx, turn);
  if (!head) return;
  const ci = await readCiOf(ctx, head.repo, head.commit);
  if (!answered(ci)) return;
  const said = ciSaid(ci, head.commit, now);
  await ctx.db.update(turns).set({ deadlineCi: said }).where(and(eq(turns.id, turn.id), eq(turns.status, 'open')));
  if (turn.deadlineCi?.line !== said.line) ctx.bus.publish(turn.companyId, { type: 'org' });
}

/* Whether what CI said of the turn is fresh enough to stand. */
const saidLately = (turn: Turn, now: Date): boolean => !!turn.deadlineCi && now.getTime() - Date.parse(turn.deadlineCi.at) < CI_AGAIN_MS;

/* The repository and the commit at the head of the turn's branch, while it is still where the department's results go. */
async function turnHead(ctx: Ctx, turn: Turn): Promise<{ repo: IntegrationTarget['repo']; commit: string } | null> {
  const target = await integrationTarget(ctx, { companyId: turn.companyId, productId: null, departmentId: turn.departmentId });
  if (target?.turn?.id !== turn.id) return null;
  const commit = await headOf(ctx, target.repo, target.branch);
  return commit ? { repo: target.repo, commit } : null;
}

/* An answer of the host: not a read that failed or that its rate limit held back. */
const answered = (ci: CiAt): boolean => ci.state !== 'unread' && ci.state !== 'limited';

/* The answer as the turn keeps it: the check that is red or running and its link where it named them. */
function ciSaid(ci: CiAt, commit: string, now: Date): DeadlineCi {
  const said: DeadlineCi = { commit, state: ci.state, line: ciLine(ci), at: now.toISOString() };
  if (ci.state !== 'red' && ci.state !== 'pending') return said;
  return { ...said, check: ci.check, ...(ci.url ? { url: ci.url } : {}) };
}

/* A department's open turn and its deadline, as its card shows it: when, the release task for whoever sees it, and what CI
   said of the head of its branch since. None for a turn that is closed or of a department that releases nothing. */
export type DeadlineView = { at: string; hours: number; passed: boolean; task: { id: string; number: number; status: string } | null; ci: DeadlineCi | ShortCi | null };
/* What CI said, without the commit, the check, its link or the line, which name the repository. */
export type ShortCi = Pick<DeadlineCi, 'state' | 'at'>;

export async function deadlineView(db: Ctx['db'], turn: Turn, viewer: AgentViewer, now = new Date()): Promise<DeadlineView | null> {
  if (turn.status !== 'open' || !turn.departmentId) return null;
  const [department] = await db.select({ repoUrl: departments.repoUrl, parentId: departments.parentId, hours: departments.turnMaxHours }).from(departments).where(eq(departments.id, turn.departmentId));
  if (!department?.repoUrl || department.parentId) return null;
  const at = turnDeadline(turn, department.hours);
  return { at: at.toISOString(), hours: department.hours ?? DEFAULT_TURN_HOURS, passed: at <= now, task: await deadlineTask(db, turn, viewer), ci: ciSeenBy(viewer, turn.departmentId, turn.deadlineCi) };
}

/* What CI said, as the viewer reads it: whole for the CEO's view and the department's owner, who alone read where its
   repository is (org/routes.ts) and its commits (sight.ts); its state and when, for everyone else (#2437 Security). */
const ciSeenBy = (viewer: AgentViewer, departmentId: string, ci: DeadlineCi | null): DeadlineCi | ShortCi | null =>
  !ci || viewer.full || ownsPlace(viewer, { departmentId }) ? ci : { state: ci.state, at: ci.at };

async function deadlineTask(db: Ctx['db'], turn: Turn, viewer: AgentViewer): Promise<DeadlineView['task']> {
  if (!turn.deadlineTaskId) return null;
  const [task] = await db.select().from(tasks).where(eq(tasks.id, turn.deadlineTaskId));
  return task && seesTask(viewer, task) ? { id: task.id, number: task.number, status: task.status } : null;
}
