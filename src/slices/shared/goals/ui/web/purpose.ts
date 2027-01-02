import type { Subgoal, WorkItem } from "@contract";
import { read, save } from "#storage";

export type Purpose = {
  subgoals?: Subgoal[];
  /** Read from the assignments board: the done tasks of each sub-goal that have left it. */
  past?: Record<string, number>;
  result?: string;
  title: string;
  tasks: WorkItem[];
};
const slot = (title: string) => "goal:" + title.trim().toLowerCase();
export const lastTitle = () => {
  const previous = read("current-goal");
  return typeof previous === "string" && previous.trim().length <= 140 ? previous.trim() : "";
};
/** The purpose this browser remembers; the tasks are read by the assignments rules the host passes in. */
export function loadPurpose(title: string, readTasks: (raw: unknown) => WorkItem[]): Purpose {
  const saved = read(slot(title)) as Purpose | null;
  return { title, tasks: readTasks(saved?.tasks), result: saved?.result };
}
export function remember(value: Purpose) {
  save(slot(value.title), value);
  save("current-goal", value.title);
  return value;
}
/** The purpose of a project from its goal and assignments records. */
export function purposeFrom(
  goal: { title?: string; result?: string } | undefined,
  work: { items?: WorkItem[]; subgoals?: Subgoal[]; past?: Record<string, number> } | undefined,
  title: string,
): Purpose {
  return {
    title: goal?.title ?? title,
    result: goal?.result,
    tasks: work?.items ?? [],
    subgoals: work?.subgoals ?? [],
    past: work?.past,
  };
}

/** The `shared/goals` record of a purpose: its title and result plus the captain's name and onboarding state. */
export const goalRecord = (next: Purpose, name: string, onboarded: boolean, confirmed: boolean) => ({
  title: next.title,
  result: next.result,
  name,
  onboarded,
  confirmed,
});

/** Saves a purpose: to the project when there is one, else into this browser's memory. */
export function savePurpose(
  server: { put(key: "shared/goals", value: unknown): Promise<boolean> } | undefined,
  next: Purpose,
  record: ReturnType<typeof goalRecord>,
): Promise<boolean> {
  if (server) return server.put("shared/goals", record);
  remember(next);
  return Promise.resolve(true);
}

/** Whether a press of the display opens the overview: there is a goal. Before that it opens the discussion. */
export function overviewShown(goal: { title: string }): boolean {
  return !!goal.title.trim();
}

/** The goal record of a new ship: named, no purpose yet, onboarding unfinished. */
export const initialGoal = (ship: string) => ({ name: ship, title: "", onboarded: false });

/** A project's goal record: the captain's ship name, onboarding and confirmation as saved. */
type SavedGoal = { name?: string; title?: string; onboarded?: boolean; confirmed?: boolean } | undefined;

/** The title the purpose starts from: the project's saved title, or the one this browser remembers. */
export const startTitle = (hosted: boolean, saved: SavedGoal, remembered: () => string) =>
  hosted ? (saved?.title ?? "") : remembered();

/** Whether the captain has been through the start: onboarded or confirmed on the project, else this browser's note or an art page. */
export const hasStarted = (saved: SavedGoal, hosted: boolean, artOnly: boolean, noted: boolean) =>
  !!saved?.onboarded || !!saved?.confirmed || (!hosted && (artOnly || noted));

/** Whether the purpose is confirmed on the project. */
export const isConfirmed = (saved: SavedGoal) => !!saved?.confirmed;

/** The title of the confirmed purpose; none until confirmed, or when it is empty. */
export const confirmedTitle = (purpose: Purpose, confirmed: boolean) => (confirmed ? purpose.title || undefined : undefined);
