import type { WorkItem } from "@contract";
import { read, save } from "#storage";
import { isDueOn } from "./model";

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
function cleanDue(t: WorkItem): WorkItem {
  if (t.dueOn === undefined || isDueOn(t.dueOn)) return t;
  const { dueOn: _invalid, ...rest } = t;
  return rest;
}
/** The tasks a stored list really holds: invalid entries are dropped and an invalid due date is cleared. */
export function readTasks(raw: unknown): WorkItem[] {
  return Array.isArray(raw) ? raw.filter(validTask).map(cleanDue) : [];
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

/** Saves an edited task list: to the project when there is one, else into this browser's memory with the ledger. */
export function saveTasks<P extends { tasks: WorkItem[] }>({
  server,
  purpose,
  tasks,
  update,
  remember,
  collect,
}: {
  server: { put(key: "workspace/assignments", value: unknown): Promise<boolean>; assignments(next: P): unknown } | undefined;
  purpose: P;
  tasks: WorkItem[];
  update: (next: P) => void;
  remember: (next: P) => void;
  collect: (change: (previous: Ledger) => Ledger) => void;
}) {
  const next = { ...purpose, tasks };
  update(next);
  if (server) void server.put("workspace/assignments", server.assignments(next));
  else {
    remember(next);
    collect((previous) => awardTasks(previous, tasks));
  }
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
