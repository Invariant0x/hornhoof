import { randomUUID } from 'node:crypto';
import { closeSync, constants, linkSync, openSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync, writeSync, type Stats } from 'node:fs';
import { basename, join } from 'node:path';
import { DISK_BUDGETS, DISK_BUDGET_DEFAULT_BYTES, DiskBudgetBytes, type Admission, type DiskWeight } from '@hornhoof/protocol';
import { z } from 'zod';

/* The machine's one book of disk allocations (#2374), in the hornhoof-disk volume every node and updater of every
   installation on the machine mounts: what was let in and not written yet, under a lease, and what each node takes. Each
   company on the machine has a budget of its own and is counted against it alone (#2488); the computer's reserve is one for
   all.
   The book's file is what a node of 0.47.0 reads and writes whole, and it takes any key it does not know away and any budget
   but 10 or 20 GB for a broken book, which it puts aside and starts again from nothing. So that file keeps only what 0.47.0
   knows, and what is new lives in a file beside it that 0.47.0 never touches: the budgets companies chose, and what stopped
   their last write. Both are read and written under the one lock, which both builds take alike. */
export const DISK_LEDGER_FILE = 'disk-ledger.json';
export const DISK_BUDGETS_FILE = 'disk-budgets.json';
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
/* The book as 0.47.0 writes it, whose limit every build still reads: the budget of a company that chose none, 10 or 20 GB. */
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
});

const Group = z.string().min(1).max(160);
const Held = z.object({ turn: Codes, light: Codes, heavy: Codes });
const MAX_GROUPS = 1_000;
/* What only this build knows: the budget each company chose, in whole bytes, and what stopped the last write of each weight
   of each company, which lets it in again only with a tenth to spare. */
const Budgets = z.object({
  limits: z.record(Group, DiskBudgetBytes).refine(limits => Object.keys(limits).length <= MAX_GROUPS).default({}),
  held: z.record(Group, Held).refine(held => Object.keys(held).length <= MAX_GROUPS).default({}),
});

export type LedgerEntry = z.infer<typeof Entry>;
type Held = z.infer<typeof Held>;
/* limitBytes: the budget of a company that chose none. limits: the budgets companies chose. heldBy: what stopped each
   company's last write of each weight; held, which 0.47.0 keeps for the machine as a whole, is left as it is. */
export type LedgerState = z.output<typeof State> & { limits: Record<string, number>; heldBy: Record<string, Held> };
/* Whether a node walks its folders now: its turn, the turn of another while this node reads the book, or, for a walk out
   of turn, the walk of another that still runs. */
export type PassClaim = 'walk' | 'read' | 'busy';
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
/* The owner's word on a company's budget and the machine's reserve: a field left out stays as it is, null puts its default
   back. group: the company whose budget it is (groupOf). */
export type BudgetChange = { group: string; limitBytes?: number | null | undefined; hostReserveBytes?: number | null | undefined };
/* The key of the part of the budget Docker's build cache takes, which every node of the machine sees the same. */
const DOCKER_USAGE = 'docker';
/* Whose share a part of the book is: a company's, by its id, or one node's own where it does not know its company yet. */
export const groupOf = (company: string | null, node: string): string => company ?? `node:${node}`;
const usageKey = (company: string | null, node: string): string => (company ? `company:${company}/node:${node}` : `node:${node}`);
/* The company or node a usage line is of; none for Docker's build cache, which every company of the machine shares and each
   counts whole, as it did before there were budgets of companies. */
function usageGroup(key: string): string | null {
  if (key === DOCKER_USAGE) return null;
  return key.startsWith('company:') ? key.slice('company:'.length, key.indexOf('/')) : key;
}
/* A line of this node, whichever way it was keyed before it knew its company. */
const isNodeLine = (key: string, node: string): boolean => key === `node:${node}` || key.endsWith(`/node:${node}`);
/* A write let in before there were companies in the book names none: it is its node's. */
const entryGroup = (entry: LedgerEntry): string => groupOf(entry.companyId, entry.installation);
type Options = { dir: string; now?: () => Date; leaseMs?: number; staleLockMs?: number; waitMs?: number; log?: (line: string) => void };
type Step<T> = { next?: LedgerState; result: T };

const DEFAULT_BUDGET = DISK_BUDGET_DEFAULT_BYTES;
const noneHeld = (): Held => ({ turn: [], light: [], heavy: [] });
const empty = (): LedgerState => ({ limitBytes: DEFAULT_BUDGET, hostReserveBytes: null, entries: [], held: noneHeld(), usage: {}, pass: null, passes: {}, limits: {}, heldBy: {} });

/* What a company takes of its budget: its nodes' lines and Docker's build cache, and what is let in for it and not written. */
function shareOf(state: Pick<LedgerState, 'usage' | 'entries'>, group: string): { usedBytes: number; reservedBytes: number } {
  const usedBytes = Object.entries(state.usage).reduce((sum, [key, part]) => {
    const owner = usageGroup(key);
    return owner === null || owner === group ? sum + part.bytes : sum;
  }, 0);
  const reservedBytes = state.entries.reduce((sum, entry) => (entryGroup(entry) === group ? sum + entry.bytes : sum), 0);
  return { usedBytes, reservedBytes };
}
/* A company's own entry only, never what every object has under a name such as constructor. */
const own = <T>(record: Record<string, T>, key: string): T | undefined => (Object.hasOwn(record, key) ? record[key] : undefined);
const limitOf = (state: Pick<LedgerState, 'limits' | 'limitBytes'>, group: string): number => own(state.limits, group) ?? state.limitBytes;
const heldOf = (state: Pick<LedgerState, 'heldBy'>, group: string): Held => own(state.heldBy, group) ?? noneHeld();
/* What stopped the last write is kept only for companies and nodes that take part in the book now, so it does not grow. */
function keepLive(heldBy: Record<string, Held>, usage: LedgerState['usage'], entries: LedgerEntry[]): Record<string, Held> {
  const live = new Set([...Object.keys(usage).map(usageGroup), ...entries.map(entryGroup)]);
  return Object.fromEntries(Object.entries(heldBy).filter(([group]) => live.has(group)));
}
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
  private readonly budgets: string;
  private readonly lock: string;
  /* The text of the budgets' file as the last read found it, so a write that changes nothing of it leaves it alone. */
  private budgetsText: string | null = null;

  constructor(private readonly options: Options) {
    this.file = join(options.dir, DISK_LEDGER_FILE);
    this.budgets = join(options.dir, DISK_BUDGETS_FILE);
    this.lock = `${this.file}.lock`;
  }

  /* The book as it stands, without what a lease no longer holds. */
  read(): Promise<LedgerState> {
    return this.locked(state => ({ result: state }));
  }

  /* Lets a write in when admission does, given what is let in already for its company and what the last pass held, and keeps
     it under a lease. A write that does not fit only waits: what holds the machine's work, the passes alone say, so one
     check's room never holds back every heavy check. */
  allocate(ask: Ask, admit: (book: Book, bytes: number) => Admission | Promise<Admission>): Promise<{ id: string | null; admission: Admission }> {
    return this.locked<{ id: string | null; admission: Admission }>(async state => {
      const group = groupOf(ask.companyId, ask.installation);
      const admission = await admit({ limitBytes: limitOf(state, group), hostReserveBytes: state.hostReserveBytes, ...shareOf(state, group), held: heldOf(state, group)[ask.weight] }, ask.bytes);
      if (admission.status === 'stopped') return { result: { id: null, admission } };
      const now = this.now();
      const entry: LedgerEntry = { ...ask, id: randomUUID(), at: now.toISOString(), leaseUntil: this.leaseFrom(now) };
      return { next: { ...state, entries: [...state.entries, entry] }, result: { id: entry.id, admission } };
    });
  }

  /* A pass of a node's disk care: what the node takes of its company's budget now, and Docker's build cache, kept under a
     lease; what each weight of work may start, given what its company's nodes take and have let in; and what stopped each,
     kept for the next. Another company's nodes never count. A write of the node that ended stays let in until a pass that
     began after it measures the node's folders (#2393, F2). */
  pass(who: { node: string; company: string | null }, usage: Usage, decide: (book: PassBook) => Admissions): Promise<{ book: PassBook; admission: Admissions }> {
    return this.locked(state => {
      const until = this.leaseFrom(this.now());
      const group = groupOf(who.company, who.node);
      const others = Object.fromEntries(Object.entries(state.usage).filter(([key]) => !isNodeLine(key, who.node)));
      const taken = { ...others, [usageKey(who.company, who.node)]: { bytes: usage.ownBytes, until }, ...(usage.dockerBytes === undefined ? {} : { [DOCKER_USAGE]: { bytes: usage.dockerBytes, until } }) };
      const entries = heldAfter(state.entries, who.node, usage.measuredFrom, until);
      const book: PassBook = { limitBytes: limitOf(state, group), hostReserveBytes: state.hostReserveBytes, ...shareOf({ usage: taken, entries }, group), held: heldOf(state, group) };
      const admission = decide(book);
      const held = Object.fromEntries((['turn', 'light', 'heavy'] as const).map(weight => [weight, admission[weight].reasons.filter(r => r.effect === 'stop').map(r => r.code)])) as Record<DiskWeight, string[]>;
      return { next: { ...state, entries, usage: taken, heldBy: keepLive({ ...state.heldBy, [group]: held }, taken, entries) }, result: { book, admission } };
    });
  }

  /* Whether a node walks its folders now (#2393). In its turn: when no lease of another stands and of the nodes that came for
     their turn within an interval and a half, it took its last longest ago; the lease lasts an interval, so the machine walks
     once in each, and a node that stopped holds the queue no longer. Out of turn, as at its owner's word: once no walk of
     another runs. Either way the turn is written as taken, so a node that stops in its walk goes to the back. */
  claimPass(node: string, { everyMs, force }: { everyMs: number; force: boolean }): Promise<PassClaim> {
    return this.locked(state => {
      const now = this.now().getTime(), passes = cameNow(state.passes, node, now, everyMs), lease = liveLease(state.pass, now, everyMs);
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
      if (othersWalk(liveLease(state.pass, now, everyMs), node)) return { next: { ...state, passes }, result: 'busy' as const };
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

  /* The owner's choice, which every installation reads from here: a company's budget, and the computer's reserve, one for all.
     Only what the owner named changes, read and written under the lock, so a reserve set from one installation outlives a
     budget set from another. ceiling: the most a budget may be for the reserve the machine will keep, which the node judges
     from its disk; a budget above it is refused and nothing changes. */
  async setBudget({ group, limitBytes, hostReserveBytes }: BudgetChange, ceiling?: (hostReserveBytes: number | null) => number): Promise<void> {
    if (typeof limitBytes === 'number' && !DiskBudgetBytes.safeParse(limitBytes).success) throw new Error('A disk budget is a whole number of bytes, at least 10 GB.');
    if (typeof hostReserveBytes === 'number' && !Bytes.safeParse(hostReserveBytes).success) throw new Error('A host reserve is a whole number of bytes.');
    await this.locked(state => {
      const reserve = hostReserveBytes === undefined ? state.hostReserveBytes : hostReserveBytes;
      const most = ceiling?.(reserve);
      if (typeof limitBytes === 'number' && most !== undefined && limitBytes > most) {
        throw new Error(`A disk budget is at most ${Math.floor(most / 1_000_000_000)} GB on this machine: the size of its disk less the computer's reserve.`);
      }
      const rest = Object.fromEntries(Object.entries(state.limits).filter(([key]) => key !== group));
      return {
        next: {
          ...state,
          ...(limitBytes === undefined ? {} : { limits: limitBytes === null ? rest : { ...state.limits, [group]: limitBytes } }),
          ...(hostReserveBytes === undefined ? {} : { hostReserveBytes }),
        },
        result: undefined,
      };
    });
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

  /* The book as it stands: the file 0.47.0 knows, and the budgets beside it. */
  private load(): LedgerState {
    return { ...this.loadBook(), ...this.loadBudgets() };
  }

  private loadBook(): Omit<LedgerState, 'limits' | 'heldBy'> {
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

  /* What only this build knows. A file that cannot be read goes aside, and the companies have their budget by default until
     the owner chooses again; nothing of the book itself is lost with it. */
  private loadBudgets(): Pick<LedgerState, 'limits' | 'heldBy'> {
    this.budgetsText = null;
    let text: string;
    try {
      text = readFileSync(this.budgets, 'utf8');
    } catch (err) {
      if (codeOf(err) === 'ENOENT') return { limits: {}, heldBy: {} };
      throw err;
    }
    let parsed: ReturnType<typeof Budgets.safeParse> | null = null;
    try {
      parsed = Budgets.safeParse(JSON.parse(text));
    } catch {
      parsed = null;
    }
    if (!parsed?.success) {
      const aside = `${this.budgets}.broken-${Date.now()}`;
      renameSync(this.budgets, aside);
      this.options.log?.(`The companies' disk budgets could not be read; each has the budget by default until its owner chooses again, and the broken file stays as ${basename(aside)}.`);
      return { limits: {}, heldBy: {} };
    }
    this.budgetsText = text;
    return { limits: parsed.data.limits, heldBy: parsed.data.held };
  }

  private save(state: LedgerState): void {
    const { limits, heldBy, ...book } = state;
    const budgets = JSON.stringify({ limits, held: heldBy });
    const nothing = this.budgetsText === null && !Object.keys(limits).length && !Object.keys(heldBy).length;
    if (budgets !== this.budgetsText && !nothing) this.write(this.budgets, budgets);
    this.write(this.file, JSON.stringify(book));
  }

  private write(file: string, text: string): void {
    const next = `${file}.${randomUUID()}.next`;
    writeFileSync(next, text, { mode: 0o600 });
    renameSync(next, file);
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

/* The writes of a node that are over without those a pass that began after them measured; the others live as long as the
   node goes on passing. */
function heldAfter(entries: LedgerEntry[], node: string, measuredFrom: Date | undefined, until: string): LedgerEntry[] {
  const from = measuredFrom?.getTime() ?? -Infinity;
  return entries.flatMap(entry => {
    if (entry.installation !== node || !entry.doneAt) return [entry];
    return Date.parse(entry.doneAt) <= from ? [] : [{ ...entry, leaseUntil: until }];
  });
}

/* The lease of a walk that has not run out. A walk's lease ends within an interval by the clock every node on the machine
   reads, so one that ends further off was written by a clock that went back, or by hand, and holds no node: none waits on
   it without end. */
const liveLease = (lease: Lease, now: number, everyMs: number): Lease => {
  const left = lease ? Date.parse(lease.until) - now : 0;
  return lease && left > 0 && left <= everyMs ? lease : null;
};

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
