import type { Subgoal, WorkItem } from "@contract";
import { read, save } from "#storage";
import { emptyBoard, normaliseBoard, type Board } from "./display";

export type Purpose = {
  subgoals?: Subgoal[];
  /** Read from the board: the done tasks of each sub-goal that have left it. */
  past?: Record<string, number>;
  result?: string;
  title: string;
  board: Board;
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
  return { title, board: normaliseBoard(saved?.board), tasks: readTasks(saved?.tasks), result: saved?.result };
}
export function remember(value: Purpose) {
  save(slot(value.title), value);
  save("current-goal", value.title);
  return value;
}
/** The purpose of a project from its goal and assignments records. */
export function purposeFrom(
  goal: { title?: string; result?: string; board?: unknown } | undefined,
  work: { items?: WorkItem[]; subgoals?: Subgoal[]; past?: Record<string, number> } | undefined,
  title: string,
): Purpose {
  return {
    title: goal?.title ?? title,
    result: goal?.result,
    board: normaliseBoard(goal?.board),
    tasks: work?.items ?? [],
    subgoals: work?.subgoals ?? [],
    past: work?.past,
  };
}

/** The `shared/goals` record of a purpose: its title, result and board plus the captain's name and onboarding state. */
export const goalRecord = (next: Purpose, name: string, onboarded: boolean, confirmed: boolean) => ({
  title: next.title,
  result: next.result,
  board: next.board,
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

/** The board shown: the purpose's once it is confirmed, an empty one before. */
export function boardShown(purpose: Purpose, confirmed: boolean): Board {
  return confirmed ? purpose.board : emptyBoard();
}

/** The goal the overview and the board proposal work from: empty until the purpose is confirmed. */
export function goalOf<M>(purpose: Purpose, confirmed: boolean, members: M): {
  title: string;
  tasks: WorkItem[];
  members: M;
  subgoals?: Subgoal[];
  past?: Record<string, number>;
} {
  return {
    title: confirmed ? purpose.title : "",
    tasks: confirmed ? purpose.tasks : [],
    members,
    subgoals: confirmed ? purpose.subgoals : [],
    past: confirmed ? purpose.past : undefined,
  };
}

/** What a board proposal depends on: the officer's connected account, when it shows the mission display; else nothing. */
export function boardProposalKey(
  confirmed: boolean,
  account: { id: string; profileId?: string; machineId?: string } | undefined,
  officerSkills: readonly string[] | undefined,
): string {
  return confirmed && account && officerSkills?.includes("mission-display")
    ? JSON.stringify([account.id, account.profileId, account.machineId])
    : "";
}

/** Whether the overview page shows: the board has blocks and the goal has activity. */
export function overviewShown(board: Board, active: boolean): boolean {
  return board.blocks.length > 0 && active;
}

/** The goal record of a new ship: named, no purpose yet, an empty board, onboarding unfinished. */
export const initialGoal = (ship: string) => ({ name: ship, title: "", board: emptyBoard(), onboarded: false });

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
