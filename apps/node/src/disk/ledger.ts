import { randomUUID } from 'node:crypto';
import { closeSync, constants, linkSync, openSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync, writeSync, type Stats } from 'node:fs';
import { basename, join } from 'node:path';
import { DISK_BUDGETS, DISK_MEASURE_VALID_MS, type Admission, type DiskWeight } from '@hornhoof/protocol';
import { z } from 'zod';

/* The machine's one book of disk allocations (#2374), in the hornhoof-disk volume every node and updater of every
   installation on the machine mounts: what was let in and not written yet, under a lease, the budget the owner chose, and
   what stopped the last write of each weight. */
export const DISK_LEDGER_FILE = 'disk-ledger.json';
/* How long a write let in counts before it must be renewed: a node that stopped or restarted holds no bytes for longer. */
export const DISK_LEASE_MS = 30 * 60_000;
/* A lock older than this was left by a process that stopped inside the few milliseconds it holds one. */
const STALE_LOCK_MS = 30_000;
const WAIT_MS = 10_000;
const STEP_MS = 5;

const Bytes = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const Weight = z.enum(['turn', 'light', 'heavy']);
const Codes = z.array(z.string().max(40)).max(10);
/* Whose turn it is to walk its folders on the machine (#2393): the node that holds the lease, until when by the machine's
   clock, and whether its walk is over. */
const PassLease = z.object({ node: z.string().min(1).max(160), until: z.iso.datetime(), done: z.boolean() });
/* When each node last came to the book for its turn, and when it last took one. */
const Passes = z
  .record(z.string().min(1).max(160), z.object({ seen: z.iso.datetime(), walked: z.iso.datetime().nullable() }))
  .refine(nodes => Object.keys(nodes).length <= 1_000);
const Entry = z.object({
  id: z.string().min(1).max(64),
  installation: z.string().min(1).max(128),
  companyId: z.string().max(64).nullable(),
  kind: z.string().min(1).max(64),
  bytes: Bytes,
  weight: Weight,
  at: z.iso.datetime(),
  leaseUntil: z.iso.datetime(),
  /* When the write ended: its bytes stay until a pass of its node, begun after, measures its folders (#2393, F2). */
  doneAt: z.iso.datetime().optional(),
});
/* A write that ended and that a pass of its node measured: the budget counts it no more, as the node's share holds it now,
   but a measure of the computer's or Docker's disk taken before it ended does not see it, so it is kept for as long as such
   a measure counts (#2429). */
const Ended = z.object({ bytes: Bytes, doneAt: z.iso.datetime() });
const EndedList = z.array(Ended).max(10_000);
const State = z.object({
  limitBytes: Bytes.refine(bytes => (DISK_BUDGETS as readonly number[]).includes(bytes)),
  hostReserveBytes: Bytes.nullable(),
  entries: z.array(Entry).max(10_000),
  held: z.object({ turn: Codes, light: Codes, heavy: Codes }),
  /* What each node took of the budget at its last pass, and the Docker part all of them share once, under a lease. */
  usage: z.record(z.string().min(1).max(160), z.object({ bytes: Bytes, until: z.iso.datetime() })).refine(parts => Object.keys(parts).length <= 1_000).default({}),
  /* The turn to walk, read on its own: one no one can read is free, and the book stays (#2393). A book of the release
     before has neither, and that release reads this one, leaving out what it does not know (#86). */
  pass: z.unknown().optional().transform(value => PassLease.safeParse(value).data ?? null),
  passes: z.unknown().optional().transform(value => Passes.safeParse(value).data ?? {}),
  /* Read on its own as well: a book of the release before has none, and one no one can read keeps none. */
  ended: z.unknown().optional().transform(value => EndedList.safeParse(value).data ?? []),
});

export type LedgerEntry = z.infer<typeof Entry>;
export type LedgerState = z.output<typeof State>;
/* Whether a node walks its folders now: its turn, the turn of another while this node reads the book, or, for a walk out
   of turn, the walk of another that still runs. */
export type PassClaim = 'walk' | 'read' | 'busy';
/* A write the book let in, whatever installation it is of: its bytes, and when it ended, null while it goes on. */
export type Write = { bytes: number; doneAt: string | null };
/* What admission is asked with: the budget, the reserve the owner set (null: worked out from the host), what every node
   takes now and what is let in and not written yet, and what stopped the last write of the same weight. */
export type Book = { limitBytes: number; hostReserveBytes: number | null; usedBytes: number; reservedBytes: number; held: string[] };
export type Ask = Omit<LedgerEntry, 'id' | 'at' | 'leaseUntil' | 'doneAt'>;
/* What a node took of the budget at a pass, and when the pass began to measure its folders; a look that measured none of
   them names no time. */
export type Usage = { ownBytes: number; dockerBytes?: number; measuredFrom?: Date | undefined };
/* What a pass decides from: the budget, what every node takes now and what is let in, and what stopped each weight last. */
export type PassBook = { limitBytes: number; hostReserveBytes: number | null; usedBytes: number; reservedBytes: number; held: Record<DiskWeight, string[]> };
export type Admissions = Record<DiskWeight, Admission>;
/* The owner's word on the machine's budget and reserve: a field left out stays as it is, null puts its default back. */
export type BudgetChange = { limitBytes?: number | null | undefined; hostReserveBytes?: number | null | undefined };
/* The key of the part of the budget Docker's build cache takes, which every node of the machine sees the same. */
const DOCKER_USAGE = 'docker';
type Options = { dir: string; now?: () => Date; leaseMs?: number; staleLockMs?: number; waitMs?: number; log?: (line: string) => void };
type Step<T> = { next?: LedgerState; result: T };

const DEFAULT_BUDGET = DISK_BUDGETS[1];
const empty = (): LedgerState => ({ limitBytes: DEFAULT_BUDGET, hostReserveBytes: null, entries: [], held: { turn: [], light: [], heavy: [] }, usage: {}, pass: null, passes: {}, ended: [] });
/* How long before the next tick of its holder a lease of an interval ends, so that tick finds it over. */
const passSlack = (everyMs: number) => Math.min(everyMs / 10, 30_000);
/* How long a node that came to the book for its turn counts as one that takes turns: one interval, so a stopped node
   never stalls the queue for longer than an interval (#2393). */
const aliveFor = (everyMs: number) => everyMs;
/* How long the book keeps a node that came no more. */
const FORGET_MS = 24 * 3600_000;
const codeOf = (err: unknown) => (err as NodeJS.ErrnoException | null)?.code;
const pause = () => new Promise<void>(resolve => setTimeout(resolve, STEP_MS));

/* One book for every installation: each change happens under a lock file only one process can make (O_EXCL), and the
   book is written whole to a new file that takes its place, so a process that stops leaves the old book or the new one. */
export class DiskLedger {
  private readonly file: string;
  private readonly lock: string;

  constructor(private readonly options: Options) {
    this.file = join(options.dir, DISK_LEDGER_FILE);
    this.lock = `${this.file}.lock`;
  }

  /* The book as it stands, without what a lease no longer holds. */
  read(): Promise<LedgerState> {
    return this.locked(state => ({ result: state }));
  }

  /* Lets a write in when admission does, given what is let in already and what the last pass held, and keeps it under a
     lease. A write that does not fit only waits: what holds the machine's work, the passes alone say, so one check's room
     never holds back every heavy check. Admission is also told every write a measure of a disk taken before it may not see
     yet (#2429), all under the lock, so two writes asked at once never both count on the same room. */
  allocate(ask: Ask, admit: (book: Book, bytes: number, writes: Write[]) => Admission | Promise<Admission>): Promise<{ id: string | null; admission: Admission }> {
    return this.locked<{ id: string | null; admission: Admission }>(async state => {
      const reservedBytes = state.entries.reduce((sum, entry) => sum + entry.bytes, 0);
      const usedBytes = Object.values(state.usage).reduce((sum, part) => sum + part.bytes, 0);
      const admission = await admit({ limitBytes: state.limitBytes, hostReserveBytes: state.hostReserveBytes, usedBytes, reservedBytes, held: state.held[ask.weight] }, ask.bytes, writesOf(state));
      if (admission.status === 'stopped') return { result: { id: null, admission } };
      const now = this.now();
      const entry: LedgerEntry = { ...ask, id: randomUUID(), at: now.toISOString(), leaseUntil: this.leaseFrom(now) };
      return { next: { ...state, entries: [...state.entries, entry] }, result: { id: entry.id, admission } };
    });
  }

  /* A pass of a node's disk care: what the node takes of the budget now, and Docker's build cache, kept under a lease; what
     each weight of work may start, given what all nodes take and have let in; and what stopped each, kept for the next. */
  pass(node: string, usage: Usage, decide: (book: PassBook) => Admissions): Promise<{ book: PassBook; admission: Admissions }> {
    return this.locked(state => {
      const until = this.leaseFrom(this.now());
      const taken = { ...state.usage, [`node:${node}`]: { bytes: usage.ownBytes, until }, ...(usage.dockerBytes === undefined ? {} : { [DOCKER_USAGE]: { bytes: usage.dockerBytes, until } }) };
      const entries = heldAfter(state.entries, node, usage.measuredFrom, until);
      const ended = [...state.ended, ...measuredNow(state.entries, entries)];
      const book: PassBook = {
        limitBytes: state.limitBytes,
        hostReserveBytes: state.hostReserveBytes,
        usedBytes: Object.values(taken).reduce((sum, part) => sum + part.bytes, 0),
        reservedBytes: entries.reduce((sum, entry) => sum + entry.bytes, 0),
        held: state.held,
      };
      const admission = decide(book);
      const held = Object.fromEntries((['turn', 'light', 'heavy'] as const).map(weight => [weight, admission[weight].reasons.filter(r => r.effect === 'stop').map(r => r.code)])) as Record<DiskWeight, string[]>;
      return { next: { ...state, entries, usage: taken, held, ended }, result: { book, admission } };
    });
  }

  /* Whether a node walks its folders now (#2393). In its turn: when no lease of another stands and of the nodes that came for
     their turn within an interval and a half, it took its last longest ago; the lease lasts an interval, so the machine walks
     once in each, and a node that stopped holds the queue no longer. Out of turn, as at its owner's word: once no walk of
     another runs. Either way the turn is written as taken, so a node that stops in its walk goes to the back. */
  claimPass(node: string, { everyMs, force }: { everyMs: number; force: boolean }): Promise<PassClaim> {
    return this.locked(state => {
      const now = this.now().getTime(), passes = cameNow(state.passes, node, now, everyMs), lease = liveLease(state.pass, now);
      const waits = force ? othersWalk(lease, node) && 'busy' : notMyTurn(lease, passes, node, now, everyMs) && 'read';
      if (waits) return { next: { ...state, passes }, result: waits };
      const at = new Date(now).toISOString();
      return { next: { ...state, passes: { ...passes, [node]: { seen: at, walked: at } }, pass: leaseOf(node, now, everyMs) }, result: 'walk' as const };
    });
  }

  /* A measure of a node's own folders out of turn, once no walk of another runs (#2393, F2): it holds the lease while it
     measures, as a walk does, and leaves the node's place in the queue of walks as it was. */
  claimMeasure(node: string, everyMs: number): Promise<'walk' | 'busy'> {
    return this.locked(state => {
      const now = this.now().getTime(), passes = cameNow(state.passes, node, now, everyMs);
      if (othersWalk(liveLease(state.pass, now), node)) return { next: { ...state, passes }, result: 'busy' as const };
      return { next: { ...state, passes, pass: leaseOf(node, now, everyMs) }, result: 'walk' as const };
    });
  }

  /* How many writes of a node are over and wait for a pass of it to measure them. */
  heldBy(node: string): Promise<number> {
    return this.locked(state => ({ result: state.entries.filter(entry => entry.installation === node && entry.doneAt).length }));
  }

  /* The walk of a node is over: a walk out of turn of another may go, and the next in turn waits for the lease to end. */
  finishPass(node: string): Promise<void> {
    return this.locked(state => ({ next: state.pass?.node === node ? { ...state, pass: { ...state.pass, done: true } } : state, result: undefined }));
  }

  /* The write was done or given up: what it took, or what it wrote where it knows, stays in the book until a pass of its node
     measures it (#2393, F2), so no other write is let in on room that is gone; a write ended once stays as it ended. */
  release(id: string, writtenBytes?: number): Promise<void> {
    return this.locked(state => {
      const doneAt = this.now().toISOString(), leaseUntil = this.leaseFrom(this.now());
      const ended = (entry: LedgerEntry): LedgerEntry => (entry.id !== id || entry.doneAt ? entry : { ...entry, bytes: writtenBytes ?? entry.bytes, doneAt, leaseUntil });
      return { next: { ...state, entries: state.entries.map(ended) }, result: undefined };
    });
  }

  /* A write still going keeps its bytes for another lease; false once the lease ran out or it was let go. */
  renew(id: string): Promise<boolean> {
    return this.locked(state => {
      if (!state.entries.some(entry => entry.id === id)) return { result: false };
      const leaseUntil = this.leaseFrom(this.now());
      return { next: { ...state, entries: state.entries.map(entry => (entry.id === id ? { ...entry, leaseUntil } : entry)) }, result: true };
    });
  }

  /* The owner's choice for the whole machine, which every installation reads from here: only what the owner named changes,
     read and written under the lock, so a reserve set from one installation outlives a budget set from another. */
  async setBudget({ limitBytes, hostReserveBytes }: BudgetChange): Promise<void> {
    if (typeof limitBytes === 'number' && !(DISK_BUDGETS as readonly number[]).includes(limitBytes)) throw new Error('A disk budget is 10 or 20 GB.');
    if (typeof hostReserveBytes === 'number' && !Bytes.safeParse(hostReserveBytes).success) throw new Error('A host reserve is a whole number of bytes.');
    await this.locked(state => ({
      next: {
        ...state,
        ...(limitBytes === undefined ? {} : { limitBytes: limitBytes ?? DEFAULT_BUDGET }),
        ...(hostReserveBytes === undefined ? {} : { hostReserveBytes }),
      },
      result: undefined,
    }));
  }

  private now(): Date {
    return (this.options.now ?? (() => new Date()))();
  }

  private leaseFrom(now: Date): string {
    return new Date(now.getTime() + (this.options.leaseMs ?? DISK_LEASE_MS)).toISOString();
  }

  private async locked<T>(step: (state: LedgerState) => Step<T> | Promise<Step<T>>): Promise<T> {
    await this.takeLock();
    try {
      const { next, result } = await step(this.load());
      if (next) this.save(next);
      return result;
    } finally {
      try {
        unlinkSync(this.lock);
      } catch (err) {
        if (codeOf(err) !== 'ENOENT') throw err;
      }
    }
  }

  private load(): LedgerState {
    let text: string;
    try {
      text = readFileSync(this.file, 'utf8');
    } catch (err) {
      if (codeOf(err) === 'ENOENT') return empty();
      throw err;
    }
    let parsed: ReturnType<typeof State.safeParse> | null = null;
    try {
      parsed = State.safeParse(JSON.parse(text));
    } catch {
      parsed = null;
    }
    if (!parsed?.success) {
      const aside = `${this.file}.broken-${Date.now()}`;
      renameSync(this.file, aside);
      this.options.log?.(`The disk book could not be read; it starts again with nothing let in, and the broken one stays as ${basename(aside)}.`);
      return empty();
    }
    return current(parsed.data, this.now().getTime());
  }

  private save(state: LedgerState): void {
    const next = `${this.file}.${randomUUID()}.next`;
    writeFileSync(next, JSON.stringify(state), { mode: 0o600 });
    renameSync(next, this.file);
  }

  private async takeLock(): Promise<void> {
    const deadline = Date.now() + (this.options.waitMs ?? WAIT_MS);
    for (;;) {
      try {
        const fd = openSync(this.lock, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, 0o600);
        writeSync(fd, new Date().toISOString());
        closeSync(fd);
        return;
      } catch (err) {
        if (codeOf(err) !== 'EEXIST') throw err;
      }
      if (this.dropStaleLock()) continue;
      if (Date.now() >= deadline) throw new Error('The disk book is locked by another installation or node for too long.');
      await pause();
    }
  }

  /* Moves a stale lock aside and removes it; should another process have put a fresh lock in its place meanwhile, that one
     goes back. Whether the lock is gone now. */
  private dropStaleLock(): boolean {
    let judged: Stats;
    try {
      judged = statSync(this.lock);
    } catch (err) {
      return codeOf(err) === 'ENOENT';
    }
    if (Date.now() - judged.mtimeMs <= (this.options.staleLockMs ?? STALE_LOCK_MS)) return false;
    const aside = `${this.lock}.${randomUUID()}`;
    try {
      renameSync(this.lock, aside);
    } catch (err) {
      return codeOf(err) === 'ENOENT';
    }
    if (statSync(aside).ino !== judged.ino) {
      try {
        linkSync(aside, this.lock);
      } catch {
        /* Yet another process locked the book: its lock stands. */
      }
    }
    unlinkSync(aside);
    this.options.log?.('A lock of the disk book that a stopped process left was taken over.');
    return true;
  }
}

type Walks = LedgerState['passes'];

/* The book without what a lease no longer holds, nor the writes that ended so long ago that no measure from before them
   counts any more (#2429). */
function current(state: LedgerState, now: number): LedgerState {
  const usage = Object.fromEntries(Object.entries(state.usage).filter(([, part]) => Date.parse(part.until) > now));
  const ended = state.ended.filter(write => Date.parse(write.doneAt) + DISK_MEASURE_VALID_MS > now);
  return { ...state, usage, ended, entries: state.entries.filter(entry => Date.parse(entry.leaseUntil) > now) };
}

/* Every write the book let in that a measure of a disk may not see yet: those it holds, going or ended, and those their
   nodes measured, which ended a while ago (#2429). */
const writesOf = (state: LedgerState): Write[] => [...state.entries.map(entry => ({ bytes: entry.bytes, doneAt: entry.doneAt ?? null })), ...state.ended];

/* The ended writes a pass just measured, which leave the book's entries for the list of ended ones (#2429). */
function measuredNow(before: LedgerEntry[], after: LedgerEntry[]): LedgerState['ended'] {
  const kept = new Set(after.map(entry => entry.id));
  return before.flatMap(entry => (entry.doneAt && !kept.has(entry.id) ? [{ bytes: entry.bytes, doneAt: entry.doneAt }] : []));
}

/* The writes of a node that are over without those a pass that began after them measured; the others live as long as the
   node goes on passing. */
function heldAfter(entries: LedgerEntry[], node: string, measuredFrom: Date | undefined, until: string): LedgerEntry[] {
  const from = measuredFrom?.getTime() ?? -Infinity;
  return entries.flatMap(entry => {
    if (entry.installation !== node || !entry.doneAt) return [entry];
    return Date.parse(entry.doneAt) <= from ? [] : [{ ...entry, leaseUntil: until }];
  });
}

/* The lease of a walk that has not run out. */
const liveLease = (lease: Lease, now: number): Lease => (lease && Date.parse(lease.until) > now ? lease : null);

/* A lease of an interval, ending a little before the next tick of its holder. */
const leaseOf = (node: string, now: number, everyMs: number) => ({ node, until: new Date(now + everyMs - passSlack(everyMs)).toISOString(), done: false });
type Lease = LedgerState['pass'];

/* The nodes that came for their turn within a day, without corrupt future timestamps, with this one as it comes now. */
function cameNow(passes: Walks, node: string, now: number, everyMs = FORGET_MS): Walks {
  const maxFuture = passSlack(everyMs);
  const kept: Walks = Object.fromEntries(
    Object.entries(passes).filter(([, seen]) => {
      const age = now - Date.parse(seen.seen);
      return age >= -maxFuture && age < FORGET_MS;
    }),
  );
  return { ...kept, [node]: { seen: new Date(now).toISOString(), walked: kept[node]?.walked ?? null } };
}

/* Whether the walk of another node runs under its lease now. */
const othersWalk = (lease: Lease, node: string): boolean => lease !== null && lease.node !== node && !lease.done;

/* Whether a lease stands, or another node's turn comes first. */
const notMyTurn = (lease: Lease, passes: Walks, node: string, now: number, everyMs: number): boolean => lease !== null || stalestOf(passes, now, everyMs) !== node;

/* Of the nodes that came for their turn within one interval, the one whose last turn is the oldest; one that never
   took any first, and of two alike the first by name. */
function stalestOf(passes: Walks, now: number, everyMs: number): string | undefined {
  const order = (walked: string | null) => (walked === null ? -Infinity : Date.parse(walked));
  const maxFuture = passSlack(everyMs);
  return Object.entries(passes)
    .filter(([, seen]) => {
      const age = now - Date.parse(seen.seen);
      return age >= -maxFuture && age <= aliveFor(everyMs);
    })
    .sort(([a, x], [b, y]) => order(x.walked) - order(y.walked) || a.localeCompare(b))[0]?.[0];
}
