import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { TaskStates, type DiskReport } from '@hornhoof/protocol';
import { setDiskRecheck, suspendCheckSlots } from '../check-queue.js';
import type { JobUser } from '../isolation.js';
import { agentGit } from '../task-copies.js';
import { AgentTurns, copiesRoom, IdleFolders } from './agent-folders.js';
import { checkTemp } from './clean.js';
import { workingCopies } from './copies.js';
import { readDockerDisk } from './docker.js';
import { DiskKeeper, type Disk } from './keeper.js';
import { recordings } from './recordings.js';
import { DISK_GB, diskRequired, diskResume, diskSettings } from './state.js';
import { storeDir } from './store.js';

/* How often a node looks after its disk, and how long after it starts it first does. */
export const DISK_PASS_MS = 10 * 60_000;
const FIRST_PASS_MS = 60_000;
/* The key new checks are held back by while the disk is short, beside the process groups that clean up after a check. */
const DISK_HOLD = 0;

const gbFree = (bytes: number) => `${Math.floor((bytes / DISK_GB) * 10) / 10} GB`;
const gbNeed = (bytes: number) => `${Math.ceil((bytes / DISK_GB) * 10) / 10} GB`;

/* Why the node takes no new checks or builds now, or null while it has room. */
export function diskReason(report: DiskReport | null): string | null {
  if (!report?.low) return null;
  return `This machine is short of disk space: ${gbFree(report.free)} free, and it needs ${gbNeed(diskRequired(report))} for checks and builds. It takes none until it has room again; turns go on.`;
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
export function startDiskCare({ dir, owner, env = process.env, checking, log, disk, readTasks: fetchTasks, busy, runningCalls, everyMs = DISK_PASS_MS, firstMs = FIRST_PASS_MS }: Options) {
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
  const pass = (): Promise<void> =>
    (running ??= (async () => {
      if (fetchTasks) {
        const fresh = await fetchTasks().catch(() => null);
        if (fresh) saveTasks(fresh);
      }
      return activeKeeper.pass();
    })()
      .then(
        report => suspendCheckSlots(DISK_HOLD, diskReason(report)),
        (err: unknown) => log(`The disk's care failed this time: ${err instanceof Error ? err.message : String(err)}`),
      )
      .finally(() => {
        running = null;
      }));
  setDiskRecheck(async () => {
    const previous = activeKeeper.report;
    if (!previous?.low) return;
    const live = await Promise.resolve().then(() => disk()).catch(() => null);
    if (live && Math.min(live.free, live.total) >= diskResume(previous.threshold)) await pass();
  });
  const first = setTimeout(() => void pass(), firstMs);
  const timer = setInterval(() => void pass(), everyMs);
  first.unref();
  timer.unref();
  return {
    pass,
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
      clearTimeout(first);
      clearInterval(timer);
      setDiskRecheck(null);
      suspendCheckSlots(DISK_HOLD, null);
    },
  };
}
