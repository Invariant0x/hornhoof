import { randomUUID } from 'node:crypto';
import { closeSync, constants, linkSync, openSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync, writeSync, type Stats } from 'node:fs';
import { basename, join } from 'node:path';
import { DISK_BUDGETS, type Admission, type DiskWeight } from '@hornhoof/protocol';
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
const Entry = z.object({
  id: z.string().min(1).max(64),
  installation: z.string().min(1).max(128),
  companyId: z.string().max(64).nullable(),
  kind: z.string().min(1).max(64),
  bytes: Bytes,
  weight: Weight,
  at: z.iso.datetime(),
  leaseUntil: z.iso.datetime(),
});
const State = z.object({
  limitBytes: Bytes.refine(bytes => (DISK_BUDGETS as readonly number[]).includes(bytes)),
  hostReserveBytes: Bytes.nullable(),
  entries: z.array(Entry).max(10_000),
  held: z.object({ turn: Codes, light: Codes, heavy: Codes }),
  /* What each node took of the budget at its last pass, and the Docker part all of them share once, under a lease. */
  usage: z.record(z.string().min(1).max(160), z.object({ bytes: Bytes, until: z.iso.datetime() })).refine(parts => Object.keys(parts).length <= 1_000).default({}),
});

export type LedgerEntry = z.infer<typeof Entry>;
export type LedgerState = z.infer<typeof State>;
/* What admission is asked with: the budget, the reserve the owner set (null: worked out from the host), what every node
   takes now and what is let in and not written yet, and what stopped the last write of the same weight. */
export type Book = { limitBytes: number; hostReserveBytes: number | null; usedBytes: number; reservedBytes: number; held: string[] };
export type Ask = Omit<LedgerEntry, 'id' | 'at' | 'leaseUntil'>;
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
const empty = (): LedgerState => ({ limitBytes: DEFAULT_BUDGET, hostReserveBytes: null, entries: [], held: { turn: [], light: [], heavy: [] }, usage: {} });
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
     never holds back every heavy check. */
  allocate(ask: Ask, admit: (book: Book, bytes: number) => Admission | Promise<Admission>): Promise<{ id: string | null; admission: Admission }> {
    return this.locked<{ id: string | null; admission: Admission }>(async state => {
      const reservedBytes = state.entries.reduce((sum, entry) => sum + entry.bytes, 0);
      const usedBytes = Object.values(state.usage).reduce((sum, part) => sum + part.bytes, 0);
      const admission = await admit({ limitBytes: state.limitBytes, hostReserveBytes: state.hostReserveBytes, usedBytes, reservedBytes, held: state.held[ask.weight] }, ask.bytes);
      if (admission.status === 'stopped') return { result: { id: null, admission } };
      const now = this.now();
      const entry: LedgerEntry = { ...ask, id: randomUUID(), at: now.toISOString(), leaseUntil: this.leaseFrom(now) };
      return { next: { ...state, entries: [...state.entries, entry] }, result: { id: entry.id, admission } };
    });
  }

  /* A pass of a node's disk care: what the node takes of the budget now, and Docker's build cache, kept under a lease; what
     each weight of work may start, given what all nodes take and have let in; and what stopped each, kept for the next. */
  pass(node: string, usage: { ownBytes: number; dockerBytes?: number }, decide: (book: PassBook) => Admissions): Promise<{ book: PassBook; admission: Admissions }> {
    return this.locked(state => {
      const until = this.leaseFrom(this.now());
      const taken = { ...state.usage, [`node:${node}`]: { bytes: usage.ownBytes, until }, ...(usage.dockerBytes === undefined ? {} : { [DOCKER_USAGE]: { bytes: usage.dockerBytes, until } }) };
      const book: PassBook = {
        limitBytes: state.limitBytes,
        hostReserveBytes: state.hostReserveBytes,
        usedBytes: Object.values(taken).reduce((sum, part) => sum + part.bytes, 0),
        reservedBytes: state.entries.reduce((sum, entry) => sum + entry.bytes, 0),
        held: state.held,
      };
      const admission = decide(book);
      const held = Object.fromEntries((['turn', 'light', 'heavy'] as const).map(weight => [weight, admission[weight].reasons.filter(r => r.effect === 'stop').map(r => r.code)])) as Record<DiskWeight, string[]>;
      return { next: { ...state, usage: taken, held }, result: { book, admission } };
    });
  }

  /* The write was done or given up: what it takes now shows in the next measure. */
  release(id: string): Promise<void> {
    return this.locked(state => ({ next: { ...state, entries: state.entries.filter(entry => entry.id !== id) }, result: undefined }));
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
    const now = this.now().getTime();
    const usage = Object.fromEntries(Object.entries(parsed.data.usage).filter(([, part]) => Date.parse(part.until) > now));
    return { ...parsed.data, usage, entries: parsed.data.entries.filter(entry => Date.parse(entry.leaseUntil) > now) };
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
