import { isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { machines, publicLinks } from '../../db/schema.js';
import { only } from '../../db/selections.js';
import type { SavingWait } from '../keeper/led.js';
import { freshState, type UploadFail } from '../keeper/state.js';
import { queryOf } from '../merge/leader.js';
import { findThisMachine } from '../network/store.js';
import { gaveUpOf, savingOf } from './measured.js';
import { candidates } from './order.js';
import { weakForCommits } from './path.js';
import { REPORT_FRESH_MS, unfit, type Unfit } from './qualify.js';

/* A copy this far behind the leader's last pulse is said to be behind, in whole minutes. */
const BEHIND_MS = 60_000;

/* How a machine's copy of the company's data does, as its card says it. */
export type CopyLine =
  | { line: 'making' | 'remaking'; progress: number }
  /* It led, and saves what it did then before its copy is made again. */
  | { line: 'saving'; waiting?: SavingWait; since?: string }
  | { line: 'ready' }
  | { line: 'catching_up' }
  | { line: 'behind'; minutes: number }
  | { line: 'asleep'; since: string | null }
  /* Its keeper tried again and again and gave the copy up, or parked it because copy-state.json cannot be read. */
  | { line: 'stopped'; why: 'disk_full' | 'setup' | 'gave_up' | 'path_slow' | 'path_late' | 'state' | null; since?: string; attempts?: number };

/* A machine's part in holding the company's data. number, why: its place in the order and the key of the words for it,
   as the ranking stored it. pin: the place the CEO gave it by hand, or 'none' when he keeps it from the server. unfit:
   why it cannot take the server. copy: how its copy does; none for the leader. leftAt: when it stopped holding the
   data. led: until when it ran the server, for the machine the server last moved from, once its copy is up to date
   again. slowPath: its copy is whole, over a path too weak for commits to wait on it, and commits do not wait on it now,
   so it cannot take the server by itself. upload: why the company server could not load what the machine gave back, and
   since when, while it takes it no more on the build it runs. */
export type DataView = {
  number: number | null; why: string | null; pin: 'none' | number | null; unfit: Unfit | null; copy: CopyLine | null; leftAt: string | null; led: { until: string } | null; slowPath?: true;
  upload?: { why: UploadFail; since: string };
};

/* Who holds the company: the leader's name, the machines that keep a copy, three while one is handed over, the one
   commits wait for marked, and since when only the leader holds the changes, when copies there were and none is up to
   date now. */
export type CopiesView = { leader: string; copies: { hostname: string; sync: boolean; slowPath?: true }[]; onlySince: string | null };

type Row = typeof machines.$inferSelect;
type Read = { rows: Row[]; leader: Row | null; lines: Map<string, CopyLine>; sync: string | null };

const pinOf = (pin: string | null): DataView['pin'] => (pin === 'none' ? 'none' : pin && /^[1-9][0-9]{0,2}$/.test(pin) ? Number(pin) : null);

/* The lines of a copy that holds every table. */
const WHOLE: ReadonlySet<CopyLine['line']> = new Set<CopyLine['line']>(['ready', 'catching_up', 'behind', 'asleep']);

const slowMark = (row: Row, line: CopyLine | null, sync: string | null): Pick<DataView, 'slowPath'> => (line && WHOLE.has(line.line) && weakForCommits(row) && row.id !== sync ? { slowPath: true } : {});

/* A machine that keeps a copy, as the line of who holds the company names it. */
const listed = (row: Row, { lines, sync }: Read): CopiesView['copies'][number] => ({ hostname: row.hostname, sync: row.id === sync, ...slowMark(row, lines.get(row.id) ?? null, sync) });

/* Every live machine with the line of its copy. A copy is up to date only on the word of the keeper that leads, which
   reads its own Postgres: a word that is old or missing makes none so. */
async function read(ctx: Ctx, now: Date): Promise<Read> {
  const { db, config } = ctx;
  const rows = await db.select().from(machines).where(isNull(machines.revokedAt)).orderBy(machines.serverOrder, machines.createdAt, machines.id);
  const leader = await findThisMachine(db, config);
  const copies = rows.filter(row => row.role === 'data' && row.id !== leader?.id);
  const lines = new Map<string, CopyLine>();
  if (copies.length === 0) return { rows, leader: rows.find(row => row.id === leader?.id) ?? null, lines, sync: null };
  const slots = await ctx.replication.slots();
  const said = freshState(config.controlDir, now.getTime())?.copies ?? [];
  const [pulse] = await queryOf(db)<{ at: Date | string }>('SELECT at FROM net.pulse');
  const pulseAt = pulse ? new Date(pulse.at).getTime() : null;
  for (const row of copies) {
    const state = said.find(copy => copy.name === row.copyName)?.state ?? null;
    lines.set(row.id, lineOf(ctx, row, { now, pulseAt, reads: slots.some(slot => slot.name === row.copyName && slot.pid !== null), state }));
  }
  const sync = copies.find(row => said.some(copy => copy.name === row.copyName && copy.state === 'sync'))?.id ?? null;
  return { rows, leader: rows.find(row => row.id === leader?.id) ?? null, lines, sync };
}

function savingLine(ctx: Ctx, id: string): CopyLine {
  const detail = savingOf(ctx, id);
  return detail ? { line: 'saving', waiting: detail.waiting, since: detail.since } : { line: 'saving' };
}

const STOPPED_WHY = { failed: 'gave_up', slow: 'path_slow', late: 'path_late', state: 'state' } as const;

function stoppedLine(ctx: Ctx, row: Row): CopyLine {
  const gaveUp = gaveUpOf(ctx, row.id);
  if (gaveUp) return { line: 'stopped', why: STOPPED_WHY[gaveUp.why], since: gaveUp.since, attempts: gaveUp.attempts };
  return { line: 'stopped', why: row.copyError === 'disk_full' || row.copyError === 'setup' ? row.copyError : null };
}

function lineOf(ctx: Ctx, row: Row, o: { now: Date; pulseAt: number | null; reads: boolean; state: 'sync' | 'pace' | 'behind' | 'silent' | null }): CopyLine {
  /* A machine that was given the data and has said nothing of a copy yet is at the start of making one. */
  if (row.copyState === null) return { line: 'making', progress: 0 };
  if (row.copyState === 'making' || row.copyState === 'remaking') return { line: row.copyState, progress: row.copyProgress ?? 0 };
  if (row.copyState === 'saving') return savingLine(ctx, row.id);
  if (row.copyState === 'stopped') return stoppedLine(ctx, row);
  const reported = row.reportAt !== null && o.now.getTime() - row.reportAt.getTime() <= REPORT_FRESH_MS;
  if (!o.reads || !reported) return { line: 'asleep', since: row.copyAt?.toISOString() ?? null };
  if (o.state === 'sync' || o.state === 'pace') return { line: 'ready' };
  const behind = o.pulseAt !== null && row.copyAt ? o.pulseAt - row.copyAt.getTime() : 0;
  return behind > BEHIND_MS ? { line: 'behind', minutes: Math.floor(behind / 60_000) } : { line: 'catching_up' };
}

/* Both at once, from one reading, for the tab that shows them together. */
export async function holding(ctx: Ctx, now = new Date()): Promise<{ views: Map<string, DataView>; copies: CopiesView | null }> {
  const all = await read(ctx, now);
  return { views: await viewsOf(ctx, all, now), copies: copiesOf(all) };
}

/* Each live machine's part in holding the data, by its id. */
export async function dataViews(ctx: Ctx, now = new Date()): Promise<Map<string, DataView>> {
  return viewsOf(ctx, await read(ctx, now), now);
}

async function viewsOf(ctx: Ctx, { rows, lines, sync }: Read, now: Date): Promise<Map<string, DataView>> {
  const { db } = ctx;
  const [link] = await db.select(only(publicLinks, 'name')).from(publicLinks).limit(1);
  const fit = { link: Boolean(link) };
  const byId = new Map((await candidates(db, now, { shares: false })).map(candidate => [candidate.id, candidate]));
  const parts: ViewParts = { fit, byId, lines, sync, old: await oldLeader(ctx), unloaded: unloadedOf(ctx, now) };
  return new Map(rows.map(row => [row.id, viewOf(row, parts)]));
}

type ViewParts = {
  fit: { link: boolean };
  byId: Map<string, Awaited<ReturnType<typeof candidates>>[number]>;
  lines: Read['lines'];
  sync: string | null;
  old: OldLeader;
  unloaded: Map<string, { why: UploadFail; since: string }>;
};

/* The uploads the keeper that leads could not load, as it says it, by the machine's network id: a keeper that stopped
   speaking says nothing. */
function unloadedOf(ctx: Ctx, now: Date): ViewParts['unloaded'] {
  return new Map((freshState(ctx.config.controlDir, now.getTime())?.uploads ?? []).map(one => [one.machine, { why: one.why, since: one.since }]));
}

/* A machine with a place needs no reason; any other says the first thing that keeps it from holding a copy, one that
   holds the data too, so no card shows a dash with nothing said of it. */
function viewOf(row: Row, parts: ViewParts): DataView {
  const candidate = parts.byId.get(row.id);
  const reason = row.serverOrder === null && candidate ? unfit(candidate, parts.fit) : null;
  const upload = row.networkId ? parts.unloaded.get(row.networkId) : undefined;
  const line = parts.lines.get(row.id) ?? null;
  return { number: row.serverOrder, why: row.serverWhy, pin: pinOf(row.serverPin), unfit: reason, copy: line, leftAt: row.dataLeftAt?.toISOString() ?? null, led: ledOf(row, line, parts.old), ...slowMark(row, line, parts.sync), ...(upload ? { upload } : {}) };
}

type OldLeader = { machine: string; at: Date; until: Date } | null;

/* The machine the server last moved from, when it moved, and until when that machine ran it: the last time it was
   heard, when the server was taken from it, else the move itself. */
async function oldLeader(ctx: Ctx): Promise<OldLeader> {
  const [newest] = await queryOf(ctx.db)<{ machine: string; at: Date | string; heard: Date | string | null }>(
    'SELECT from_machine_id::text AS machine, at, heard_at AS heard FROM net.handovers ORDER BY at DESC, id DESC LIMIT 1',
  );
  return newest ? { machine: newest.machine, at: new Date(newest.at), until: new Date(newest.heard ?? newest.at) } : null;
}

/* Said only while the copy that machine finished after the move is up to date, on the word of the keeper that leads:
   until then, and whenever it sleeps or lags, its card says what its copy does. */
function ledOf(row: Row, line: CopyLine | null, old: OldLeader): DataView['led'] {
  if (!old || old.machine !== row.id || line?.line !== 'ready' || !row.copyAt || row.copyAt <= old.at) return null;
  return { until: old.until.toISOString() };
}

/* The tab's line of who holds the company; null while no machine keeps a copy. */
export async function copiesView(ctx: Ctx, now = new Date()): Promise<CopiesView | null> {
  return copiesOf(await read(ctx, now));
}

function copiesOf(all: Read): CopiesView | null {
  const { rows, leader, lines } = all;
  const copies = rows.filter(row => lines.has(row.id));
  if (!leader || copies.length === 0) return null;
  const had = copies.filter(row => row.copyAt !== null);
  const none = had.length > 0 && !copies.some(row => lines.get(row.id)?.line === 'ready');
  const newest = had.reduce<Date | null>((a, row) => (!a || row.copyAt! > a ? row.copyAt : a), null);
  return { leader: leader.hostname, copies: copies.map(row => listed(row, all)), onlySince: none ? (newest?.toISOString() ?? null) : null };
}
