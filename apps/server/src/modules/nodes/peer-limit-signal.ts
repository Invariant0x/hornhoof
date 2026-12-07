import { and, eq, gte, inArray, isNull, sql } from 'drizzle-orm';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { jobs, machines } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import {
  MAX_SESSIONS_PER_MACHINE,
  MAX_STREAMS_PER_SESSION,
  MAX_UNREAD_BYTES_PER_MACHINE,
  PEER_LIMIT_KINDS,
  PEER_LIMIT_REFUSED_MAX,
  type PeerLimitKind,
} from '../../net/peer-server.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { operationsResponder } from './machine-low-signal.js';
import { MACHINE_TURNS_A_DAY } from './service-signal.js';

/* Operations hears once per episode when a certified machine of the company hits a per-machine HTTP/2 session, stream
   or unread-byte limit at the leading data server (#2416). Only the leading keeper's own report is trusted. */

const DAY_MS = 86_400_000;
const MIB = 1024 * 1024;
const HOST_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$/;
const SIGNAL_PREFIX = 'Hornhoof: peer HTTP/2 limit ';

const told = new WeakMap<object, Set<string>>();

export const PeerLimitReport = z.object({
  machine: z.uuid(),
  since: z.iso.datetime(),
  kinds: z.array(z.enum(PEER_LIMIT_KINDS)).min(1).max(PEER_LIMIT_KINDS.length),
  refused: z.number().int().min(1).max(PEER_LIMIT_REFUSED_MAX),
});
export type PeerLimitReport = z.infer<typeof PeerLimitReport>;
const EPISODES_MAX = 64;
/* Each episode on its own: one a report cannot carry, as from a build that counts no ceiling, leaves the others to be
   heard, and at most so many are. */
export const PeerLimitEpisodes = z
  .array(z.unknown())
  .transform(items => items.flatMap(item => {
    const episode = PeerLimitReport.safeParse(item);
    return episode.success ? [episode.data] : [];
  }).slice(0, EPISODES_MAX));

const KIND_WORDS: Record<PeerLimitKind, string> = {
  sessions: `concurrent HTTP/2 sessions (${MAX_SESSIONS_PER_MACHINE} per machine)`,
  streams: `concurrent HTTP/2 streams (${MAX_STREAMS_PER_SESSION} per session)`,
  unread: `unread HTTP/2 stream data (${Math.round(MAX_UNREAD_BYTES_PER_MACHINE / MIB)} MiB per machine)`,
};

type MachineInfo = { id: string; hostname: string };

function signalOf(machineId: string, episode: PeerLimitReport): { start: string; rest: string } {
  const start = `${SIGNAL_PREFIX}reached since ${episode.since} on machine ${machineId}.`;
  const hit = [...new Set(episode.kinds)].map(kind => KIND_WORDS[kind]).join(', ');
  const rest =
    `The data server refused or shed ${episode.refused} excess request(s) after hitting ${hit} while keeping live connections open. ` +
    `Inspect the machine with your Operations tools for stuck readers, runaway retry loops or abusive traffic.`;
  return { start, rest };
}

async function sentBefore(ctx: Ctx, companyId: string, agentId: string, start: string): Promise<boolean> {
  const [job] = await ctx.db
    .select(idOnly(jobs))
    .from(jobs)
    .where(
      and(
        eq(jobs.companyId, companyId),
        eq(jobs.agentId, agentId),
        isNull(jobs.createdBy),
        sql`starts_with(coalesce(${jobs.requestedPrompt}, ${jobs.prompt}), ${start})`,
      ),
    )
    .limit(1);
  return Boolean(job);
}

async function toldToday(ctx: Ctx, companyId: string, agentId: string, machineId: string): Promise<number> {
  const prompt = sql`coalesce(${jobs.requestedPrompt}, ${jobs.prompt})`;
  const [row] = await ctx.db
    .select({ count: sql<number>`count(*)::int` })
    .from(jobs)
    .where(
      and(
        eq(jobs.companyId, companyId),
        eq(jobs.agentId, agentId),
        gte(jobs.createdAt, new Date(ctx.clock() - DAY_MS)),
        sql`starts_with(${prompt}, ${SIGNAL_PREFIX})`,
        sql`strpos(${prompt}, ${`on machine ${machineId}.`}) > 0`,
      ),
    );
  return row?.count ?? 0;
}

async function tellOne(
  ctx: Ctx,
  companyId: string,
  responderId: string,
  row: MachineInfo,
  signal: { start: string; rest: string },
  heard: Set<string>,
): Promise<boolean> {
  if (!(await sentBefore(ctx, companyId, responderId, signal.start))) {
    if ((await toldToday(ctx, companyId, responderId, row.id)) >= MACHINE_TURNS_A_DAY) return false;
    const prompt = `${signal.start} ${signal.rest}`;
    await insertTurn(ctx, {
      companyId,
      agentId: responderId,
      prompt,
      createdBy: null,
      message: {
        personId: null,
        text: prompt,
        notification: {
          source: 'machine',
          tasks: [],
          detail: saying(words =>
            words.notices.peerLimit(HOST_NAME.test(row.hostname) ? row.hostname : words.notices.machineNoName),
          ),
        },
      },
    });
  }
  heard.add(signal.start);
  return true;
}

export async function tellOfPeerLimits(ctx: Ctx, companyId: string, episodes: PeerLimitReport[] = []): Promise<void> {
  if (episodes.length === 0) return;
  const heard = told.get(ctx) ?? new Set<string>();
  told.set(ctx, heard);
  const pending = episodes
    .map(episode => ({ episode, signal: signalOf(episode.machine, episode) }))
    .filter(item => !heard.has(item.signal.start));
  if (pending.length === 0) return;
  const ids = [...new Set(pending.map(item => item.episode.machine))];
  const rows = await ctx.db
    .select({ id: machines.id, hostname: machines.hostname })
    .from(machines)
    .where(and(eq(machines.companyId, companyId), inArray(machines.id, ids), isNull(machines.revokedAt)));
  const byId = new Map(rows.map(row => [row.id, row]));
  const known = pending.filter(item => byId.has(item.episode.machine));
  if (known.length === 0) return;
  const responder = await operationsResponder(ctx, companyId);
  if (!responder) return;
  for (const { episode, signal } of known) {
    const row = byId.get(episode.machine)!;
    await onAgent(ctx, responder.id, () => tellOne(ctx, companyId, responder.id, row, signal, heard));
  }
  await pump(ctx, responder.id);
}
