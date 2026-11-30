import { and, eq, sql } from 'drizzle-orm';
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

const at = (seconds: number) => new Date(seconds * 1000).toISOString();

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
  const next = state === 'stale' || state === 'unmade'
    ? 'Only an update or an install starts it.'
    : `Its updater starts it again; restarts so far: ${restarts}.`;
  return {
    start: `Hornhoof: service ${service} in trouble since ${at(since)} ${where}`,
    rest: `${HAPPENED[state](exit)} ${next} Find out with your Operations tools why it happened.`,
  };
}

async function sentBefore(ctx: Ctx, companyId: string, start: string): Promise<boolean> {
  const [job] = await ctx.db
    .select(idOnly(jobs))
    .from(jobs)
    .where(and(eq(jobs.companyId, companyId), sql`starts_with(coalesce(${jobs.requestedPrompt}, ${jobs.prompt}), ${start})`))
    .limit(1);
  return Boolean(job);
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
  for (const { trouble, start, rest } of fresh) {
    await onAgent(ctx, responder.id, async () => {
      if (!(await sentBefore(ctx, companyId, start))) {
        const prompt = `${start} ${rest}`;
        await insertTurn(ctx, {
          companyId,
          agentId: responder.id,
          prompt,
          createdBy: null,
          message: {
            personId: null,
            text: prompt,
            notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.serviceTrouble(machine.hostname, trouble.service)) },
          },
        });
      }
      heard.add(start);
    });
  }
  await pump(ctx, responder.id);
}
