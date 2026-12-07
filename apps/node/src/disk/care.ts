import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { HOST_RESERVE_MIN_BYTES, NODE_DISK_PARTS, TaskStates, admissionWords, admitWrite, hostReserve, measured, type Admission, type DiskMeasure, type DiskReport, type DiskWeight, type MachineDisk } from '@hornhoof/protocol';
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
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener('abort', () => {
      clearTimeout(timer);
      reject(signal.reason as Error);
    }, { once: true });
  });

const gbFree = (bytes: number) => `${Math.floor((bytes / DISK_GB) * 10) / 10} GB`;
const gbNeed = (bytes: number) => `${Math.ceil((bytes / DISK_GB) * 10) / 10} GB`;

/* Why the node takes no new checks or builds now, or null while it has room. */
export function diskReason(report: DiskReport | null): string | null {
  if (!report?.low) return null;
  return `This machine is short of disk space: ${gbFree(report.free)} free, and it needs ${gbNeed(diskRequired(report))} for checks and builds. It takes none until it has room again; turns go on.`;
}

/* The reserve the computer's own disk keeps: the owner's, never more than half the disk, so no word in the shared book holds
   every installation on the computer back for good (#2374); else a twentieth of the disk, at least 15 GB. */
function reserveOf(book: PassBook, host: DiskMeasure): number {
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

/* A node's care of its disk: a pass soon after it starts and every ten minutes, one at a time. While a pass finds the disk
   still short after cleaning, new checks and builds wait, with the reason, and turns go on. The open tasks a turn named stay
   in the node's own folder, so after a restart the finished tasks' copies of an agent with no turn still go. */
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS, ...rest }: Options) {
  const shared = rest.shared === undefined ? sharedDiskDir(env) : rest.shared;
  const ledger = new DiskLedger({ dir: shared ?? dir, log });
  let machine: MachineDisk | undefined;
  /* Since when new turns wait for the disk, kept across passes while they do. */
  let heldSince: string | null = null;
  /* The machine's disk as a whole after a pass: the node's own folders and Docker's build cache go into the book, which
     says what each weight may start; with no book to read, the node decides from its own share alone. */
  const lookAtMachine = async (report: DiskReport): Promise<MachineDisk> => {
    const now = new Date();
    const host = readHostDisk(shared, now);
    const dockerVm = measured('dockerVm', 'node', { total: report.total, free: report.free }, now);
    const ownBytes = NODE_DISK_PARTS.reduce((sum, part) => sum + (report.parts[part] ?? 0), 0);
    const usage = { ownBytes, ...(report.parts.buildCache === undefined ? {} : { dockerBytes: report.parts.buildCache }) };
    let reserve = HOST_RESERVE_MIN_BYTES;
    const decided = await ledger
      .pass(rest.node ?? 'node', usage, book => {
        const made = decide(book, host, dockerVm, report.threshold, now);
        reserve = made.hostReserveBytes;
        return made.admission;
      })
      .catch((err: unknown) => {
        log(`The machine's disk book could not be read, so this node decides from its own share alone: ${err instanceof Error ? err.message : String(err)}`);
        const book: PassBook = { limitBytes: 20_000_000_000, hostReserveBytes: null, usedBytes: usage.ownBytes + (usage.dockerBytes ?? 0), reservedBytes: 0, held: { turn: [], light: [], heavy: [] } };
        const made = decide(book, host, dockerVm, report.threshold, now);
        reserve = made.hostReserveBytes;
        return { book, admission: made.admission };
      });
    const { limitBytes, usedBytes, reservedBytes } = decided.book;
    heldSince = decided.admission.turn.status === 'stopped' ? (heldSince ?? now.toISOString()) : null;
    return { budget: { limitBytes, usedBytes, reservedBytes }, hostReserveBytes: reserve, heldSince, measures: { host, dockerVm }, admission: decided.admission };
  };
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
  const holdByMachine = () => {
    const held = holds(machine);
    suspendCheckSlots(HOST_HOLD, held.every);
    suspendCheckSlots(BUDGET_HOLD, held.heavy, 'heavy');
  };
  let running: Promise<void> | null = null;
  const pass = (): Promise<void> =>
    (running ??= (async () => {
      if (fetchTasks) {
        const fresh = await fetchTasks().catch(() => null);
        if (fresh) saveTasks(fresh);
      }
      const report = await activeKeeper.pass();
      if (report) machine = await lookAtMachine(report);
      return report;
    })()
      .then(
        report => {
          suspendCheckSlots(DISK_HOLD, diskReason(report));
          holdByMachine();
        },
        (err: unknown) => log(`The disk's care failed this time: ${err instanceof Error ? err.message : String(err)}`),
      )
      .finally(() => {
        running = null;
      }));
  let lookedAt = 0;
  setDiskRecheck(async () => {
    const previous = activeKeeper.report;
    const held = holds(machine);
    /* A check asked while the machine holds it back: the computer's measure and the book are read again, without the walk
       of a whole pass, at most twice a minute. */
    if ((held.every || held.heavy) && previous && Date.now() - lookedAt >= RELOOK_MS) {
      lookedAt = Date.now();
      machine = await lookAtMachine(previous);
      holdByMachine();
    }
    if (!previous?.low) return;
    const live = await Promise.resolve().then(() => disk()).catch(() => null);
    if (live && Math.min(live.free, live.total) >= diskResume(previous.threshold)) await pass();
  });
  /* The leases of the room heavy checks keep, renewed while they run. */
  const renewing = new Set<NodeJS.Timeout>();
  /* Keeps a heavy check's room in the machine's budget, which every installation's nodes see, from before it queues until
     it ends, waiting while it does not fit; what admission holds back otherwise, the check's own refusal says, so
     nothing is kept then, nor before the node knows its disk, nor where the book cannot be read. */
  const reserve = async (signal?: AbortSignal): Promise<() => void> => {
    const none = () => {};
    let told = false;
    for (;;) {
      signal?.throwIfAborted();
      const report = activeKeeper.report;
      const now = machine;
      const held = holds(now);
      if (!report || !now || held.every || held.heavy || diskReason(report)) return none;
      const request = { bytes: CHECK_DISK_RESERVE_BYTES, weight: 'heavy' as const };
      const got = await ledger
        .allocate({ installation: rest.node ?? 'node', companyId: null, kind: 'checkTemp', ...request }, book =>
          admitWrite({ budget: { limitBytes: book.limitBytes, usedBytes: book.usedBytes, reservedBytes: book.reservedBytes }, host: now.measures.host, dockerVm: now.measures.dockerVm, hostReserveBytes: now.hostReserveBytes, vmThresholdBytes: report.threshold, request, held: book.held, now: new Date() }),
        )
        .catch((err: unknown) => {
          log(`The machine's disk book could not keep room for a heavy check, which goes on without: ${err instanceof Error ? err.message : String(err)}`);
          return null;
        });
      if (!got) return none;
      if (got.id) {
        const id = got.id;
        const timer = setInterval(() => void ledger.renew(id).catch(() => {}), rest.renewMs ?? RENEW_MS);
        timer.unref();
        renewing.add(timer);
        return () => {
          clearInterval(timer);
          renewing.delete(timer);
          void ledger.release(id).catch((err: unknown) => log(`A heavy check's room could not be given back, which its lease does in half an hour: ${err instanceof Error ? err.message : String(err)}`));
        };
      }
      if (!told) {
        told = true;
        log(`A heavy check waits for room in the machine's disk budget: ${got.admission.reasons.filter(r => r.effect === 'stop').map(admissionWords).join(' ')}`);
      }
      await waitFor(rest.reserveRetryMs ?? RESERVE_RETRY_MS, signal);
    }
  };
  setDiskReserve(reserve);
  const first = setTimeout(() => void pass(), firstMs);
  const timer = setInterval(() => void pass(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
    reserve,
    report: (): DiskReport | undefined => (activeKeeper.report ? { ...activeKeeper.report, ...(machine ? { machine } : {}) } : undefined),
    tasks: () => tasks,
    /* The budget and the reserve the machine's owner chose, kept in the machine's book for every installation, and a
       look at the disk with them (#2374). */
    async setBudget(change: BudgetChange): Promise<void> {
      await ledger.setBudget(change);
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
      for (const timer of renewing) clearInterval(timer);
      renewing.clear();
      suspendCheckSlots(DISK_HOLD, null);
      suspendCheckSlots(HOST_HOLD, null);
      suspendCheckSlots(BUDGET_HOLD, null);
    },
  };
}
