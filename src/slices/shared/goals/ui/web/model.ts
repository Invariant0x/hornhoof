import type { Member, Subgoal, WorkItem } from "@contract";
import type { Language } from "#locale";
import type { Block, Board } from "./display";

export type Goal = Readonly<{
  title: string;
  tasks: readonly WorkItem[];
  members?: readonly Pick<Member, "id" | "name" | "kind">[];
  subgoals?: readonly Subgoal[];
  /** The done tasks of each sub-goal that have left the board. */
  past?: Readonly<Record<string, number>>;
}>;
export type GoalProps = {
  goal?: Goal;
  board?: Board;
  onDiscuss?: () => void;
  onOverview?: () => void;
  onTasks?: () => void;
  paused?: boolean;
};
export type Status = Exclude<WorkItem["status"], "cancelled">;
export type Task = WorkItem & { status: Status };
// Cancelled work stays in the source assignments but is not part of the goal picture.
export const live = (task: WorkItem): task is Task => task.status !== "cancelled";
const resultOf = (task: WorkItem) => !!task.output?.text.trim();

// Pending assignments are a plan. An active, blocked or completed task, a
// saved output is evidence that work has begun. A handed-off task is
// unfinished and waits for the orchestrator: on its own it is not evidence.
export function hasActivity(goal?: Goal): boolean {
  if (!goal?.title.trim()) return false;
  return goal.tasks.some((task) => live(task) && ((task.status !== "pending" && task.status !== "handed-off") || resultOf(task)));
}
export function summary(goal: Goal) {
  const groups: Record<Status, Task[]> = { active: [], blocked: [], pending: [], done: [], "handed-off": [] };
  const members = new Map(goal.members?.map((m) => [m.id, m]));
  const owners = new Map<string, Task[]>();
  const byGoal = new Map<string, Task[]>();
  const results: Task[] = [];
  const tasks = goal.tasks.filter(live);
  for (const task of tasks) {
    groups[task.status].push(task);
    if (resultOf(task)) results.push(task);
    for (const id of new Set(task.ownerIds.filter(Boolean))) {
      if (!owners.has(id)) owners.set(id, []);
      owners.get(id)!.push(task);
    }
    const id = task.goalId ?? "";
    if (!byGoal.has(id)) byGoal.set(id, []);
    byGoal.get(id)!.push(task);
  }
  const subgoals = goal.subgoals ?? [];
  return {
    groups,
    owners,
    members,
    byGoal,
    results,
    subgoals,
    tasks,
    past: Object.values(goal.past ?? {}).reduce((sum, n) => sum + n, 0),
  };
}
export type Summary = ReturnType<typeof summary>;
export type Reading = { value: number; target?: number };
export function reading(block: Block, data: Summary): Reading | undefined {
  if (block.kind !== "metric" && block.kind !== "progress") return;
  const { source } = block;
  if (block.kind === "progress") {
    const target = data.tasks.length + data.past;
    if (source !== "tasks" || !target) return;
    return { value: data.groups.done.length + data.past, target };
  }
  if (source === "status") return;
  if (source === "owners") return { value: data.owners.size };
  const left = source === "tasks" || source === "done" ? data.past : 0;
  if (source === "tasks" || source === "results" || source === "subgoals")
    return { value: data[source].length + left };
  return { value: data.groups[source].length + left };
}

export function formatReading(metric: Reading, language: Language): string {
  const number = new Intl.NumberFormat(language, { maximumSignificantDigits: 12 });
  const value = number.format(metric.value);
  const target = metric.target === undefined ? "" : " / " + number.format(metric.target);
  return value + target;
}
