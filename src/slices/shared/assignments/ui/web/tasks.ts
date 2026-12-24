import type { Subgoal, WorkItem } from "@contract";
import { read, save } from "#storage";
import { isCriteriaText, isDifficulty, isDueOn } from "./model";

function validTask(t: WorkItem) {
  return (
    !!t &&
    typeof t.id === "string" &&
    typeof t.title === "string" &&
    typeof t.detail === "string" &&
    Array.isArray(t.ownerIds) &&
    t.ownerIds.every((id) => typeof id === "string") &&
    ["active", "pending", "done", "blocked", "cancelled", "handed-off"].includes(t.status)
  );
}
function cleanTask(t: WorkItem): WorkItem {
  let next = t;
  if (next.dueOn !== undefined && !isDueOn(next.dueOn)) {
    const { dueOn: _invalid, ...rest } = next;
    next = rest;
  }
  if (next.difficulty !== undefined && !isDifficulty(next.difficulty)) {
    const { difficulty: _invalid, ...rest } = next;
    next = rest;
  }
  if (next.acceptanceCriteria !== undefined && !isCriteriaText(next.acceptanceCriteria)) {
    const { acceptanceCriteria: _invalid, ...rest } = next;
    next = rest;
  }
  return next;
}
/** The tasks a stored list really holds: invalid entries are dropped and invalid optional fields are cleared. */
export function readTasks(raw: unknown): WorkItem[] {
  return Array.isArray(raw) ? raw.filter(validTask).map(cleanTask) : [];
}

// The offline art viewer remembers already completed work just like the server.
type Ledger = { completed: string[]; best: number };
export function localLedger(): Ledger {
  const old = read("materials") as Ledger | null;
  return old && Array.isArray(old.completed) && Number.isInteger(old.best) ? old : { completed: [], best: 0 };
}
export function awardTasks(ledger: Ledger, items: WorkItem[]) {
  const keys = new Set(
    ledger.completed.map((key) => {
      try {
        const old = JSON.parse(key);
        if (Array.isArray(old) && typeof old[1] === "string") return old[1];
      } catch {
        /* Existing task ID. */
      }
      return key;
    }),
  );
  for (const item of items) if (item.status === "done") keys.add(item.id);
  const next = { ...ledger, completed: [...keys] };
  save("materials", next);
  return next;
}

/** Saves an edited task list: to the project when there is one (answering whether it took it), else into this browser's memory with the ledger. */
export function saveTasks<P extends { tasks: WorkItem[]; subgoals?: Subgoal[] }>({
  server,
  purpose,
  tasks,
  update,
  remember,
  collect,
}: {
  server:
    | {
        put(key: "shared/assignments", value: unknown): Promise<boolean>;
        assignments(next: P): unknown;
        /** The record of the tasks as the project last held it, when the host can say. */
        work?(): { items: WorkItem[]; subgoals?: Subgoal[] } | undefined;
      }
    | undefined;
  purpose: P;
  tasks: WorkItem[];
  /** The host's state setter: the next board, or what makes it from the board shown now. */
  update: (next: P | ((now: P) => P)) => void;
  remember: (next: P) => void;
  collect: (change: (previous: Ledger) => Ledger) => void;
}): Promise<boolean> {
  const next = { ...purpose, tasks };
  update(next);
  // Whether the project took it: `false` when it refused (e.g. 422, a repository its department does not allow).
  if (server) {
    // A refused or failed save: no unsaved task stays on the board. It shows the tasks the project holds now,
    // never those from before the edit: others may have saved since, and the next save would wipe that. The
    // rest of the board stays as shown. Without a record of the tasks the board goes back as it was.
    const restore = () => {
      const held = server.work?.();
      if (!held) return update(purpose);
      update((now) => ({ ...now, tasks: readTasks(held.items), subgoals: held.subgoals ?? [] }));
    };
    return server.put("shared/assignments", server.assignments(next)).then(
      (took) => {
        if (!took) restore();
        return took;
      },
      (error: unknown) => {
        restore();
        throw error;
      },
    );
  }
  remember(next);
  collect((previous) => awardTasks(previous, tasks));
  return Promise.resolve(true);
}

/** Whether a requested launch may run: the task has the agent among its owners, the project is linked and running. */
export function mayLaunch(
  tasks: readonly WorkItem[],
  launch: { taskId: string; agentId: string },
  state: { canLink: boolean; paused: boolean },
): WorkItem | undefined {
  const task = tasks.find((t) => t.id === launch.taskId);
  return task?.ownerIds.includes(launch.agentId) && state.canLink && !state.paused ? task : undefined;
}

/** Materials earned by this browser: three for each completed task of the ledger. */
export const earnedMaterials = (ledger: { completed: readonly unknown[] }) => 3 * ledger.completed.length;

/** The text of a finished task a captain can send to the phone; none when it has no readable output. */
export function phoneText(task: WorkItem): string | undefined {
  const text = task.output?.text;
  return text?.trim() ? text : undefined;
}
