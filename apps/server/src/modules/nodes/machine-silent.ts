import { and, eq, isNotNull, isNull, or } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { jobs, machines } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { operationsResponder } from './machine-low-signal.js';

/* A machine of the company whose keeper, which reports every 20 seconds, was not heard for longer than a restart or an
   update takes. The screen reads it from the machine's row, so nothing is there to create or to close: its next report
   takes the mark off. Operations hears once per silence. A machine removed on purpose is no longer one of the company's. */
const SILENT_AFTER_MS = 15 * 60_000;

type Reporting = Pick<typeof machines.$inferSelect, 'role' | 'reportAt'>;

/* The last report of a silent machine, or null while it is not silent. The time the server itself was off is not the
   machine's, so its silence counts from the server's start at the earliest. One without the company's core never reports. */
function silentSince(ctx: Pick<Ctx, 'startedAt' | 'clock'>, { role, reportAt }: Reporting): Date | null {
  if (!role || !reportAt) return null;
  const heard = Math.max(reportAt.getTime(), ctx.startedAt.getTime());
  return ctx.clock() - heard > SILENT_AFTER_MS ? reportAt : null;
}

/* What the cards of the machines screen say of silence. The server's keeper reports to the server's own row, so the card
   of the computer the server runs on reads that one, and where it runs on no computer's card, the built-in card does. */
export function silenceOnCards(ctx: Pick<Ctx, 'startedAt' | 'clock'>, host: { id: string } | null, own: Reporting | undefined) {
  const said = (row: Reporting | undefined) => ({ silentSince: (row && silentSince(ctx, row)?.toISOString()) ?? null });
  return {
    machine: (row: Reporting & { id: string }) => said(host?.id === row.id && own ? own : row),
    builtin: () => said(host ? undefined : own),
  };
}

type Silent = { id: string; companyId: string; hostname: string; since: Date };

async function silentMachines(ctx: Pick<Ctx, 'db' | 'startedAt' | 'clock'>): Promise<Silent[]> {
  const rows = await ctx.db
    .select({ id: machines.id, companyId: machines.companyId, hostname: machines.hostname, role: machines.role, reportAt: machines.reportAt })
    .from(machines)
    .where(and(isNull(machines.revokedAt), isNotNull(machines.reportAt)));
  return rows.flatMap(row => {
    const since = silentSince(ctx, row);
    return since ? [{ id: row.id, companyId: row.companyId, hostname: row.hostname, since }] : [];
  });
}

/* What Operations is told: in English, as every agent's words are. They name the machine and its last report, so the
   same words are the same silence. */
const silentWords = ({ id, hostname, since }: Silent): string =>
  `Hornhoof: machine ${hostname || 'with no name'} (${id}) has sent no report since ${since.toISOString()}, longer than ${SILENT_AFTER_MS / 60_000} minutes. ` +
  `It reports every 20 seconds while it is well, so it is off, off the network, or the Hornhoof services on it have stopped. ` +
  `Look at it with your Operations tools and bring it back yourself, without asking a person to run commands. ` +
  `If it has reported again meanwhile, nothing is left to do.`;

/* Whether Operations was told of this silence already, by this server or by one that ran before it. A turn that went out
   keeps what it was asked aside from the prompt written for its program. */
async function wasTold(ctx: Pick<Ctx, 'db'>, companyId: string, words: string): Promise<boolean> {
  const [turn] = await ctx.db
    .select(idOnly(jobs))
    .from(jobs)
    .where(and(eq(jobs.companyId, companyId), or(eq(jobs.prompt, words), eq(jobs.requestedPrompt, words))))
    .limit(1);
  return turn !== undefined;
}

/* True once an employee of Operations has heard of it; false while none can hear it. */
async function signalOperations(ctx: Ctx, machine: Silent): Promise<boolean> {
  const responder = await operationsResponder(ctx, machine.companyId);
  if (!responder) return false;
  const prompt = silentWords(machine);
  const detail = saying(words => words.notices.silentMachine(machine.hostname || words.notices.machineNoName));
  await onAgent(ctx, responder.id, async () => {
    if (await wasTold(ctx, machine.companyId, prompt)) return;
    await insertTurn(ctx, {
      companyId: machine.companyId,
      agentId: responder.id,
      prompt,
      createdBy: null,
      message: { personId: null, text: prompt, notification: { source: 'machine', tasks: [], detail } },
    });
  });
  await pump(ctx, responder.id);
  return true;
}

/* The silences this server knows to be signalled, so it looks each one up only once. */
const signalled = new WeakMap<object, Set<string>>();

export async function tellOfSilentMachines(ctx: Ctx): Promise<void> {
  const sent = signalled.get(ctx) ?? new Set<string>();
  signalled.set(ctx, sent);
  for (const machine of await silentMachines(ctx)) {
    const silence = `${machine.id}@${machine.since.toISOString()}`;
    if (!sent.has(silence) && (await signalOperations(ctx, machine))) sent.add(silence);
  }
}
