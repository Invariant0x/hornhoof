import { and, eq, gt, isNull, or } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { companies, jobs, machines } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { findThisMachine } from '../network/store.js';
import { operationsResponder } from '../nodes/machine-low-signal.js';
import { weakForCommits } from './path.js';

/* Operations hears when no copy of the company's data can surely take the server by itself over its path: copies hold
   every table, and each reaches the server over a path too weak for commits to wait on. Commits wait on such a copy
   once it has kept pace, and stop once it stops answering, or keeps them waiting while it takes little. Once for as
   long as that lasts: until a copy over another path holds every table again. */

const WEEK_MS = 7 * 24 * 60 * 60_000;
/* By company: true once Operations was told, false once a copy could take the server again; unknown since this server
   started. */
const told = new WeakMap<Ctx, Map<string, boolean>>();

type Copy = { id: string; hostname: string; linkMbps: number | null; linkRttMs: number | null };

/* The copies that hold every table, on machines other than the one this app runs on. */
async function wholeCopies(ctx: Ctx, companyId: string): Promise<Copy[]> {
  const own = (await findThisMachine(ctx.db, ctx.config))?.id;
  const rows = await ctx.db
    .select({ id: machines.id, hostname: machines.hostname, linkMbps: machines.linkMbps, linkRttMs: machines.linkRttMs })
    .from(machines)
    .where(and(eq(machines.companyId, companyId), eq(machines.role, 'data'), eq(machines.copyState, 'ready'), isNull(machines.revokedAt)))
    .orderBy(machines.createdAt, machines.id);
  return rows.filter(row => row.id !== own);
}

/* A machine's name is its own text, which its owner sets when joining: only a plain host name goes into words, else
   the machine goes by its id (#2258). */
const HOST_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$/;
const plainName = (copy: Copy): string | null => (HOST_NAME.test(copy.hostname) ? copy.hostname : null);

const hostsOf = (copies: Copy[], noName: string): string => copies.map(copy => plainName(copy) ?? noName).join(', ');

function wordsOf(copies: Copy[]): string {
  const named = copies.map(copy => (plainName(copy) === null ? copy.id : `${copy.hostname} (${copy.id})`)).join(', ');
  return (
    `Hornhoof: no copy of the company's database can surely take the server by itself now. Whole copies are on ${named}, and the connection to each is measured too slow or too late. ` +
    'The server waits on such a copy with every change once it has kept pace, and stops waiting once it stops answering or keeps changes waiting while it takes little; if the server stops then, nothing takes over until a person says so. ' +
    'Look at these connections with your Operations tools; a copy is sure to take over again once its connection is measured fast enough.'
  );
}

/* Whether these words went out within the last week, so a server that starts anew does not repeat them. A turn that was
   sent keeps them as what was asked, aside from the prompt written for its program. */
async function saidLately(ctx: Ctx, companyId: string, words: string): Promise<boolean> {
  const since = new Date(ctx.clock() - WEEK_MS);
  const [found] = await ctx.db
    .select(idOnly(jobs))
    .from(jobs)
    .where(and(eq(jobs.companyId, companyId), gt(jobs.createdAt, since), or(eq(jobs.requestedPrompt, words), eq(jobs.prompt, words))))
    .limit(1);
  return Boolean(found);
}

/* True once Operations has these words; false while nobody there can hear them. */
async function signalOperations(ctx: Ctx, companyId: string, copies: Copy[]): Promise<boolean> {
  const prompt = wordsOf(copies);
  const responder = await operationsResponder(ctx, companyId);
  if (!responder) return false;
  await onAgent(ctx, responder.id, () =>
    insertTurn(ctx, {
      companyId,
      agentId: responder.id,
      prompt,
      createdBy: null,
      message: { personId: null, text: prompt, notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.noTakeover(hostsOf(copies, words.notices.machineNoName))) } },
    }),
  );
  await pump(ctx, responder.id);
  return true;
}

async function look(ctx: Ctx, companyId: string, known: Map<string, boolean>): Promise<void> {
  const copies = await wholeCopies(ctx, companyId);
  if (copies.some(copy => !weakForCommits(copy))) return void known.set(companyId, false);
  /* While no copy is whole, as one that is made again, nothing changes: the spell goes on. */
  if (copies.length === 0 || known.get(companyId) === true) return;
  if (known.get(companyId) === undefined && (await saidLately(ctx, companyId, wordsOf(copies)))) return void known.set(companyId, true);
  if (await signalOperations(ctx, companyId, copies)) known.set(companyId, true);
}

export async function tellOfNoTakeover(ctx: Ctx): Promise<void> {
  const known = told.get(ctx) ?? new Map<string, boolean>();
  told.set(ctx, known);
  for (const { id } of await ctx.db.select(idOnly(companies)).from(companies)) await look(ctx, id, known);
}
