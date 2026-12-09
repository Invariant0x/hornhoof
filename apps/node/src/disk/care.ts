import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { AGENT_FOLDERS, CHECK_DISK_RESERVE_BYTES, CLEANUP_LIST_MAX, DISK_BUDGET_DEFAULT_BYTES, HOST_RESERVE_MIN_BYTES, NODE_DISK_PARTS, TaskStates, admissionWords, admitWrite, budgetCeiling, hostReserve, measured, type Admission, type AdmitInput, type CleanupPlanWire, type CleanupResultWire, type DiskMeasure, type DiskReport, type DiskWeight, type MachineDisk, type NodeMessage } from '@hornhoof/protocol';
import type { ProgramServerMessage } from '@hornhoof/protocol/program-operator';
import { setDiskRecheck, setDiskReserve, suspendCheckSlots } from '../check-queue.js';
import type { JobUser } from '../isolation.js';
import { agentGit } from '../task-copies.js';
import { cleanAgentFolders, NO_AGENT_FOLDERS, planAgentFolders, type AgentFolders, type AgentFoldersDone, type AgentFoldersPlan, type AgentFoldersWord } from './agent-cleanup.js';
import { AgentTurns, copiesRoom, IdleFolders, removerAs } from './agent-folders.js';
import { checkTemp } from './clean.js';
import { NODE_AREAS, NodeCleanup, type NodePlan } from './cleanup-care.js';
import type { CleanupPlan, Skip, SkipReason } from './cleanup-plan.js';
import type { CleanupLive, CleanupResult } from './cleanup-run.js';
import { workingCopies } from './copies.js';
import { readDockerDisk } from './docker.js';
import { readHostDisk, sharedDiskDir } from './host.js';
import { DiskKeeper, type Disk, type LightRoom } from './keeper.js';
import { DiskLedger, groupOf, type Admissions, type BudgetChange, type PassBook } from './ledger.js';
import { testLeftovers } from './leftovers.js';
import { lowPriority } from './low-priority.js';
import { recordings } from './recordings.js';
import { removeOwned } from './runs.js';
import { DISK_GB, diskResume, diskSettings } from './state.js';
import { storeDir } from './store.js';

/* How often a node looks after its disk, and how long after it starts it first does. */
export const DISK_PASS_MS = 10 * 60_000;
const FIRST_PASS_MS = 60_000;
/* The keys new checks are held back by, beside the process groups that clean up after a check: DISK_HOLD holds builds, browser
   runs and the like while Docker's disk is under its threshold; FLOOR_HOLD, below, holds every check while it is under what a
   light check needs (#2083). */
const DISK_HOLD = 0;
/* The keys every check is held back by while the computer's own disk is under its reserve, and heavy ones alone by while
   the machine's budget is spent (#2374). Docker's own disk keeps its hold above, as before. */
const HOST_HOLD = -1;
const BUDGET_HOLD = -2;
/* Every check while Docker's disk is under what a light check needs (#2083), apart from the keys above. */
const FLOOR_HOLD = -3;
const WEIGHTS: DiskWeight[] = ['turn', 'light', 'heavy'];
const RELOOK_MS = 30_000;
/* A check that meets a refusal asks the care to look again, but not oftener than this, so a crowd of them reads the disk once. */
export const SETTLE_MS = 30_000;
/* What a heavy check keeps of its company's budget from before it queues until it ends (#2374). */
export { CHECK_DISK_RESERVE_BYTES };
/* How often a heavy check that does not fit asks the book again, and how often one that runs renews its lease. */
const RESERVE_RETRY_MS = 5_000;
const RENEW_MS = 10 * 60_000;

const waitFor = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    signal?.throwIfAborted();
    const onAbort = () => {
      clearTimeout(timer);
      reject(signal!.reason as Error);
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort, { once: true });
  });

const stopWords = (admission: Admission): string =>
  admission.reasons.filter(r => r.effect === 'stop').map(admissionWords).join(' ');

/* Whether a room refused at once is refused for Docker's disk, among what else, which a look that removes what test runs
   left can mend. */
const lookMends = (got: { waits: boolean; admission: Admission }): boolean =>
  !got.waits && got.admission.reasons.some(r => r.effect === 'stop' && r.code === 'vm_threshold');

/* A stopped heavy check waits only when active reservations caused the stop and releasing them would let its 2 GB fit. */
const waitsForReserved = (input: AdmitInput, admission: Admission): boolean =>
  admission.status === 'stopped' &&
  input.budget.reservedBytes > 0 &&
  admitWrite({ ...input, budget: { ...input.budget, reservedBytes: 0 } }).status !== 'stopped';

/* Bytes as decimal GB with one decimal, without the unit, which the words that use them say once: what is free rounded down,
   what is needed rounded up. */
const tenths = (bytes: number, round: (n: number) => number) => `${round((bytes / DISK_GB) * 10) / 10}`;

/* What a refusal says: the room the machine has and the level the work waits for, which is a tenth above its threshold from
   the moment it is low, in one unit said once, and what goes on. Null while it has room. */
function lack(room: Pick<DiskReport, 'free' | 'threshold' | 'low'> | null, how: string, work: string, after: string): string | null {
  return room?.low ? `This machine is ${how}: it has ${tenths(room.free, Math.floor)} of the ${tenths(diskResume(room.threshold), Math.ceil)} GB free that ${work} wait for. ${after}` : null;
}

/* The reserve the computer's own disk keeps: the owner's, never more than half the disk, so no word in the shared book holds
   every installation on the computer back for good (#2374); else a twentieth of the disk, at least 15 GB. */
function reserveOf(book: Pick<PassBook, 'hostReserveBytes'>, host: DiskMeasure): number {
  if (book.hostReserveBytes === null) return host.totalBytes ? hostReserve(host.totalBytes) : HOST_RESERVE_MIN_BYTES;
  return host.totalBytes ? Math.min(book.hostReserveBytes, Math.floor(host.totalBytes / 2)) : book.hostReserveBytes;
}

/* What each weight of work may start, from the machine's book, both measured areas and the threshold of Docker's disk. */
function decide(book: PassBook, host: DiskMeasure, dockerVm: DiskMeasure, vmThresholdBytes: number, now: Date): { admission: Admissions; hostReserveBytes: number } {
  const hostReserveBytes = reserveOf(book, host);
  const admit = (weight: DiskWeight): Admission =>
    admitWrite({ budget: { limitBytes: book.limitBytes, usedBytes: book.usedBytes, reservedBytes: book.reservedBytes }, host, dockerVm, hostReserveBytes, vmThresholdBytes, request: { bytes: 0, weight }, held: book.held[weight], now });
  return { admission: Object.fromEntries(WEIGHTS.map(weight => [weight, admit(weight)])) as Admissions, hostReserveBytes };
}

/* What holds checks back by the machine's disk apart from Docker's, which its own hold says: every check, and heavy ones
   alone, each the words of its reasons. */
function holds(machine: MachineDisk | undefined): { every: string | null; heavy: string | null } {
  const words = (admission: Admission, leave: Set<string>) => {
    const said = admission.reasons.filter(r => r.effect === 'stop' && r.code !== 'vm_threshold' && !leave.has(r.code));
    return said.length ? said.map(admissionWords).join(' ') : null;
  };
  if (!machine) return { every: null, heavy: null };
  const light = machine.admission.light;
  const every = words(light, new Set());
  return { every, heavy: words(machine.admission.heavy, new Set(light.reasons.filter(r => r.effect === 'stop').map(r => r.code))) };
}

/* Why the node takes no new heavy work now, or null while it has room. Light checks go on unless the room is below what they
   need too, which lightHeld says. */
export const diskReason = (report: DiskReport | null, lightHeld = false) =>
  lack(report, 'short of disk space', 'builds and browser runs', lightHeld
    ? 'It takes none until it has room again, and types, style and test checks wait for room too; turns go on.'
    : 'It takes none until it has room again; types, style and test checks and turns go on.');

/* Why the node takes no new check at all now, or null while it has room for a light one. */
export const floorReason = (room: LightRoom | null) =>
  lack(room, 'nearly out of disk space', 'types, style and test checks', 'It takes no check until it has room again; turns go on.');

type Options = {
  dir: string;
  /* The machine's shared volume hornhoof-disk, where its book and the updater's measure of the computer are; null where
     this installation mounts none, and then the book is the node's own. */
  shared?: string | null;
  /* The node's name in the machine's book, for what its own folders take. */
  node?: string;
  /* The company the node serves, whose budget its folders count against, until Hornhoof tells it; none where it does not
     know it, and then the node counts against a budget of its own. */
  company?: string | null;
  reserveRetryMs?: number;
  renewMs?: number;
  /* The user the agents' git runs as, and its home. */
  owner: { user: JobUser | null; home: string | null };
  env?: Record<string, string | undefined>;
  /* Whether a check runs on the node now, whose files stay. */
  checking: () => boolean;
  log: (line: string) => void;
  /* The total and free space of the disk the node's folders are on, as its load reads them; null where it cannot. */
  disk: () => Disk | null | Promise<Disk | null>;
  /* Fresh open, paused, and blocked task numbers from Hornhoof, so finished copies go before the threshold without a turn. */
  readTasks?: () => Promise<TaskStates | null>;
  /* Whether anything of an agent runs on the node now: a turn, or its program in a terminal. Without it no agent's whole
     folder goes, only the worktrees of closed tasks. */
  busy?: (agent: string) => boolean;
  /* The one-shot calls the node runs now: the folders of the others, such as those a restart left, go. */
  runningCalls?: () => ReadonlySet<string>;
  everyMs?: number;
  firstMs?: number;
  /* The machine's clock, which every node on it shares: the turns to walk the disk count by it, and so does how long after a
     look a refused check may ask for another. */
  now?: () => Date;
  /* How often a walk out of turn asks again while the walk of another node runs. */
  passWaitMs?: number;
  /* What the node's cleaning sees of the machine, beyond what the node knows itself: for a test. */
  cleanupLive?: CleanupLive;
  /* The machine's temporary folder, where the test helpers leave what a killed run did not remove. */
  tmp?: string;
  /* Where the machine's processes are read, which hold the folders in it: /proc. */
  proc?: string;
  /* How long after a look a refused check may ask for another. */
  settleMs?: number;
};

/* The folders of the users that run checks here, and of the node itself, are the ones it takes from the temporary folder. */
function leftovers(tmp: string | undefined, user: JobUser | null, checking: () => boolean, proc: string | undefined) {
  const owners = [process.getuid?.(), user?.uid].filter((uid): uid is number => uid !== undefined);
  return testLeftovers({ tmp: tmp ?? tmpdir(), owners, checking, proc });
}

/* The node's disk as a check sees it: a light one of types, style or named test files needs only its own few GB of it free
   (#2083), and the machine's admission holds it to that, as to all else it says (#2374). */
function seenBy(keeper: DiskKeeper, light: boolean): DiskReport | null {
  const report = keeper.report, room = keeper.light;
  return light && report && room ? { ...report, threshold: room.threshold, low: room.low } : report;
}

/* Holds new work back by what the node's disk says: heavy work while Docker's disk is under its threshold, every check
   while it is under what a light one needs (#2083), and what the machine's book says (#2374). */
function holdBy(keeper: DiskKeeper, book: MachineBook, report: DiskReport | null): void {
  const floor = floorReason(keeper.light);
  suspendCheckSlots(DISK_HOLD, diskReason(report, floor !== null), 'heavy');
  suspendCheckSlots(FLOOR_HOLD, floor);
  book.hold();
}

/* The company the node served when it last heard of it, kept in its own folder so a restart counts against the same budget. */
const readCompany = (file: string): string | null => {
  try {
    const parsed: unknown = JSON.parse(readFileSync(file, 'utf8'));
    return typeof parsed === 'string' && /^[A-Za-z0-9-]{1,64}$/.test(parsed) ? parsed : null;
  } catch {
    return null;
  }
};

const readTasks = (file: string): TaskStates | null => {
  try {
    const parsed = TaskStates.safeParse(JSON.parse(readFileSync(file, 'utf8')));
    return parsed.success ? parsed.data : null;
  } catch {
    return null;
  }
};

/* The folders of agents who work here no more, where the node can tell whose program runs: none without busy. What the
   working copies take counts from the keeper's last report. */
function idleFolders(turns: AgentTurns, env: NodeJS.ProcessEnv, busy: Options['busy'], keeper: () => DiskKeeper | null): IdleFolders | undefined {
  if (!busy) return undefined;
  return new IdleFolders({ turns, busy, room: copiesRoom(env), used: () => keeper()?.report?.parts.workingCopies ?? null });
}

const errorText = (err: unknown): string => (err instanceof Error ? err.message : String(err));

/* What a pass found the node's own folders and Docker's build cache to take, for the machine's book. */
function usageOf(report: DiskReport): { ownBytes: number; dockerBytes?: number } {
  const ownBytes = NODE_DISK_PARTS.reduce((sum, part) => sum + (report.parts[part] ?? 0), 0);
  return { ownBytes, ...(report.parts.buildCache === undefined ? {} : { dockerBytes: report.parts.buildCache }) };
}

/* The book of the node's own share alone, where the machine's cannot be read. */
const ownShareBook = (usage: { ownBytes: number; dockerBytes?: number }): PassBook => ({
  limitBytes: DISK_BUDGET_DEFAULT_BYTES, hostReserveBytes: null, usedBytes: usage.ownBytes + (usage.dockerBytes ?? 0), reservedBytes: 0, held: { turn: [], light: [], heavy: [] },
});

const keepNothing = () => {};

type BookOptions = Pick<Options, 'dir' | 'log' | 'shared' | 'node' | 'company' | 'reserveRetryMs' | 'renewMs' | 'now' | 'passWaitMs'> & { env: Record<string, string | undefined>; everyMs: number; signal?: AbortSignal };
/* How often a walk out of turn asks again while another node walks. */
const PASS_WAIT_MS = 5_000;

/* The machine's disk as a whole, as this node sees it in the machine's book, which every installation on the computer
   shares (#2374): what each weight of work may start after a pass, the holds that puts on checks, and the room heavy
   checks keep in the budget while they run. */
class MachineBook {
  machine: MachineDisk | undefined;
  private readonly ledger: DiskLedger;
  private readonly shared: string | null;
  private readonly node: string;
  /* The company the node serves, whose share of the machine's budget it keeps. */
  company: string | null;
  private readonly retryMs: number;
  private readonly renewMs: number;
  private readonly everyMs: number;
  private readonly passWaitMs: number;
  private readonly clock: () => Date;
  private readonly log: (line: string) => void;
  private readonly signal: AbortSignal | undefined;
  /* When the last walk or measure of this node's folders began: what of its writes ended before is in them (#2393, F2). */
  private measuredFrom: Date | undefined;
  /* When this node last measured its folders out of turn: no more than once an interval. */
  private measuredOutOfTurn = -Infinity;
  private lookedAt = 0;
  /* The report last said, with the node's report and the machine's disk it was made of. */
  private told: { report: DiskReport; machine: MachineDisk | undefined; said: DiskReport } | null = null;
  /* The leases of the room heavy checks keep, renewed while they run. */
  private readonly renewing = new Set<NodeJS.Timeout>();

  constructor(options: BookOptions) {
    this.shared = options.shared === undefined ? sharedDiskDir(options.env) : options.shared;
    this.clock = options.now ?? (() => new Date());
    this.ledger = new DiskLedger({ dir: this.shared ?? options.dir, log: options.log, now: this.clock });
    this.node = options.node ?? 'node';
    this.company = options.company ?? null;
    this.retryMs = options.reserveRetryMs ?? RESERVE_RETRY_MS;
    this.renewMs = options.renewMs ?? RENEW_MS;
    this.everyMs = options.everyMs;
    this.passWaitMs = options.passWaitMs ?? PASS_WAIT_MS;
    this.log = options.log;
    this.signal = options.signal;
  }

  /* Whether this node walks its folders now, or reads the machine's book while another does (#2393): in its turn, or out of
     it once no walk of another runs. Where the book cannot be read, the node walks, as before there was one. */
  async claim(force: boolean): Promise<'walk' | 'read'> {
    for (;;) {
      this.signal?.throwIfAborted();
      const claim = await this.ledger.claimPass(this.node, { everyMs: this.everyMs, force }).catch((err: unknown) => {
        this.log(`The machine's disk book could not say whose turn it is to walk the disk, so this node walks: ${errorText(err)}`);
        return 'walk' as const;
      });
      if (claim !== 'busy') return claim;
      await waitFor(this.passWaitMs, this.signal);
    }
  }

  /* This node's walk is over, whether it went well or not. */
  async finish(): Promise<void> {
    await this.ledger.finishPass(this.node).catch(() => {});
  }

  /* A walk or a measure of this node's folders begins now. */
  measuring(): void {
    this.measuredFrom = this.clock();
  }

  /* Whether this node measures its folders out of turn now (#2393, F2): a write of its own is over and holds its bytes in the
     book until a measure, which comes no more than once an interval, so a check of another that waits for that room waits an
     interval at most. Where the book cannot be read, nothing waits on it. */
  async measureDue(): Promise<boolean> {
    if (this.clock().getTime() - this.measuredOutOfTurn < this.everyMs * 0.9) return false;
    return (await this.ledger.heldBy(this.node).catch(() => 0)) > 0;
  }

  /* The lease to measure this node's folders out of turn, once no walk of another runs. */
  async claimMeasure(): Promise<void> {
    while ((await this.ledger.claimMeasure(this.node, this.everyMs).catch(() => 'walk' as const)) === 'busy') {
      await waitFor(this.passWaitMs, this.signal);
    }
    this.measuredOutOfTurn = this.clock().getTime();
  }

  /* The machine's disk as a whole after a pass: the node's own folders and Docker's build cache go into the book, which
     says what each weight may start; with no book to read, the node decides from its own share alone. Since when new
     turns wait for the disk is kept across passes while they do. */
  async look(report: DiskReport | null): Promise<void> {
    if (!report || this.signal?.aborted) return;
    const now = this.clock();
    const host = readHostDisk(this.shared, now);
    const dockerVm = measured('dockerVm', 'node', { total: report.total, free: report.free }, now);
    const usage = usageOf(report);
    let reserve = HOST_RESERVE_MIN_BYTES;
    const decideBy = (book: PassBook): Admissions => {
      const made = decide(book, host, dockerVm, report.threshold, now);
      reserve = made.hostReserveBytes;
      return made.admission;
    };
    const decided = await this.ledger.pass({ node: this.node, company: this.company }, { ...usage, measuredFrom: this.measuredFrom }, decideBy).catch((err: unknown) => {
      this.log(`The machine's disk book could not be read, so this node decides from its own share alone: ${errorText(err)}`);
      const book = ownShareBook(usage);
      return { book, admission: decideBy(book) };
    });
    const { limitBytes, usedBytes, reservedBytes } = decided.book;
    const heldSince = decided.admission.turn.status === 'stopped' ? (this.machine?.heldSince ?? now.toISOString()) : null;
    this.machine = { budget: { limitBytes, usedBytes, reservedBytes }, hostReserveBytes: reserve, heldSince, measures: { host, dockerVm }, admission: decided.admission };
  }

  /* Holds checks back by what the machine's disk says, apart from Docker's own, which its own hold says. */
  hold(): void {
    if (this.signal?.aborted) return;
    const held = holds(this.machine);
    suspendCheckSlots(HOST_HOLD, held.every);
    suspendCheckSlots(BUDGET_HOLD, held.heavy, 'budget');
  }

  /* A check asked while the machine holds it back: the computer's measure and the book are read again, without the walk of
     a whole pass, at most twice a minute. */
  async relook(previous: DiskReport | null): Promise<void> {
    if (this.signal?.aborted) return;
    const held = holds(this.machine);
    if (!(held.every || held.heavy) || !previous || Date.now() - this.lookedAt < RELOOK_MS) return;
    this.lookedAt = Date.now();
    await this.look(previous);
    this.hold();
  }

  /* Keeps a heavy check's room in the machine's budget, which every installation's nodes see, from before it queues until
     it ends, waiting while another check's reservation holds the room and refusing right away when 2 GB would not fit even
     with nothing reserved; where Docker's disk is what is short, only once lookAgain removed what test runs left and read it
     again (#2083). What admission holds back otherwise, the check's own refusal says, so nothing is kept then, nor before
     the node knows its disk, nor where the book cannot be read. */
  async reserve(report: () => DiskReport | null, signal?: AbortSignal, lookAgain?: () => Promise<void>): Promise<() => void> {
    let told = false, look = lookAgain;
    for (;;) {
      signal?.throwIfAborted();
      const got = await this.askRoom(report());
      if (!got) return keepNothing;
      if (got.id) return this.keepRoom(got.id);
      if (look && lookMends(got)) {
        await look();
        look = undefined;
        continue;
      }
      const why = stopWords(got.admission);
      if (!got.waits) throw new Error(why);
      if (!told) this.log(`A heavy check waits for room in the machine's disk budget: ${why}`);
      told = true;
      await waitFor(this.retryMs, signal);
    }
  }

  /* The budget of a company and the reserve the machine's owner chose, kept in the machine's book for every installation. The
     budget is the word's company's, or the company this node serves; it may be anything from 10 GB to the size of the
     computer's disk less the reserve the machine keeps, which only the node knows. */
  setBudget({ companyId, ...change }: Omit<BudgetChange, 'group'> & { companyId?: string | undefined }): Promise<void> {
    const ceiling = (reserve: number | null): number => {
      const host = readHostDisk(this.shared, new Date());
      return budgetCeiling(host.totalBytes, reserveOf({ hostReserveBytes: reserve }, host));
    };
    return this.ledger.setBudget({ ...change, group: groupOf(companyId ?? this.company, this.node) }, ceiling);
  }

  /* The node's report with the machine's disk, once a pass looked at it: the same report until a pass or a look changes
     either. */
  said(report: DiskReport | null): DiskReport | undefined {
    if (!report) return undefined;
    if (this.told?.report !== report || this.told.machine !== this.machine) this.told = { report, machine: this.machine, said: { ...report, ...(this.machine ? { machine: this.machine } : {}) } };
    return this.told.said;
  }

  stop(): void {
    for (const timer of this.renewing) clearInterval(timer);
    this.renewing.clear();
    suspendCheckSlots(HOST_HOLD, null);
    suspendCheckSlots(BUDGET_HOLD, null);
  }

  private heldNow(): boolean {
    const held = holds(this.machine);
    return Boolean(held.every || held.heavy);
  }

  /* What the book gives a heavy check now: nothing to keep while the node does not know its disk yet or the machine holds
     checks back otherwise, or where the book cannot be read. */
  private async askRoom(report: DiskReport | null): Promise<{ id: string | null; admission: Admission; waits: boolean } | null> {
    const now = this.machine;
    if (!report || !now || this.heldNow() || diskReason(report)) return null;
    const request = { bytes: CHECK_DISK_RESERVE_BYTES, weight: 'heavy' as const };
    let waits = false;
    const allocated = await this.ledger
      .allocate({ installation: this.node, companyId: this.company, kind: 'checkTemp', ...request }, book => {
        const at = this.clock();
        const host = readHostDisk(this.shared, at);
        const input: AdmitInput = { budget: { limitBytes: book.limitBytes, usedBytes: book.usedBytes, reservedBytes: book.reservedBytes }, host, dockerVm: now.measures.dockerVm, hostReserveBytes: reserveOf(book, host), vmThresholdBytes: report.threshold, request, held: book.held, now: at };
        const admission = admitWrite(input);
        waits = waitsForReserved(input, admission);
        return admission;
      })
      .catch((err: unknown) => {
        this.log(`The machine's disk book could not keep room for a heavy check, which goes on without: ${errorText(err)}`);
        return null;
      });
    return allocated ? { ...allocated, waits } : null;
  }

  /* The room the book kept, under a lease renewed while the check runs and given back when it ends. */
  private keepRoom(id: string): () => void {
    const timer = setInterval(() => void this.ledger.renew(id).catch(() => {}), this.renewMs);
    timer.unref();
    this.renewing.add(timer);
    return () => {
      clearInterval(timer);
      this.renewing.delete(timer);
      void this.ledger.release(id).catch((err: unknown) => this.log(`A heavy check's room could not be given back, which its lease does in half an hour: ${errorText(err)}`));
    };
  }
}

class TaskStore {
  private current: TaskStates | null;

  constructor(private readonly file: string, private readonly log: (line: string) => void) {
    this.current = readTasks(file);
  }

  readonly get = (): TaskStates | null => this.current;

  readonly save = (next: TaskStates | undefined): void => {
    if (!next) return;
    this.current = next;
    try {
      writeFileSync(`${this.file}.next`, JSON.stringify(next), { mode: 0o600 });
      renameSync(`${this.file}.next`, this.file);
    } catch (err) {
      this.log(`The open tasks could not be kept for the disk's care: ${errorText(err)}`);
    }
  };
}

async function refreshOpenTasks(fetchTasks: Options['readTasks'], save: (next: TaskStates | undefined) => void): Promise<void> {
  if (!fetchTasks) return;
  const fresh = await fetchTasks().catch(() => null);
  if (fresh) save(fresh);
}

async function walkNodeDisk(
  fetchTasks: Options['readTasks'],
  save: (next: TaskStates | undefined) => void,
  cleaning: ReturnType<typeof nodeCleaning>,
  book: MachineBook,
  keeper: DiskKeeper,
): Promise<DiskReport | null> {
  try {
    await refreshOpenTasks(fetchTasks, save);
    await cleaning.pass();
    book.measuring();
    return await keeper.pass();
  } finally {
    await book.finish();
  }
}

async function applyLookReport(keeper: DiskKeeper, book: MachineBook, report: DiskReport | null, signal: AbortSignal): Promise<void> {
  if (signal.aborted) return;
  await book.look(report);
  if (signal.aborted) return;
  holdBy(keeper, book, report);
}

function logLookFailure(err: unknown, signal: AbortSignal, log: (line: string) => void): void {
  if (!signal.aborted) log(`The disk's care failed this time: ${errorText(err)}`);
}

/* The looks of a node at its disk, one at a time: a walk, in its turn or out of it, and a quick look, which a refused check
   asks for and which a look of any kind ends for a while (#2083). Whoever asks while one is under way gets that one; a walk
   waits for a quick look under way, and a walk out of turn waits for a walk in turn. */
class LookQueue {
  private running: Promise<void> | null = null;
  private runningForced = false;
  private runningQuick = false;
  private forcedPending: Promise<void> | null = null;
  private endedAt = -Infinity;

  constructor(
    private readonly keeper: DiskKeeper,
    private readonly book: MachineBook,
    private readonly walk: () => Promise<DiskReport | null>,
    private readonly signal: AbortSignal,
    private readonly log: (line: string) => void,
    private readonly settled: { now: () => number; ms: number },
  ) {}

  look(force: boolean): Promise<void> {
    if (this.signal.aborted) return Promise.resolve();
    if (this.running && this.runningQuick) return this.running.then(() => this.look(force));
    if (!this.running) return this.start(force);
    if (!force || this.runningForced) return this.running;
    return this.queueForced(this.running);
  }

  /* A quick look: what the test helpers left goes and the disk is read again, the parts as the last walk measured them. It
     cleans nothing a walk would wait its turn for, so it takes no turn of the machine's walks. */
  settle(): Promise<void> {
    if (this.signal.aborted) return Promise.resolve();
    if (this.running) return this.running;
    if (this.settled.now() - this.endedAt < this.settled.ms) return Promise.resolve();
    this.runningQuick = true;
    const job = Promise.resolve()
      .then(() => this.keeper.pass(true))
      .then(report => { if (!this.signal.aborted) holdBy(this.keeper, this.book, report); })
      .catch((err: unknown) => logLookFailure(err, this.signal, this.log))
      .finally(() => this.clear(job));
    this.running = job;
    return job;
  }

  private queueForced(after: Promise<void>): Promise<void> {
    return (this.forcedPending ??= after.then(() => {
      this.forcedPending = null;
      return this.signal.aborted ? undefined : this.start(true);
    }));
  }

  private start(force: boolean): Promise<void> {
    this.runningForced = force;
    const job = turnOf(force, this.keeper, this.book, this.walk)
      .then(report => applyLookReport(this.keeper, this.book, report, this.signal))
      .catch((err: unknown) => logLookFailure(err, this.signal, this.log))
      .finally(() => this.clear(job));
    this.running = job;
    return job;
  }

  private clear(job: Promise<void>): void {
    if (this.running === job) {
      this.running = null;
      this.runningForced = false;
      this.runningQuick = false;
      this.endedAt = this.settled.now();
    }
  }
}

/* The machine's clock in milliseconds, for how long after a look a refused check may ask for another. */
const millisOf = (now: (() => Date) | undefined) => () => (now?.() ?? new Date()).getTime();

/* Before the room of a check is refused for Docker's disk, a quick look removes what test runs left and reads the disk again,
   and the book takes what it found, so the room is judged on that and not on the last walk (#2083). */
function lookingAgain(settle: () => Promise<void>, book: MachineBook, keeper: DiskKeeper, signal: AbortSignal): () => Promise<void> {
  return async () => {
    await settle();
    if (signal.aborted) return;
    await book.look(keeper.report);
    book.hold();
  };
}

/* A check that meets a refusal asks the care to look again. Where the disk already has its room back, as a tenth above the
   threshold, a walk out of turn lifts the hold; where not, a quick look removes what the test helpers left and reads it once
   more (#2083). */
async function recheckHeldDisk(
  keeper: DiskKeeper,
  book: MachineBook,
  disk: Options['disk'],
  looks: { pass: () => Promise<void>; settle: () => Promise<void> },
  signal: AbortSignal,
): Promise<void> {
  if (signal.aborted) return;
  const previous = keeper.report;
  await book.relook(previous);
  if (!previous?.low || signal.aborted) return;
  const live = await Promise.resolve().then(() => disk()).catch(() => null);
  if (signal.aborted) return;
  if (live && Math.min(live.free, live.total) >= diskResume(previous.threshold)) await looks.pass();
  else await looks.settle();
}

/* A node's care of its disk: a pass soon after it starts and every ten minutes, one at a time. While a pass finds the disk
   still short after cleaning, new heavy work waits, and every check once not even a light one has room, with the reason, and
   turns go on. A check that meets a refusal first asks for a quick look: what the test helpers left in the temporary folder
   goes if nothing holds it, the disk is read again, and the check is refused only if it is still short. The open tasks a turn
   named stay in the node's own folder, so after a restart the finished tasks' copies of an agent with no turn still go. */
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS, cleanupLive, tmp, proc, settleMs = SETTLE_MS, ...rest }: Options) {
  lowPriority.logTo(log);
  const life = new AbortController();
  const companyFile = join(dir, 'disk-company.json');
  const book = new MachineBook({ dir, env, log, everyMs, signal: life.signal, ...rest, company: rest.company ?? readCompany(companyFile) });
  const git = agentGit(join(dir, 'work'), owner);
  /* The agents' folders a cleaning at the owner's word may take, where the node can tell whose program runs (#2489). */
  const folders: AgentFolders | null = busy ? { root: join(dir, 'work', 'agents'), git, busy, remove: removerAs(owner.user) } : null;
  const cleaning = nodeCleaning(dir, owner, checking, runningCalls, log, rest.now, cleanupLive, life.signal, folders);
  const storedTasks = new TaskStore(join(dir, 'disk-tasks.json'), log);
  let keeper: DiskKeeper | null = null;
  /* When each agent last had a turn here, in the node's own folder, so the folders of agents who work here no more go. */
  const turns = new AgentTurns(join(dir, 'disk-agents.json'), log);
  const idle = idleFolders(turns, env, busy, () => keeper);
  keeper = new DiskKeeper({
    disk,
    settings: diskSettings(env),
    cleaners: [
      checkTemp(dir, checking, leftovers(tmp, owner.user, checking, proc), { proc, remove: removeOwned, log }),
      workingCopies({ dir, git, tasks: storedTasks.get, store: storeDir(dir, owner), owner, aggressive: () => keeper?.low ?? false, idle, runningCalls, log }),
      recordings(dir),
    ],
    docker: () => readDockerDisk(dir, rest.now?.()),
    ...(rest.now ? { now: rest.now } : {}),
    log,
  });
  const activeKeeper = keeper;
  const walk = () => walkNodeDisk(fetchTasks, storedTasks.save, cleaning, book, activeKeeper);
  const looks = new LookQueue(activeKeeper, book, walk, life.signal, log, { now: millisOf(rest.now), ms: settleMs });
  /* A look at the owner's word, as the disk runs short, or when asked: out of turn. */
  const pass = () => looks.look(true);
  /* The look of each interval: in this node's turn, or a glance while another walks. */
  const tick = () => looks.look(false);
  /* A quick look, which a refused check asks for (#2083). */
  const settle = () => looks.settle();
  setDiskRecheck(() => recheckHeldDisk(activeKeeper, book, disk, { pass, settle }, life.signal));
  const lookAgain = lookingAgain(settle, book, activeKeeper, life.signal);
  const reserve = (signal?: AbortSignal, light = false): Promise<() => void> => book.reserve(() => seenBy(activeKeeper, light), signal, lookAgain);
  setDiskReserve(reserve);
  const first = setTimeout(() => void tick(), firstMs);
  const timer = setInterval(() => void tick(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
    tick,
    reserve,
    settle,
    report: (): DiskReport | undefined => book.said(activeKeeper.report),
    tasks: storedTasks.get,
    /* The budget of a company and the reserve the machine's owner chose, kept in the machine's book for every installation,
       and a look at the disk with them (#2374). */
    async setBudget(change: Parameters<MachineBook['setBudget']>[0]): Promise<void> {
      await book.setBudget(change);
      await pass();
    },
    /* The company this node serves, as Hornhoof says with the open tasks: its folders count against that company's budget
       from the next look on, and after a restart. */
    noteCompany(next: string | null | undefined): void {
      if (!next || next === book.company) return;
      book.company = next;
      try {
        writeFileSync(`${companyFile}.next`, JSON.stringify(next), { mode: 0o600 });
        renameSync(`${companyFile}.next`, companyFile);
      } catch (err) {
        log(`The company this node serves could not be kept for the disk's care: ${errorText(err)}`);
      }
    },
    /* A plan of what may go from the node's own folders now, for the owner to look at first (#2393); with the agents the node
       serves, the folders of the others too (#2489). */
    planCleanup: (served?: readonly string[]): Promise<CleanupPlan> => cleaning.plan(served),
    /* Carries out the plan the owner looked at, made at planAt, in the areas the owner may clean, and answers with what
       went at once; the look at the disk after goes on by itself, as it waits for a walk of another node on the machine,
       which may last longer than the owner waits for the answer. A plan that is not the last one made is stale, and
       nothing goes. The agents' folders go only where the word names the agents the node serves now (#2489). */
    async cleanNow(planAt: string, areas: readonly string[], agents?: AgentFoldersWord): Promise<CleanupResult | 'stale_plan'> {
      const result = await cleaning.clean(planAt, areas, agents);
      if (result !== 'stale_plan' && result.released.length && !life.signal.aborted) void pass();
      return result;
    },
    /* The company's open tasks as a turn names them. */
    noteTasks: storedTasks.save,
    /* An agent had a turn here, or a person opened its terminal, now; a job of no agent names none. */
    noteTurn(agent: string | null): void {
      turns.note(agent);
    },
    stop(): void {
      life.abort(new Error('Disk care stopped.'));
      clearTimeout(first);
      clearInterval(timer);
      setDiskRecheck(null);
      setDiskReserve(null);
      book.stop();
      suspendCheckSlots(DISK_HOLD, null);
      suspendCheckSlots(FLOOR_HOLD, null);
    },
  };
}

export type DiskCare = ReturnType<typeof startDiskCare>;

/* The look of this node at its disk now: a walk of its folders once the machine's book gives it the turn, or a glance while
   another node walks. A node that has not walked since it started, or whose glance finds it short, walks out of turn, once no
   other walk runs. */
async function turnOf(force: boolean, keeper: DiskKeeper, book: MachineBook, walk: () => Promise<DiskReport | null>): Promise<DiskReport | null> {
  if (!force && keeper.report) {
    if ((await book.claim(false)) === 'walk') return walk();
    const between = await betweenWalks(keeper, book);
    if (between && !between.low) return between;
  }
  await book.claim(true);
  return walk();
}

/* What this node finds of its disk while another walks: a measure of its own folders when a write of its own waits for one
   (#2393, F2), else a glance. */
async function betweenWalks(keeper: DiskKeeper, book: MachineBook): Promise<DiskReport | null> {
  return (await book.measureDue()) ? measureOwn(keeper, book) : keeper.glance();
}

/* A measure of this node's folders out of turn, under the lease of a walk and without cleaning anything: du alone, last in
   line for the disk. The node's place in the queue of walks stays as it was. */
async function measureOwn(keeper: DiskKeeper, book: MachineBook): Promise<DiskReport | null> {
  await book.claimMeasure();
  try {
    book.measuring();
    return await keeper.measure();
  } finally {
    await book.finish();
  }
}

function isCleanupAreaBusy(area: string, checking: () => boolean, runningCalls: Options['runningCalls']): boolean {
  if (area === 'cache' || area === 'tests') return checking();
  return area === 'mirrors' && (runningCalls?.().size ?? 0) > 0;
}

function finishInterruptedCleanup(cleanup: NodeCleanup, signal: AbortSignal, log: (line: string) => void): Promise<unknown> {
  if (signal.aborted) return Promise.resolve({ actualBytes: 0 });
  return cleanup.finish().catch((err: unknown) => {
    log(`A cleaning the node's stop cut off could not be finished now, so the next cleaning tries again: ${errorText(err)}`);
  });
}

async function runNodeCleaningPass(cleanup: NodeCleanup, signal: AbortSignal, log: (line: string) => void): Promise<void> {
  if (signal.aborted) return;
  await finishInterruptedCleanup(cleanup, signal, log);
  if (!signal.aborted) await cleanup.pass();
}

/* A plan with what it names of the agents' folders (#2489). */
function withAgentFolders(plan: CleanupPlan, agents: AgentFoldersPlan): CleanupPlan {
  const bytes = agents.take.reduce((sum, item) => sum + item.bytes, 0);
  return { ...plan, expectedBytes: plan.expectedBytes + bytes, take: [...plan.take, ...agents.take], skips: [...plan.skips, ...agents.skips] };
}

/* A cleaning's result with what went of the agents' folders after it, and the disk measured again once any went. */
async function withAgentsDone(cleanup: NodeCleanup, result: CleanupResult, agents: AgentFoldersPlan, done: AgentFoldersDone): Promise<CleanupResult> {
  const actual = done.released.reduce((sum, item) => sum + item.bytes, 0);
  const tried = done.skips.some(skip => skip.reason !== 'gone');
  const state = done.interrupted || result.state === 'interrupted' ? 'interrupted' : tried || result.state === 'partial' ? 'partial' : 'complete';
  return {
    ...result,
    state,
    expectedBytes: result.expectedBytes + agents.take.reduce((sum, item) => sum + item.bytes, 0),
    actualBytes: result.actualBytes + actual,
    released: [...result.released, ...done.released],
    skips: [...result.skips, ...done.skips, ...done.kept],
    after: done.released.length ? await cleanup.measure().catch(() => result.after) : result.after,
  };
}

/* The agents' folders a cleaning takes, at the owner's word: those of the plan the owner looked at, while the word names the
   agents the node serves now; none without it. */
type AgentsAtClean = { folders: AgentFolders; plan: AgentFoldersPlan; word: AgentFoldersWord };

async function runPlannedNodeClean(
  cleanup: NodeCleanup,
  planAt: string,
  areas: readonly string[],
  signal: AbortSignal,
  log: (line: string) => void,
  agents: AgentsAtClean | null,
): Promise<CleanupResult | 'stale_plan'> {
  const planned: NodePlan | null = cleanup.planned;
  if (planned?.plan.at !== planAt) return 'stale_plan';
  await finishInterruptedCleanup(cleanup, signal, log);
  const result = await cleanup.clean(planned, area => areas.includes(area), signal);
  if (!agents) return result;
  return withAgentsDone(cleanup, result, agents.plan, await cleanAgentFolders(agents.folders, agents.plan, agents.word, signal));
}

/* The cleaning of the node's own folders (#2393), one at a time: what a cleaning a stop cut off left aside goes first, as
   the node starts and before each cleaning after; then the care's walk takes what is due, or the owner's word what the plan
   the owner looked at named. Caches and test folders stay while a check runs, which uses them. The files of the node's own
   user and of the user its agents run as may go; another's stay. */
function nodeCleaning(
  dir: string,
  owner: Options['owner'],
  checking: () => boolean,
  runningCalls: Options['runningCalls'],
  log: (line: string) => void,
  now: Options['now'],
  live: CleanupLive | undefined,
  signal: AbortSignal,
  folders: AgentFolders | null,
) {
  const uids = [process.getuid?.(), owner.user?.uid].filter((uid): uid is number => uid !== undefined);
  const cleanup = new NodeCleanup({
    dir,
    log,
    now: () => (now ? now().getTime() : Date.now()),
    live: { uids, ...live },
    busy: area => isCleanupAreaBusy(area, checking, runningCalls),
  });
  let last: Promise<unknown> = finishInterruptedCleanup(cleanup, signal, log);
  /* What the plan the owner last looked at named of the agents' folders, by when it was made. */
  let agentsPlan: { at: string; plan: AgentFoldersPlan } | null = null;
  const planWith = async (served: readonly string[] | undefined): Promise<CleanupPlan> => {
    const { plan } = await cleanup.plan();
    const agents = folders && served ? await planAgentFolders(folders, served) : NO_AGENT_FOLDERS;
    agentsPlan = { at: plan.at, plan: agents };
    return withAgentFolders(plan, agents);
  };
  const agentsAt = (planAt: string, word: AgentFoldersWord | undefined): AgentsAtClean | null =>
    folders && word && agentsPlan?.at === planAt ? { folders, plan: agentsPlan.plan, word } : null;
  const oneAtATime = <T>(work: () => Promise<T>): Promise<T> => {
    const next = last.then(work, work);
    last = next.catch(() => {});
    return next;
  };
  return {
    pass: (): Promise<void> =>
      oneAtATime(() => runNodeCleaningPass(cleanup, signal, log)).catch((err: unknown) => {
        if (!signal.aborted) log(`The disk's cleaning failed this time: ${errorText(err)}`);
      }),
    plan: (served?: readonly string[]): Promise<CleanupPlan> => oneAtATime(() => planWith(served)),
    clean: (planAt: string, areas: readonly string[], agents?: AgentFoldersWord): Promise<CleanupResult | 'stale_plan'> =>
      oneAtATime(() => runPlannedNodeClean(cleanup, planAt, areas, signal, log, agentsAt(planAt, agents))),
  };
}

const KIND_BY_AREA = new Map<string, CleanupPlanWire['take'][number]['kind']>([...NODE_AREAS.map(area => [area.name, area.kind] as const), [AGENT_FOLDERS, 'temporaryCopy']]);
const WIRE_SKIP_REASONS: Partial<Record<SkipReason, CleanupPlanWire['skips'][number]['reason']>> = {
  referenced: 'live_consumer',
  too_few_copies: 'only_copy',
};

/* The biggest objects of a list, as many as a word carries; one whose size is not known counts as none. */
const sizeOf = ({ bytes }: { bytes?: number }) => bytes ?? 0;
const biggest = <T extends { bytes?: number }>(list: T[]): T[] => [...list].sort((a, b) => sizeOf(b) - sizeOf(a)).slice(0, CLEANUP_LIST_MAX);
const skipsWire = (skips: Skip[]) =>
  biggest(skips).map(({ id, reason, bytes, path }) => ({ id, reason: WIRE_SKIP_REASONS[reason] ?? reason, ...(bytes === undefined ? {} : { bytes }), ...(path ? { path: path.slice(0, 300) } : {}) }));
const planWire = (plan: CleanupPlan): CleanupPlanWire => ({
  at: plan.at,
  expectedBytes: plan.expectedBytes,
  take: biggest(plan.take).map(({ id, area, kind, owner, bytes }) => ({ id, area: area as CleanupPlanWire['take'][number]['area'], kind, owner, bytes })),
  skips: skipsWire(plan.skips),
});
const releasedWire = (list: CleanupResult['released']): CleanupResultWire['released'] =>
  biggest(list).map(({ id, bytes }) => {
    const kind = KIND_BY_AREA.get(id.split('/')[0] ?? '');
    return kind ? { id, kind, bytes } : { id, bytes };
  });
const resultWire = (result: CleanupResult): CleanupResultWire => ({ ...result, released: releasedWire(result.released), skips: skipsWire(result.skips) });

/* The owner's word of a cleaning of the node's disk (#2393): a plan to look at first, or the cleaning of that plan. */
export type CleanupWord = Extract<ProgramServerMessage, { type: 'disk.cleanup.plan' | 'disk.cleanup.run' }>;
export const isCleanupWord = (m: ProgramServerMessage): m is CleanupWord => m.type === 'disk.cleanup.plan' || m.type === 'disk.cleanup.run';

/* Answers the owner's word, by its request: the plan, or what the cleaning did; or why there is none. */
export async function takeCleanupWord(care: Pick<DiskCare, 'planCleanup' | 'cleanNow'>, m: CleanupWord, say: (m: NodeMessage) => void): Promise<void> {
  const failed = (err: unknown) => ({ error: errorText(err).slice(0, 300) || 'failed' });
  if (m.type === 'disk.cleanup.plan') {
    const answer = await care.planCleanup(m.agents).then(plan => ({ plan: planWire(plan) }), failed);
    say({ type: 'disk.cleanup.planned', requestId: m.requestId, ...answer });
    return;
  }
  const answer = await care.cleanNow(m.planAt, m.areas, m.agents).then(result => (result === 'stale_plan' ? { error: result } : { result: resultWire(result) }), failed);
  say({ type: 'disk.cleanup.done', requestId: m.requestId, ...answer });
}

/* Every word of the machine's owner on its disk: the budget, a new look, and a cleaning (#2374, #2393). */
export type NodeDiskWord = DiskWord | CleanupWord;
export const isNodeDiskWord = (m: ProgramServerMessage): m is NodeDiskWord => isDiskWord(m) || isCleanupWord(m);
export function takeNodeDiskWord(care: Pick<DiskCare, 'setBudget' | 'pass' | 'planCleanup' | 'cleanNow'>, m: NodeDiskWord, log: (line: string) => void, say: (m: NodeMessage) => void): Promise<void> {
  return isCleanupWord(m) ? takeCleanupWord(care, m, say) : takeDiskWord(care, m, log);
}

/* The word of the machine's owner to its nodes (#2374): a disk budget to keep, or a new look at the disk now. */
export type DiskWord = Extract<ProgramServerMessage, { type: 'disk.budget' | 'disk.measure' }>;
export const isDiskWord = (m: ProgramServerMessage): m is DiskWord => m.type === 'disk.budget' || m.type === 'disk.measure';

/* Keeps the budget the owner chose and looks at the disk with it, or looks at the disk now; the next load says the result. */
export function takeDiskWord(care: Pick<DiskCare, 'setBudget' | 'pass'>, m: DiskWord, log: (line: string) => void): Promise<void> {
  if (m.type === 'disk.measure') return care.pass();
  return care.setBudget({ companyId: m.companyId, limitBytes: m.limitBytes, hostReserveBytes: m.hostReserveBytes }).catch((err: unknown) => log(`The disk budget could not be kept: ${errorText(err)}`));
}
