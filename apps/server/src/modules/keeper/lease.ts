import type { LeaseKind, Term } from '../../db/net.js';

export const LEASE_MS = 10_000;
/* A gap over this between two ticks, on either clock, is a tick more than 5 s late: on a disk that writes quickly. */
export const LATE_MS = 6_000;
/* How long one of the keeper's statements may take, on a disk that writes quickly. */
export const QUERY_MS = 2_000;
/* Half a lease: a renewal that cannot commit in that time leaves room for one more before the lease runs out. */
export const QUERY_MAX_MS = LEASE_MS / 2;
/* A second short of a lease, the pause between two ticks: a tick that comes later could not have renewed in time. */
export const LATE_MAX_MS = LEASE_MS - 1_000;
/* The pause between two ticks of the lease. */
export const TICK_MS = 1_000;
/* What a tick keeps in hand for the timers that run it to fire late. */
const TICK_SLACK_MS = 500;
/* The longest any disk gives a renewal of a lease kept past its time, or the wait for a take: with the pause between two
   ticks and the slack, as long as a tick may be late at most. A renewal of a lease that stands waits as long as it stands. */
export const RENEWAL_MAX_MS = LATE_MAX_MS - TICK_MS - TICK_SLACK_MS;
/* The wall clock going back more than this. A smaller step is the clock being corrected, and a tick survives it. */
export const BACK_MS = 1_000;

/* Date.now() and performance.now(). Both are kept because a machine that sleeps stops one and not the other. */
export type Clocks = { wall: number; mono: number };
/* The last renewal that committed, by when it was sent, since a renewal cannot promise more than its send time allows. */
export type Held = { term: Term; kind: LeaseKind; sent: Clocks };
export type LeaseStep =
  | { do: 'take'; kind: LeaseKind; sent: Clocks; term: Term | null }
  | { do: 'fence'; why: string }
  | { do: 'renew'; kind: LeaseKind; endSessions: boolean; sent: Clocks }
  | { do: 'none' };

const secondsToATenth = (ms: number): number => Math.round(ms / 100) / 10;
const within = (ms: number, low: number, high: number): number => Math.min(Math.max(ms, low), high);
const measured = (fsyncP99Ms: number | null): number => (fsyncP99Ms !== null && Number.isFinite(fsyncP99Ms) && fsyncP99Ms > 0 ? fsyncP99Ms : 0);

/* What one of the keeper's statements may take on a disk whose fsync p99 was measured: a renewal commits once, and
   waits for its own fsync and at worst for one under way before it. Never less than on a quick disk, never more than
   half a lease. None measured yet counts as a quick disk. */
export function queryTimeoutMs(fsyncP99Ms: number | null): number {
  return within(2 * measured(fsyncP99Ms), QUERY_MS, QUERY_MAX_MS);
}

/* How late a tick may come on that disk: the keeper's statements go one after another on one connection, so a tick
   may wait for one ahead of its renewal, a new connection after that one gave up, and the renewal itself. Three
   statements at their time, which is the old 6 s on a quick disk, and never a whole lease. */
export function lateTickMs(fsyncP99Ms: number | null): number {
  return within(3 * queryTimeoutMs(fsyncP99Ms), LATE_MS, LATE_MAX_MS);
}

/* What a renewal of a lease kept past its time may take on that disk, from when it is asked until it answers: the wait
   for a statement ahead of it, a new connection and the commit itself, as long as the tick after it still comes in time,
   which is longer than one statement may take. A commit that waits for a busy disk is waited for, not given up and
   started again: what the renewal promises runs from when it was sent, however late it commits. A renewal of a lease
   that stands is waited for as long as the lease stands. */
export function renewalTimeoutMs(fsyncP99Ms: number | null): number {
  return lateTickMs(fsyncP99Ms) - TICK_MS - TICK_SLACK_MS;
}

/* Where the next tick counts its lateness from after the keeper waited on the database: the tick's own time, moved on by
   what its statement waited from when it was asked to when it answered, since a keeper that waits for its own statement
   is not stalled. Only that wait: a stall before the statement went out still shows. No more than the time the statement
   was given, and no more than both clocks passed, so a machine that slept or a clock set back meanwhile still shows. */
export function waitedUntil(since: Clocks, asked: Clocks, answered: Clocks, givenMs: number): Clocks {
  const waited = Math.max(0, Math.min(givenMs, answered.wall - asked.wall, answered.mono - asked.mono));
  /* A wait that is no number moves nothing: else both checks of the next tick would compare with it, and neither would hold. */
  if (!Number.isFinite(waited)) return since;
  return { wall: since.wall + waited, mono: since.mono + waited };
}

/* What was sent then still stands now: either clock alone can end it, since a machine that sleeps stops only one. */
export function withinLease(sent: Clocks, now: Clocks): boolean {
  return now.wall - sent.wall < LEASE_MS && now.mono - sent.mono < LEASE_MS;
}

export function leaseValid(held: Held | null, now: Clocks): boolean {
  return held !== null && withinLease(held.sent, now);
}

function whyTickIsLate(last: Clocks, now: Clocks, lateMs: number): string | null {
  const gap = Math.max(now.mono - last.mono, now.wall - last.wall);
  if (gap > lateMs) return `a tick came ${secondsToATenth(gap)} s after the one before`;
  const back = last.wall - now.wall;
  if (back > BACK_MS) return `the clock went back ${secondsToATenth(back)} s`;
  return null;
}

/* A late tick goes first: it fences a lease that still looks valid, and it names what happened when the lease lapsed
   too. A kept lease has no end by its time. */
function whyFence(held: Held, last: Clocks | null, now: Clocks, lateMs: number, kept: boolean): string | null {
  const late = last === null ? null : whyTickIsLate(last, now, lateMs);
  if (late !== null) return late;
  return kept || leaseValid(held, now) ? null : `no renewal for ${secondsToATenth(LEASE_MS)} s`;
}

/* Whether a statement failed for its time alone: the keeper's own limit, the connect's, or the one Postgres cancels a
   statement at. Such a failure is a database that is slow or stands still, and says nothing of what it holds. */
export function timedOut(err: unknown): boolean {
  const { code, message } = (err ?? {}) as { code?: unknown; message?: unknown };
  return code === '57014' || /timeout/i.test(String(message));
}

type LeaseInputs = {
  now: Clocks;
  last: Clocks | null;
  held: Held | null;
  maintenance: boolean;
  split?: boolean;
  proof?: Clocks | null;
  ended?: string | null;
  entry?: { sent: Clocks; term: Term | null } | null;
  /* How late a tick may come: LATE_MS when left out, and no limit at all where no other machine could lead, as no stall
     here can make two leaders then. */
  lateMs?: number;
  /* The lease is held on past its time: its database did not answer the renewal in time, and no other machine can lead. */
  kept?: boolean;
};

function kindOf(o: LeaseInputs): LeaseKind {
  if (o.maintenance) return 'maintenance';
  return o.split ? 'split' : 'normal';
}

/* Left out, the entry is now under no given term. Null is another thing: nothing lets this keeper lead yet. */
function takeOnEntry(o: LeaseInputs): LeaseStep {
  const entry = o.entry === undefined ? { sent: o.now, term: null } : o.entry;
  return entry === null ? { do: 'none' } : { do: 'take', kind: kindOf(o), sent: entry.sent, term: entry.term };
}

/* A renewal promises 10 s from when its proof went out, so only a proof sent after the last renewal and still within a
   lease gives anything new. The monotonic clock says which came first, since the wall clock can be corrected between the two. */
function renewOnProof(held: Held, o: LeaseInputs): LeaseStep {
  const proof = o.proof === undefined ? o.now : o.proof;
  if (proof === null || proof.mono <= held.sent.mono || !withinLease(proof, o.now)) return { do: 'none' };
  return { do: 'renew', kind: kindOf(o), endSessions: o.maintenance && held.kind !== 'maintenance', sent: proof };
}

/* Left out, proof is now, ended null and entry { sent: now, term: null }, which is plan 3's table. */
export function nextLeaseStep(o: LeaseInputs): LeaseStep {
  if (o.held === null) return takeOnEntry(o);
  const why = o.ended ?? whyFence(o.held, o.last, o.now, o.lateMs ?? LATE_MS, o.kept ?? false);
  return why === null ? renewOnProof(o.held, o) : { do: 'fence', why };
}
