import { and, eq, gte, isNull, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { jobs } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import type { ServiceTrouble } from '../network/service-trouble.js';
import { operationsResponder } from './machine-low-signal.js';

/* What Operations hears of the services a machine's updater tells of: once when a trouble begins, once more when
   restarts did not hold, and once for each time a service is written down as stopped until. The turns it was sent say
   what they told, so a report that comes again, also after this server started again, tells nothing twice; while nobody
   of Operations can hear, the next report tries again. */

const told = new WeakMap<object, Set<string>>();

/* The most turns the troubles of one machine start in a day. Its keeper's report says what it likes, as the machine's
   owner may make it, and each turn is paid for: past this many, its troubles wait for the next day (#2258). */
export const MACHINE_TURNS_A_DAY = 6;
const DAY_MS = 86_400_000;

const at = (seconds: number) => new Date(seconds * 1000).toISOString();

/* The notice names the machine for people, and its words also head the turn the model reads: a name its owner gave it
   goes there only while it is a host name's letters, and as no name else (#2258). */
const HOST_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$/;

const HAPPENED: Record<Exclude<ServiceTrouble['state'], 'held'>, (exit: number | null) => string> = {
  down: exit => `It stopped with code ${exit ?? 'unknown'}.`,
  sick: () => 'It stayed unhealthy.',
  looping: () => 'It kept restarting.',
  stale: () => 'It stands stopped, and its container is not of the build its settings name.',
  unmade: () => 'It was made and never started.',
};

/* What starts the signal, which no other signal of any machine starts with, and what follows it. */
/* The machine goes by its id only: its name is its own text, which may change and must not go into a prompt. */
function signalOf(machine: { id: string }, trouble: ServiceTrouble): { start: string; rest: string } {
  const { service, since, state, exit, restarts, gaveUp, until } = trouble;
  const where = `on machine ${machine.id}.`;
  if (state === 'held') {
    return {
      start: `Hornhoof: service ${service} stopped on purpose until ${at(until ?? since)} ${where}`,
      rest: 'A line of stopped-services in its server folder keeps it stopped, and its updater starts it again then. Make sure somebody means it to stay down that long.',
    };
  }
  if (gaveUp !== null) {
    return {
      start: `Hornhoof: service ${service} did not stay up, in trouble since ${at(since)} ${where}`,
      rest: `${HAPPENED[state](exit)} Its updater now tries once an hour; restarts so far: ${restarts}. Look at the machine with your Operations tools and mend it.`,
    };
  }
  const start = `Hornhoof: service ${service} in trouble since ${at(since)} ${where}`;
  /* A database that stands stopped was stopped by someone, who may work on its files: its updater leaves it. */
  if (service === 'db' && state === 'down') {
    return {
      start,
      rest: `${HAPPENED.down(exit)} Its updater does not start a database that stands stopped, as whoever stopped it may be working on its files. Find out with your Operations tools who stopped it and why before it is started.`,
    };
  }
  const next = state === 'stale' || state === 'unmade'
    ? 'Only an update or an install starts it.'
    : `Its updater starts it again; restarts so far: ${restarts}.`;
  return { start, rest: `${HAPPENED[state](exit)} ${next} Find out with your Operations tools why it happened.` };
}

/* Whether Operations' responder had this signal already: from Hornhoof, not a message somebody wrote. */
async function sentBefore(ctx: Ctx, companyId: string, agentId: string, start: string): Promise<boolean> {
  const [job] = await ctx.db
    .select(idOnly(jobs))
    .from(jobs)
    .where(and(eq(jobs.companyId, companyId), eq(jobs.agentId, agentId), isNull(jobs.createdBy), sql`starts_with(coalesce(${jobs.requestedPrompt}, ${jobs.prompt}), ${start})`))
    .limit(1);
  return Boolean(job);
}

/* How many turns of this machine's troubles Operations got in the day before now. */
async function toldToday(ctx: Ctx, companyId: string, agentId: string, machineId: string): Promise<number> {
  const prompt = sql`coalesce(${jobs.requestedPrompt}, ${jobs.prompt})`;
  const [row] = await ctx.db
    .select({ count: sql<number>`count(*)::int` })
    .from(jobs)
    .where(and(
      eq(jobs.companyId, companyId),
      eq(jobs.agentId, agentId),
      gte(jobs.createdAt, new Date(ctx.clock() - DAY_MS)),
      sql`starts_with(${prompt}, 'Hornhoof: service ')`,
      sql`strpos(${prompt}, ${`on machine ${machineId}.`}) > 0`,
    ));
  return row?.count ?? 0;
}

type Reporting = { id: string; companyId: string; hostname: string };

/* The troubles of this report Operations has not been told yet, of the machine as its row has it. */
export async function tellOfServices(ctx: Ctx, machine: Reporting | undefined, troubles: ServiceTrouble[] = []): Promise<void> {
  if (!machine) return;
  const heard = told.get(ctx) ?? new Set<string>();
  told.set(ctx, heard);
  const fresh = troubles.map(trouble => ({ trouble, ...signalOf(machine, trouble) })).filter(signal => !heard.has(signal.start));
  if (fresh.length === 0) return;
  const { companyId } = machine;
  const responder = await operationsResponder(ctx, companyId);
  if (!responder) return;
  for (const signal of fresh) {
    const room = await onAgent(ctx, responder.id, () => tellOne(ctx, machine, responder.id, signal, heard));
    if (!room) break;
  }
  await pump(ctx, responder.id);
}

/* One trouble told to Operations in a turn of its own, unless it was told before; false once the machine had its turns
   of the day. */
async function tellOne(ctx: Ctx, machine: Reporting, responderId: string, { trouble, start, rest }: { trouble: ServiceTrouble; start: string; rest: string }, heard: Set<string>): Promise<boolean> {
  const { companyId } = machine;
  if (!(await sentBefore(ctx, companyId, responderId, start))) {
    if (await toldToday(ctx, companyId, responderId, machine.id) >= MACHINE_TURNS_A_DAY) return false;
    const prompt = `${start} ${rest}`;
    await insertTurn(ctx, {
      companyId,
      agentId: responderId,
      prompt,
      createdBy: null,
      message: {
        personId: null,
        text: prompt,
        notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.serviceTrouble(HOST_NAME.test(machine.hostname) ? machine.hostname : words.notices.machineNoName, trouble.service)) },
      },
    });
  }
  heard.add(start);
  return true;
}
