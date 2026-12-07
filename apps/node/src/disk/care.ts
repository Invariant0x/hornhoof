import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { HOST_RESERVE_MIN_BYTES, NODE_DISK_PARTS, TaskStates, admissionWords, admitWrite, hostReserve, measured, type Admission, type AdmitInput, type DiskMeasure, type DiskReport, type DiskWeight, type MachineDisk } from '@hornhoof/protocol';
import type { ProgramServerMessage } from '@hornhoof/protocol/program-operator';
import { setDiskRecheck, setDiskReserve, suspendCheckSlots } from '../check-queue.js';
import type { JobUser } from '../isolation.js';
import { agentGit } from '../task-copies.js';
import { AgentTurns, copiesRoom, IdleFolders } from './agent-folders.js';
import { checkTemp } from './clean.js';
import { workingCopies } from './copies.js';
import { readDockerDisk } from './docker.js';
import { readHostDisk, sharedDiskDir } from './host.js';
import { DiskKeeper, type Disk } from './keeper.js';
import { DiskLedger, type Admissions, type BudgetChange, type PassBook } from './ledger.js';
import { lowPriority } from './low-priority.js';
import { recordings } from './recordings.js';
import { DISK_GB, diskRequired, diskResume, diskSettings } from './state.js';
import { storeDir } from './store.js';

/* How often a node looks after its disk, and how long after it starts it first does. */
export const DISK_PASS_MS = 10 * 60_000;
const FIRST_PASS_MS = 60_000;
/* The key new checks are held back by while the disk is short, beside the process groups that clean up after a check. */
const DISK_HOLD = 0;
/* The keys every check is held back by while the computer's own disk is under its reserve, and heavy ones alone by while
   the machine's budget is spent (#2374). Docker's own disk keeps its hold above, as before. */
const HOST_HOLD = -1;
const BUDGET_HOLD = -2;
const WEIGHTS: DiskWeight[] = ['turn', 'light', 'heavy'];
const RELOOK_MS = 30_000;
/* What a heavy check keeps of the machine's budget from before it queues until it ends: checks, builds and dependencies
   that write more than they say before they start, so one size for all (#2374). */
export const CHECK_DISK_RESERVE_BYTES = 2_000_000_000;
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

/* A stopped heavy check waits only when active reservations caused the stop and releasing them would let its 2 GB fit. */
const waitsForReserved = (input: AdmitInput, admission: Admission): boolean =>
  admission.status === 'stopped' &&
  input.budget.reservedBytes > 0 &&
  admitWrite({ ...input, budget: { ...input.budget, reservedBytes: 0 } }).status !== 'stopped';

const gbFree = (bytes: number) => `${Math.floor((bytes / DISK_GB) * 10) / 10} GB`;
const gbNeed = (bytes: number) => `${Math.ceil((bytes / DISK_GB) * 10) / 10} GB`;

/* Why the node takes no new checks or builds now, or null while it has room. */
export function diskReason(report: DiskReport | null): string | null {
  if (!report?.low) return null;
  return `This machine is short of disk space: ${gbFree(report.free)} free, and it needs ${gbNeed(diskRequired(report))} for checks and builds. It takes none until it has room again; turns go on.`;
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

type Options = {
  dir: string;
  /* The machine's shared volume hornhoof-disk, where its book and the updater's measure of the computer are; null where
     this installation mounts none, and then the book is the node's own. */
  shared?: string | null;
  /* The node's name in the machine's book, for what its own folders take. */
  node?: string;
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
  /* The machine's clock, which every node on it shares: the turns to walk the disk count by it. */
  now?: () => Date;
  /* How often a walk out of turn asks again while the walk of another node runs. */
  passWaitMs?: number;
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
  limitBytes: 20_000_000_000, hostReserveBytes: null, usedBytes: usage.ownBytes + (usage.dockerBytes ?? 0), reservedBytes: 0, held: { turn: [], light: [], heavy: [] },
});

const keepNothing = () => {};

type BookOptions = Pick<Options, 'dir' | 'log' | 'shared' | 'node' | 'reserveRetryMs' | 'renewMs' | 'now' | 'passWaitMs'> & { env: Record<string, string | undefined>; everyMs: number };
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
  private readonly retryMs: number;
  private readonly renewMs: number;
  private readonly everyMs: number;
  private readonly passWaitMs: number;
  private readonly clock: () => Date;
  private readonly log: (line: string) => void;
  private lookedAt = 0;
  /* The leases of the room heavy checks keep, renewed while they run. */
  private readonly renewing = new Set<NodeJS.Timeout>();

  constructor(options: BookOptions) {
    this.shared = options.shared === undefined ? sharedDiskDir(options.env) : options.shared;
    this.clock = options.now ?? (() => new Date());
    this.ledger = new DiskLedger({ dir: this.shared ?? options.dir, log: options.log, now: this.clock });
    this.node = options.node ?? 'node';
    this.retryMs = options.reserveRetryMs ?? RESERVE_RETRY_MS;
    this.renewMs = options.renewMs ?? RENEW_MS;
    this.everyMs = options.everyMs;
    this.passWaitMs = options.passWaitMs ?? PASS_WAIT_MS;
    this.log = options.log;
  }

  /* Whether this node walks its folders now, or reads the machine's book while another does (#2393): in its turn, or out of
     it once no walk of another runs. Where the book cannot be read, the node walks, as before there was one. */
  async claim(force: boolean): Promise<'walk' | 'read'> {
    for (;;) {
      const claim = await this.ledger.claimPass(this.node, { everyMs: this.everyMs, force }).catch((err: unknown) => {
        this.log(`The machine's disk book could not say whose turn it is to walk the disk, so this node walks: ${errorText(err)}`);
        return 'walk' as const;
      });
      if (claim !== 'busy') return claim;
      await waitFor(this.passWaitMs);
    }
  }

  /* This node's walk is over, whether it went well or not. */
  async finish(): Promise<void> {
    await this.ledger.finishPass(this.node).catch(() => {});
  }

  /* The machine's disk as a whole after a pass: the node's own folders and Docker's build cache go into the book, which
     says what each weight may start; with no book to read, the node decides from its own share alone. Since when new
     turns wait for the disk is kept across passes while they do. */
  async look(report: DiskReport | null): Promise<void> {
    if (!report) return;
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
    const decided = await this.ledger.pass(this.node, usage, decideBy).catch((err: unknown) => {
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
    const held = holds(this.machine);
    suspendCheckSlots(HOST_HOLD, held.every);
    suspendCheckSlots(BUDGET_HOLD, held.heavy, 'heavy');
  }

  /* A check asked while the machine holds it back: the computer's measure and the book are read again, without the walk of
     a whole pass, at most twice a minute. */
  async relook(previous: DiskReport | null): Promise<void> {
    const held = holds(this.machine);
    if (!(held.every || held.heavy) || !previous || Date.now() - this.lookedAt < RELOOK_MS) return;
    this.lookedAt = Date.now();
    await this.look(previous);
    this.hold();
  }

  /* Keeps a heavy check's room in the machine's budget, which every installation's nodes see, from before it queues until
     it ends, waiting while another check's reservation holds the room and refusing right away when 2 GB would not fit even
     with nothing reserved; what admission holds back otherwise, the check's own refusal says, so nothing is kept then, nor
     before the node knows its disk, nor where the book cannot be read. */
  async reserve(report: () => DiskReport | null, signal?: AbortSignal): Promise<() => void> {
    for (let told = false; ; told = true) {
      signal?.throwIfAborted();
      const got = await this.askRoom(report());
      if (!got) return keepNothing;
      if (got.id) return this.keepRoom(got.id);
      const why = stopWords(got.admission);
      if (!got.waits) throw new Error(why);
      if (!told) this.log(`A heavy check waits for room in the machine's disk budget: ${why}`);
      await waitFor(this.retryMs, signal);
    }
  }

  /* The budget and the reserve the machine's owner chose, kept in the machine's book for every installation. */
  setBudget(change: BudgetChange): Promise<void> {
    return this.ledger.setBudget(change);
  }

  /* The node's report with the machine's disk, once a pass looked at it. */
  said(report: DiskReport | null): DiskReport | undefined {
    return report ? { ...report, ...(this.machine ? { machine: this.machine } : {}) } : undefined;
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
      .allocate({ installation: this.node, companyId: null, kind: 'checkTemp', ...request }, book => {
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

/* A node's care of its disk: a pass soon after it starts and every ten minutes, one at a time. While a pass finds the disk
   still short after cleaning, new checks and builds wait, with the reason, and turns go on. The open tasks a turn named stay
   in the node's own folder, so after a restart the finished tasks' copies of an agent with no turn still go. */
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS, ...rest }: Options) {
  lowPriority.logTo(log);
  const book = new MachineBook({ dir, env, log, everyMs, ...rest });
  const file = join(dir, 'disk-tasks.json');
  let tasks = readTasks(file);
  const saveTasks = (next: TaskStates | undefined) => {
    if (!next) return;
    tasks = next;
    try {
      writeFileSync(`${file}.next`, JSON.stringify(next), { mode: 0o600 });
      renameSync(`${file}.next`, file);
    } catch (err) {
      log(`The open tasks could not be kept for the disk's care: ${err instanceof Error ? err.message : String(err)}`);
    }
  };
  let keeper: DiskKeeper | null = null;
  /* When each agent last had a turn here, in the node's own folder, so the folders of agents who work here no more go. */
  const turns = new AgentTurns(join(dir, 'disk-agents.json'), log);
  const idle = idleFolders(turns, env, busy, () => keeper);
  keeper = new DiskKeeper({
    disk,
    settings: diskSettings(env),
    cleaners: [
      checkTemp(dir, checking),
      workingCopies({ dir, git: agentGit(join(dir, 'work'), owner), tasks: () => tasks, store: storeDir(dir, owner), owner, aggressive: () => keeper?.low ?? false, idle, runningCalls, log }),
      recordings(dir),
    ],
    docker: () => readDockerDisk(dir),
    log,
  });
  const activeKeeper = keeper;
  let running: Promise<void> | null = null;
  /* Whether this node walks its folders now, once the machine's book gives it the turn, or what a glance at its disk finds
     while another node walks. A node that has not walked since it started, or whose glance finds it short, walks out of
     turn, once no other walk runs. */
  const turn = async (force: boolean): Promise<DiskReport | 'walk'> => {
    if (!force && activeKeeper.report && (await book.claim(false)) === 'read') {
      const glanced = await activeKeeper.glance();
      if (glanced && !glanced.low) return glanced;
    }
    await book.claim(true);
    return 'walk';
  };
  const walk = async (): Promise<DiskReport | null> => {
    try {
      if (fetchTasks) {
        const fresh = await fetchTasks().catch(() => null);
        if (fresh) saveTasks(fresh);
      }
      return await activeKeeper.pass();
    } finally {
      await book.finish();
    }
  };
  const look = (force: boolean): Promise<void> =>
    (running ??= (async () => {
      const now = await turn(force);
      const report = now === 'walk' ? await walk() : now;
      await book.look(report);
      return report;
    })()
      .then(
        report => {
          suspendCheckSlots(DISK_HOLD, diskReason(report));
          book.hold();
        },
        (err: unknown) => log(`The disk's care failed this time: ${err instanceof Error ? err.message : String(err)}`),
      )
      .finally(() => {
        running = null;
      }));
  /* A look at the owner's word, as the disk runs short, or when asked: out of turn. */
  const pass = () => look(true);
  /* The look of each interval: in this node's turn, or a glance while another walks. */
  const tick = () => look(false);
  setDiskRecheck(async () => {
    const previous = activeKeeper.report;
    await book.relook(previous);
    if (!previous?.low) return;
    const live = await Promise.resolve().then(() => disk()).catch(() => null);
    if (live && Math.min(live.free, live.total) >= diskResume(previous.threshold)) await pass();
  });
  const reserve = (signal?: AbortSignal): Promise<() => void> => book.reserve(() => activeKeeper.report, signal);
  setDiskReserve(reserve);
  const first = setTimeout(() => void tick(), firstMs);
  const timer = setInterval(() => void tick(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
    tick,
    reserve,
    report: (): DiskReport | undefined => book.said(activeKeeper.report),
    tasks: () => tasks,
    /* The budget and the reserve the machine's owner chose, kept in the machine's book for every installation, and a
       look at the disk with them (#2374). */
    async setBudget(change: BudgetChange): Promise<void> {
      await book.setBudget(change);
      await pass();
    },
    /* The company's open tasks as a turn names them. */
    noteTasks(next: TaskStates | undefined): void {
      saveTasks(next);
    },
    /* An agent had a turn here, or a person opened its terminal, now; a job of no agent names none. */
    noteTurn(agent: string | null): void {
      turns.note(agent);
    },
    stop(): void {
      clearTimeout(first);
      clearInterval(timer);
      setDiskRecheck(null);
      setDiskReserve(null);
      book.stop();
      suspendCheckSlots(DISK_HOLD, null);
    },
  };
}

export type DiskCare = ReturnType<typeof startDiskCare>;

/* The word of the machine's owner to its nodes (#2374): a disk budget to keep, or a new look at the disk now. */
export type DiskWord = Extract<ProgramServerMessage, { type: 'disk.budget' | 'disk.measure' }>;
export const isDiskWord = (m: ProgramServerMessage): m is DiskWord => m.type === 'disk.budget' || m.type === 'disk.measure';

/* Keeps the budget the owner chose and looks at the disk with it, or looks at the disk now; the next load says the result. */
export function takeDiskWord(care: Pick<DiskCare, 'setBudget' | 'pass'>, m: DiskWord, log: (line: string) => void): Promise<void> {
  if (m.type === 'disk.measure') return care.pass();
  return care.setBudget({ limitBytes: m.limitBytes, hostReserveBytes: m.hostReserveBytes }).catch((err: unknown) => log(`The disk budget could not be kept: ${errorText(err)}`));
}
