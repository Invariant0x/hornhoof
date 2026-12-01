import { and, eq, inArray, isNull, or, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agentEvents, agents, jobs, machines, nodes } from '../../db/schema.js';
import { onAgent } from '../conversation/line.js';
import { originalPromptOf } from '../conversation/requested-prompt.js';
import { builtinOf, nodeIdentity, ownMachine } from '../nodes/hub.js';
import { sayAgain } from '../program-operator/recovery.js';
import { notifyFailure } from './failures.js';
import { mapOf, turnPrograms, waitsToEnter, type Job } from './program-state.js';
import { logTurnFact } from './turn-log.js';
import { cancelJob } from './wake.js';

/* #2300: a turn of Hornhoof whose words never went into its agent's program, as when it waits on the node behind work of
   the program no turn was opened for (#2293), while that program gives no sign of life for UNENTERED_TURN_MS and is in
   no tool call or question, is called off, and its words go again in the same session, at most UNENTERED_RETRIES times;
   then Operations hears of it once, and the turn waits on. The node says whether the words went in: a turn whose words
   went in, one the node opened, or one of a node that does not say, is the other watches'. The node's own restart of such
   a program after 3 minutes (#2293) comes first. */
export const UNENTERED_TURN_MS = 5 * 60_000;
export const UNENTERED_RETRIES = 2;
const MINUTES = UNENTERED_TURN_MS / 60_000;

type Agent = typeof agents.$inferSelect;
/* A turn whose words did not go in, quiet since the later of its start and its program's last sign of life. */
type Unentered = { job: Job; agent: Agent; since: number };

const quietSince = (job: Job, signAt: number | null) => Math.max(signAt ?? 0, (job.startedAt ?? job.createdAt).getTime());

/* Whether the turn's machine is away: its turns are failed apart, when it does not come back. */
const away = (ctx: Ctx, job: Job) => ctx.hub.awaySince(job.nodeId ? nodeIdentity(job.nodeId) : builtinOf(job.builtinMachine ?? ownMachine(ctx.config))) !== null;

/* The turns whose node says their words did not go in, behind a program in no call. */
const unentered = (ctx: Ctx) => [...mapOf(turnPrograms, ctx)].flatMap(([id, stored]) => (waitsToEnter(stored) ? [{ id, signAt: stored.program.signAt }] : []));

/* Those of them that still run, not called off by Hornhoof already, on a node that is there. */
const stillRunning = (ctx: Ctx, ids: string[]) =>
  ctx.db.select({ job: jobs, agent: agents }).from(jobs).innerJoin(agents, eq(agents.id, jobs.agentId)).leftJoin(nodes, eq(nodes.id, jobs.nodeId))
    .where(and(inArray(jobs.id, ids), eq(jobs.kind, 'conversation'), eq(jobs.status, 'running'), or(isNull(jobs.error), sql`${jobs.error} <> 'cancelled'`), or(isNull(jobs.nodeId), eq(nodes.status, 'ready'))));

/* The running turns whose words did not go in and whose program has been quiet that long; not one on a machine away. */
async function unenteredTurns(ctx: Ctx, nowMs: number): Promise<Unentered[]> {
  const waiting = new Map(unentered(ctx).map(turn => [turn.id, turn.signAt]));
  if (!waiting.size) return [];
  return (await stillRunning(ctx, [...waiting.keys()])).flatMap(({ job, agent }) => {
    const since = quietSince(job, waiting.get(job.id) ?? null);
    return nowMs - since < UNENTERED_TURN_MS || away(ctx, job) ? [] : [{ job, agent, since }];
  });
}

/* How many times this turn's words went again already because they did not go in, and the turn they were first said in:
   the turns before it that Hornhoof called off for it, one continuing the other. */
async function triedBefore(ctx: Ctx, job: Job): Promise<{ tries: number; first: string }> {
  let tries = 0;
  let first = job.id;
  for (let id = job.continueOf; id && tries < UNENTERED_RETRIES; tries++) {
    const [mark] = await ctx.db.select({ id: agentEvents.id }).from(agentEvents).where(and(eq(agentEvents.jobId, id), sql`${agentEvents.data} ? 'unentered'`)).limit(1);
    if (!mark) break;
    const [before] = await ctx.db.select({ continueOf: jobs.continueOf }).from(jobs).where(eq(jobs.id, id));
    first = id;
    id = before?.continueOf ?? null;
  }
  return { tries, first };
}

/* The turn ends, and its words go again in a turn of their own in the same session: none when its task no longer waits for
   them or the agent has no plan. The mark on the turn counts the tries. */
async function callOff(ctx: Ctx, { job, agent, since }: Unentered, attempt: number, now: Date): Promise<void> {
  const words = await originalPromptOf(ctx, job);
  const note = `Hornhoof called off your last turn: its words never went into your program, which gave no sign of life for ${MINUTES} minutes. Here they are again, retry ${attempt} of ${UNENTERED_RETRIES}, in the same session.`;
  const again = await onAgent(ctx, agent.id, () => sayAgain(ctx, job, now, `${note}\n\n${words}`));
  const quiet = new Date(since).toISOString();
  const next = again ? `They go again in turn ${again}, retry ${attempt} of ${UNENTERED_RETRIES}.` : 'Nothing says them again: the task no longer waits for them, or the agent has no plan.';
  await logTurnFact(ctx, job, `Hornhoof called off turn ${job.id}: its words never went into the program, which gave no sign of life since ${quiet}. ${next}`, { unentered: { attempt, of: UNENTERED_RETRIES, since: quiet, again } });
  await cancelJob(ctx, job.id);
}

/* A plan's node, by its id and the name of its machine. */
async function nodePlace(ctx: Ctx, nodeId: string): Promise<string> {
  const hosts = await ctx.db.select({ host: machines.hostname }).from(nodes).innerJoin(machines, eq(machines.id, nodes.machineId)).where(eq(nodes.id, nodeId));
  return [`node ${nodeId}`, ...hosts.map(({ host }) => `on ${host}`)].join(' ');
}

/* Where the turn waits, for Operations to find: its plan's node, or the built-in node of its machine. */
const placeOf = (ctx: Ctx, job: Job): Promise<string> | string =>
  job.nodeId ? nodePlace(ctx, job.nodeId) : `the built-in node of machine ${job.builtinMachine ?? ownMachine(ctx.config)}`;

/* The tries are used up: Operations hears of it once for all the turns that said the words, and the last one waits on. */
async function tellOperations(ctx: Ctx, { job, agent, since }: Unentered, first: string): Promise<void> {
  const text = `Hornhoof: ${agent.name}'s turn ${job.id} never went into its program on ${await placeOf(ctx, job)}: the program gave no sign of life since ${new Date(since).toISOString()}, and ${UNENTERED_RETRIES} retries of its words went the same way. No more retries run; the turn waits. Read program_screen for employee ${agent.id}; restart_program may bring the program back. Tell the head when the work can go on.`;
  await notifyFailure(ctx, job, text, `unentered:${first}`);
}

export async function checkUnenteredTurns(ctx: Ctx, now = new Date()): Promise<void> {
  for (const turn of await unenteredTurns(ctx, now.getTime())) {
    const { tries, first } = await triedBefore(ctx, turn.job);
    if (tries < UNENTERED_RETRIES) await callOff(ctx, turn, tries + 1, now);
    else await tellOperations(ctx, turn, first);
  }
}
