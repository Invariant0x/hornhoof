import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { CHECK_DISK_RESERVE_BYTES, DISK_BUDGET_DEFAULT_BYTES, HOST_RESERVE_MIN_BYTES, NODE_DISK_PARTS, TaskStates, admissionWords, admitWrite, budgetCeiling, hostReserve, measured, type Admission, type AdmitInput, type DiskMeasure, type DiskReport, type DiskWeight, type MachineDisk } from '@hornhoof/protocol';
import type { ProgramServerMessage } from '@hornhoof/protocol/program-operator';
import { setDiskRecheck, setDiskReserve, suspendCheckSlots } from '../check-queue.js';
import type { JobUser } from '../isolation.js';
import { agentGit } from '../task-copies.js';
import { AgentTurns, copiesRoom, IdleFolders } from './agent-folders.js';
import { checkTemp } from './clean.js';
import { workingCopies } from './copies.js';
import { readDockerDisk } from './docker.js';
import { readHostDisk, sharedDiskDir } from './host.js';
import { DiskKeeper, type Disk, type LightRoom } from './keeper.js';
import { DiskLedger, groupOf, type Admissions, type BudgetChange, type PassBook } from './ledger.js';
import { testLeftovers } from './leftovers.js';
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
  /* The machine's temporary folder, where the test helpers leave what a killed run did not remove. */
  tmp?: string;
  /* Where the machine's processes are read, which hold the folders in it: /proc. */
  proc?: string;
  /* The time, and how long after a pass a refused check may ask for another. */
  now?: () => number;
  settleMs?: number;
};

/* The folders of the users that run checks here, and of the node itself, are the ones it takes from the temporary folder. */
function leftovers(tmp: string | undefined, user: JobUser | null, checking: () => boolean, proc: string | undefined) {
  const owners = [process.getuid?.(), user?.uid].filter((uid): uid is number => uid !== undefined);
  return testLeftovers({ tmp: tmp ?? tmpdir(), owners, checking, proc });
}

/* A full pass: the open tasks as Hornhoof has them now, the keeper's pass, and what it found in the machine's book. */
async function fullPass(keeper: DiskKeeper, book: MachineBook, refresh: () => Promise<void>): Promise<DiskReport | null> {
  await refresh();
  const report = await keeper.pass();
  await book.look(report);
  return report;
}

/* The node's disk as a check sees it: a light one of types, style or named test files needs only its own few GB of it free
   (#2083), and the machine's admission holds it to that, as to all else it says (#2374). */
function seenBy(keeper: DiskKeeper, light: boolean): DiskReport | null {
  const report = keeper.report, room = keeper.light;
  return light && report && room ? { ...report, threshold: room.threshold, low: room.low } : report;
}

/* The passes of a care, one at a time: a full pass, which a node makes every ten minutes, and a quick look, which a refused
   check asks for and which a pass of any kind ends for a while. Whoever asks while one is under way gets that one. */
function passes(keeper: DiskKeeper, book: MachineBook, log: (line: string) => void, refresh: () => Promise<void>, now: () => number = Date.now, settleMs: number = SETTLE_MS) {
  const hold = (report: DiskReport | null) => {
    const floor = floorReason(keeper.light);
    suspendCheckSlots(DISK_HOLD, diskReason(report, floor !== null), 'heavy');
    suspendCheckSlots(FLOOR_HOLD, floor);
    book.hold();
  };
  let running: Promise<void> | null = null, quick = false, endedAt = 0;
  /* A full pass first takes the open tasks as Hornhoof has them now, so finished copies go before the threshold, and then
     puts what it found into the machine's book (#2374). */
  const run = (brief: boolean): Promise<void> => (brief ? Promise.resolve().then(() => keeper.pass(true)) : fullPass(keeper, book, refresh)).then(
    report => hold(report),
    (err: unknown) => log(`The disk's care failed this time: ${err instanceof Error ? err.message : String(err)}`),
  );
  const start = (job: Promise<void>): Promise<void> => {
    const next: Promise<void> = job.finally(() => {
      if (running === next) running = null;
      endedAt = now();
    });
    return (running = next);
  };
  return {
    /* A full pass waits for a quick look under way. */
    pass(): Promise<void> {
      if (running && !quick) return running;
      const after = running;
      quick = false;
      return start((after ?? Promise.resolve()).then(() => run(false)));
    },
    settle(): Promise<void> {
      if (running) return running;
      if (now() - endedAt < settleMs) return Promise.resolve();
      quick = true;
      return start(run(true));
    },
  };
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

type BookOptions = Pick<Options, 'dir' | 'log' | 'shared' | 'node' | 'company' | 'reserveRetryMs' | 'renewMs'> & { env: Record<string, string | undefined> };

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
  private readonly log: (line: string) => void;
  private lookedAt = 0;
  /* The report last said, with the node's report and the machine's disk it was made of. */
  private told: { report: DiskReport; machine: MachineDisk | undefined; said: DiskReport } | null = null;
  /* The leases of the room heavy checks keep, renewed while they run. */
  private readonly renewing = new Set<NodeJS.Timeout>();

  constructor(options: BookOptions) {
    this.shared = options.shared === undefined ? sharedDiskDir(options.env) : options.shared;
    this.ledger = new DiskLedger({ dir: this.shared ?? options.dir, log: options.log });
    this.node = options.node ?? 'node';
    this.company = options.company ?? null;
    this.retryMs = options.reserveRetryMs ?? RESERVE_RETRY_MS;
    this.renewMs = options.renewMs ?? RENEW_MS;
    this.log = options.log;
  }

  /* The machine's disk as a whole after a pass: the node's own folders and Docker's build cache go into the book, which
     says what each weight may start; with no book to read, the node decides from its own share alone. Since when new
     turns wait for the disk is kept across passes while they do. */
  async look(report: DiskReport | null): Promise<void> {
    if (!report) return;
    const now = new Date();
    const host = readHostDisk(this.shared, now);
    const dockerVm = measured('dockerVm', 'node', { total: report.total, free: report.free }, now);
    const usage = usageOf(report);
    let reserve = HOST_RESERVE_MIN_BYTES;
    const decideBy = (book: PassBook): Admissions => {
      const made = decide(book, host, dockerVm, report.threshold, now);
      reserve = made.hostReserveBytes;
      return made.admission;
    };
    const decided = await this.ledger.pass({ node: this.node, company: this.company }, usage, decideBy).catch((err: unknown) => {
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
    suspendCheckSlots(BUDGET_HOLD, held.heavy, 'budget');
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
        const at = new Date();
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
   still short after cleaning, new heavy work waits, and every check once not even a light one has room, with the reason, and
   turns go on. A check that meets a refusal first asks for a quick look: what the test helpers left in the temporary folder
   goes if nothing holds it, the disk is read again, and the check is refused only if it is still short. The open tasks a turn
   named stay in the node's own folder, so after a restart the finished tasks' copies of an agent with no turn still go. */
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS, tmp, proc, now, settleMs, ...rest }: Options) {
  const companyFile = join(dir, 'disk-company.json');
  const book = new MachineBook({ dir, env, log, ...rest, company: rest.company ?? readCompany(companyFile) });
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
      checkTemp(dir, checking, leftovers(tmp, owner.user, checking, proc), { proc, remove: removeOwned, log }),
      workingCopies({ dir, git: agentGit(join(dir, 'work'), owner), tasks: () => tasks, store: storeDir(dir, owner), owner, aggressive: () => keeper?.low ?? false, idle, runningCalls, log }),
      recordings(dir),
    ],
    docker: () => readDockerDisk(dir),
    log,
  });
  const activeKeeper = keeper;
  const { pass, settle } = passes(activeKeeper, book, log, async () => {
    if (!fetchTasks) return;
    const fresh = await fetchTasks().catch(() => null);
    if (fresh) saveTasks(fresh);
  }, now, settleMs);
  /* A check that meets a refusal asks the care to look again. Where the disk already has its room back, as a tenth above
     the threshold, a full pass lifts the hold; where not, a quick look removes what the test helpers left and reads it once
     more. */
  setDiskRecheck(async () => {
    const previous = activeKeeper.report;
    await book.relook(previous);
    if (!previous?.low) return;
    const live = await Promise.resolve().then(() => disk()).catch(() => null);
    if (live && Math.min(live.free, live.total) >= diskResume(previous.threshold)) await pass();
    else await settle();
  });
  /* Before the room of a check is refused for Docker's disk, a quick look removes what test runs left and reads the disk
     again, and the book takes what it found, so the room is judged on that and not on the last full pass (#2083). */
  const lookAgain = async (): Promise<void> => {
    await settle();
    await book.look(activeKeeper.report);
    book.hold();
  };
  const reserve = (signal?: AbortSignal, light = false): Promise<() => void> => book.reserve(() => seenBy(activeKeeper, light), signal, lookAgain);
  setDiskReserve(reserve);
  const first = setTimeout(() => void pass(), firstMs);
  const timer = setInterval(() => void pass(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
    reserve,
    settle,
    report: (): DiskReport | undefined => book.said(activeKeeper.report),
    tasks: () => tasks,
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
        log(`The company this node serves could not be kept for the disk's care: ${err instanceof Error ? err.message : String(err)}`);
      }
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
      suspendCheckSlots(FLOOR_HOLD, null);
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
  return care.setBudget({ companyId: m.companyId, limitBytes: m.limitBytes, hostReserveBytes: m.hostReserveBytes }).catch((err: unknown) => log(`The disk budget could not be kept: ${errorText(err)}`));
}
