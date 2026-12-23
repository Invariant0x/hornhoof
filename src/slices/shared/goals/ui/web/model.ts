import type { Member, Subgoal, WorkItem } from "@contract";
import type { Language } from "#locale";
import type { Block, Board } from "./display";

export type Fact = Readonly<{
  id: string;
  label: string;
  value: number;
  unit?: string;
  target?: number;
}>;
export type Goal = Readonly<{
  title: string;
  tasks: readonly WorkItem[];
  members?: readonly Pick<Member, "id" | "name" | "kind">[];
  subgoals?: readonly Subgoal[];
  facts?: readonly Fact[];
  started?: boolean;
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
const validFact = (f: Fact) => !!f.id && !!f.label.trim() && Number.isFinite(f.value);
const resultOf = (task: WorkItem) => !!task.output?.text.trim();

// Pending assignments are a plan. An active, blocked or completed task, a
// saved output, or an actual measurement is evidence that work has begun. A handed-off task is
// unfinished and waits for the orchestrator: on its own it is not evidence.
export function hasActivity(goal?: Goal): boolean {
  if (!goal?.title.trim() || goal.started === false) return false;
  return (
    !!goal.facts?.some(validFact) ||
    goal.tasks.some((task) => live(task) && ((task.status !== "pending" && task.status !== "handed-off") || resultOf(task))) ||
    (goal.started === true && goal.tasks.some(live))
  );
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
    facts: goal.facts ?? [],
  };
}
export type Summary = ReturnType<typeof summary>;
export type Reading = { value: number; target?: number; unit?: string; label?: string };
export function reading(block: Block, data: Summary): Reading | undefined {
  if (block.kind !== "metric" && block.kind !== "progress") return;
  const { source } = block;
  if (source === "fact") {
    const matches = data.facts.filter((f) => f.id === block.fact && validFact(f));
    if (matches.length !== 1) return;
    const { value, target, unit, label } = matches[0]!;
    if (block.kind === "progress" && (!Number.isFinite(target) || !target || target <= 0)) return;
    return { value, unit, label, target: block.kind === "progress" ? target : undefined };
  }
  if (block.kind === "progress") {
    if (source !== "tasks" || !data.tasks.length) return;
    return { value: data.groups.done.length, target: data.tasks.length };
  }
  if (source === "status") return;
  if (source === "owners") return { value: data.owners.size };
  if (source === "tasks" || source === "results" || source === "subgoals")
    return { value: data[source].length };
  return { value: data.groups[source].length };
}

export function formatReading(metric: Reading, language: Language): string {
  const number = new Intl.NumberFormat(language, { maximumSignificantDigits: 12 });
  const value = number.format(metric.value);
  const target = metric.target === undefined ? "" : " / " + number.format(metric.target);
  return value + target + (metric.unit ? " " + metric.unit : "");
}
