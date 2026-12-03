import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { TaskStates, type DiskReport } from '@hornhoof/protocol';
import { setDiskRecheck, setDiskRefusal } from '../check-queue.js';
import type { JobUser } from '../isolation.js';
import { agentGit } from '../task-copies.js';
import { AgentTurns, copiesRoom, IdleFolders } from './agent-folders.js';
import { checkTemp } from './clean.js';
import { workingCopies } from './copies.js';
import { readDockerDisk } from './docker.js';
import { DiskKeeper, type Disk, type LightRoom } from './keeper.js';
import { testLeftovers } from './leftovers.js';
import { recordings } from './recordings.js';
import { DISK_GB, diskRequired, diskSettings } from './state.js';
import { storeDir } from './store.js';

/* How often a node looks after its disk, and how long after it starts it first does. */
export const DISK_PASS_MS = 10 * 60_000;
const FIRST_PASS_MS = 60_000;
const SETTLE_MS = 30_000;

function lack(room: LightRoom | null, how: string, work: string): string | null {
  if (!room?.low) return null;
  const free = Math.floor((room.free / DISK_GB) * 10) / 10;
  const need = Math.ceil((diskRequired(room) / DISK_GB) * 10) / 10;
  return `This machine is ${how}: it has ${free} of the ${need} GB free that ${work} wait for. Turns go on.`;
}

export function diskReason(report: DiskReport | null): string | null {
  return lack(report, 'short of disk space', 'builds and browser runs');
}

type Options = {
  dir: string;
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
  tmp?: string;
  checkUsers?: { terminal: { user?: JobUser | null } | undefined; product: JobUser | null };
  now?: () => number;
  settleMs?: number;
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

function checkOwnerIds(owner: JobUser | null, { terminal, product }: NonNullable<Options['checkUsers']> = { terminal: undefined, product: null }): number[] {
  return [process.getuid?.(), owner?.uid, terminal?.user?.uid, product?.uid]
    .filter((uid): uid is number => uid !== undefined);
}

/* Full passes wait for an ongoing quick look. Nearby attempts to start a refused check share the same look. */
function diskPasses(run: (brief: boolean) => Promise<void>, shortOfSpace: () => boolean, now: () => number, settleMs: number) {
  let full: Promise<void> | undefined;
  let quick: Promise<void> | undefined;
  let nextLook = -Infinity;
  const pass = (): Promise<void> => (full ??= (quick ?? Promise.resolve())
    .then(() => run(false))
    .finally(() => { full = undefined; }));
  const settle = (): Promise<void> => {
    if (quick) return quick;
    if (full) return full;
    if (!shortOfSpace() || now() < nextLook) return Promise.resolve();
    quick = run(true).finally(() => {
      quick = undefined;
      nextLook = now() + settleMs;
    });
    return quick;
  };
  return { pass, settle };
}

/* A node's care of its disk: a pass soon after it starts and every ten minutes, one at a time. While a pass finds the disk
   still short after cleaning, new work that needs more disk waits and turns go on. The open tasks a turn named stay
   in the node's own folder, so after a restart the finished tasks' copies of an agent with no turn still go. */
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS, tmp = tmpdir(), checkUsers, now = Date.now, settleMs = SETTLE_MS }: Options) {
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
  const owners = checkOwnerIds(owner.user, checkUsers);
  keeper = new DiskKeeper({
    disk,
    settings: diskSettings(env),
    cleaners: [
      checkTemp(dir, checking, testLeftovers({ tmp, owners, checking })),
      workingCopies({ dir, git: agentGit(join(dir, 'work'), owner), tasks: () => tasks, store: storeDir(dir, owner), owner, aggressive: () => keeper?.low ?? false, idle, runningCalls, log }),
      recordings(dir),
    ],
    docker: () => readDockerDisk(dir),
    log,
  });
  const activeKeeper = keeper;
  let stopped = false;
  const run = async (brief: boolean): Promise<void> => {
    try {
      if (!brief && fetchTasks) {
        const fresh = await fetchTasks().catch(() => null);
        if (fresh) saveTasks(fresh);
      }
      if (stopped) return;
      const report = await activeKeeper.pass(brief);
      if (!stopped) setDiskRefusal(lack(activeKeeper.light, 'nearly out of disk space', 'type, lint and selected test checks'), diskReason(report));
    } catch (error) {
      log(`The disk's care failed this time: ${error instanceof Error ? error.message : String(error)}`);
    }
  };
  const { pass, settle } = diskPasses(run, () => activeKeeper.low, now, settleMs);
  setDiskRecheck(settle);
  const first = setTimeout(() => void pass(), firstMs);
  const timer = setInterval(() => void pass(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
    settle,
    report: (): DiskReport | undefined => activeKeeper.report ?? undefined,
    tasks: () => tasks,
    /* The company's open tasks as a turn names them. */
    noteTasks(next: TaskStates | undefined): void {
      saveTasks(next);
    },
    /* An agent had a turn here, or a person opened its terminal, now; a job of no agent names none. */
    noteTurn(agent: string | null): void {
      turns.note(agent);
    },
    stop(): void {
      stopped = true;
      clearTimeout(first);
      clearInterval(timer);
      setDiskRecheck(null);
      setDiskRefusal(null, null);
    },
  };
}
