import { expect, test, vi } from "vitest";
import type { Subgoal, WorkItem } from "@contract";
import { taskSubmitter, whenSaved } from "../ui/web/repositories";
import { awardTasks, readTasks, saveTasks } from "../ui/web/tasks";
import { first } from "./support";

const task = (extra: Partial<WorkItem> = {}): WorkItem =>
  ({ id: "t1", title: "T", detail: "D", ownerIds: ["a"], status: "active", ...extra }) as WorkItem;

test("a stored task list keeps only valid tasks and clears an invalid due date", () => {
  const kept = readTasks([task(), { id: 1 }, task({ id: "t2", dueOn: "not-a-date" }), task({ id: "t3", status: "weird" as never })]);
  expect(kept.map((t) => t.id)).toEqual(["t1", "t2"]);
  expect(kept[1]).not.toHaveProperty("dueOn");
  expect(readTasks("nope")).toEqual([]);
});

test("completed work is remembered by task id, also from old composite keys", () => {
  const next = awardTasks({ completed: [JSON.stringify(["x", "old"])], best: 0 }, [task({ status: "done" })]);
  expect(next.completed.sort()).toEqual(["old", "t1"]);
});

test("an edited task list goes to the project when there is one, else into the browser memory and the ledger", async () => {
  const { saveTasks } = await import("../ui/web/tasks");
  const purpose = { title: "T", tasks: [] as WorkItem[] };
  const put = vi.fn(async () => true);
  const update = vi.fn();
  const remember = vi.fn();
  const collect = vi.fn();
  const done = [task({ status: "done" })];
  saveTasks({ server: { put, assignments: (next) => ({ items: next.tasks }) }, purpose, tasks: done, update, remember, collect });
  expect(update).toHaveBeenCalledWith({ title: "T", tasks: done });
  expect(put).toHaveBeenCalledWith("shared/assignments", { items: done });
  expect(remember).not.toHaveBeenCalled();
  saveTasks({ server: undefined, purpose, tasks: done, update, remember, collect });
  expect(remember).toHaveBeenCalledWith({ title: "T", tasks: done });
  expect(collect).toHaveBeenCalledTimes(1);
});

test("saving answers whether the project took the list: false when it refused it (422), true offline", async () => {
  const { saveTasks } = await import("../ui/web/tasks");
  const purpose = { title: "T", tasks: [] as WorkItem[] };
  const tasks = [task({ repository: { departmentId: "web", repositoryId: "gone" } })];
  const quiet = { update: vi.fn(), remember: vi.fn(), collect: vi.fn() };
  const refused = vi.fn(async () => false);
  const server = { put: refused, assignments: (next: typeof purpose) => ({ items: next.tasks }) };
  expect(await saveTasks({ server, purpose, tasks, ...quiet })).toBe(false);
  expect(await saveTasks({ server: { ...server, put: vi.fn(async () => true) }, purpose, tasks, ...quiet })).toBe(true);
  expect(await saveTasks({ server: undefined, purpose, tasks, ...quiet })).toBe(true);
});

test("a refused save puts the board back as it was: no unsaved task stays on it", async () => {
  const { saveTasks } = await import("../ui/web/tasks");
  const purpose = { title: "T", tasks: [task()] };
  const tasks = [...purpose.tasks, task({ id: "t-new", repository: { departmentId: "web", repositoryId: "gone" } })];
  const update = vi.fn();
  const quiet = { remember: vi.fn(), collect: vi.fn() };
  const assignments = (next: typeof purpose) => ({ items: next.tasks });
  expect(await saveTasks({ server: { put: vi.fn(async () => false), assignments }, purpose, tasks, update, ...quiet })).toBe(false);
  expect(update).toHaveBeenLastCalledWith(purpose);
  // A save that cannot reach the project at all is undone the same way, and still fails.
  update.mockClear();
  const offline = vi.fn(async () => Promise.reject(new Error("offline")));
  await expect(saveTasks({ server: { put: offline, assignments }, purpose, tasks, update, ...quiet })).rejects.toThrow("offline");
  expect(update).toHaveBeenLastCalledWith(purpose);
  // A save that went through leaves the new list on the board.
  update.mockClear();
  expect(await saveTasks({ server: { put: vi.fn(async () => true), assignments }, purpose, tasks, update, ...quiet })).toBe(true);
  expect(update).toHaveBeenCalledTimes(1);
  expect(update).toHaveBeenLastCalledWith({ ...purpose, tasks });
});

test("a launch runs only for an owner of the task, in a linked and running project", async () => {
  const { mayLaunch } = await import("../ui/web/tasks");
  const tasks = [task({ id: "t1", ownerIds: ["a"] })];
  const free = { canLink: true, paused: false };
  expect(mayLaunch(tasks, { taskId: "t1", agentId: "a" }, free)?.id).toBe("t1");
  expect(mayLaunch(tasks, { taskId: "t1", agentId: "b" }, free)).toBeUndefined();
  expect(mayLaunch(tasks, { taskId: "zz", agentId: "a" }, free)).toBeUndefined();
  expect(mayLaunch(tasks, { taskId: "t1", agentId: "a" }, { canLink: false, paused: false })).toBeUndefined();
  expect(mayLaunch(tasks, { taskId: "t1", agentId: "a" }, { canLink: true, paused: true })).toBeUndefined();
});

test("three materials per completed task, and only a readable output goes to the phone", async () => {
  const { earnedMaterials, phoneText } = await import("../ui/web/tasks");
  expect(earnedMaterials({ completed: ["a", "b"] })).toBe(6);
  expect(phoneText(task({ output: { text: "  hi " } as never }))).toBe("  hi ");
  expect(phoneText(task({ output: { text: "   " } as never }))).toBeUndefined();
  expect(phoneText(task({}))).toBeUndefined();
});

test("readTasks clears invalid difficulty and readiness criteria while preserving valid acceptance", () => {
  const acc = {
    id: "acc:4:site:t1",
    acceptedBy: "owner",
    acceptedAt: 100,
    resultHash: "abc",
    outputAgentId: "a",
    outputAt: 90,
    difficulty: 7,
    goalId: "g1",
    contributions: [{ memberId: "a", share: 100 }],
  };
  const kept = readTasks([
    task({ id: "ok", difficulty: 8, acceptanceCriteria: "Check sum", acceptance: acc }),
    task({ id: "bad0", difficulty: 0 }),
    task({ id: "bad11", difficulty: 11 }),
    task({ id: "badFloat", difficulty: 3.5 }),
    task({ id: "badCriteria", acceptanceCriteria: "x".repeat(2001) }),
  ]);
  expect(kept[0]?.difficulty).toBe(8);
  expect(kept[0]?.acceptanceCriteria).toBe("Check sum");
  expect(kept[0]?.acceptance).toEqual(acc);
  for (const id of ["bad0", "bad11", "badFloat"]) {
    expect(kept.find((t) => t.id === id)).not.toHaveProperty("difficulty");
  }
  expect(kept.find((t) => t.id === "badCriteria")).not.toHaveProperty("acceptanceCriteria");
});

test("F91: reading and saving a task list keep the repository and the review as stored", async () => {
  const { saveTasks } = await import("../ui/web/tasks");
  const stored = task({
    repository: { departmentId: "d1", repositoryId: "r1" },
    review: {
      reviewerId: "r",
      status: "approved",
      version: { resultHash: "a".repeat(64), at: 1000, commit: "c0ffee" },
      models: { author: { provider: "Claude", model: "opus" }, reviewer: { provider: "Codex", model: "gpt" } },
      at: 1001,
    },
  });
  const read = first(readTasks([stored]), "the stored task");
  expect(read.repository).toEqual(stored.repository);
  expect(read.review).toEqual(stored.review);
  const put = vi.fn(async () => true);
  const none: WorkItem[] = [];
  saveTasks({
    server: { put, assignments: (next) => ({ items: next.tasks }) },
    purpose: { tasks: none },
    tasks: [read],
    update: vi.fn(),
    remember: vi.fn(),
    collect: vi.fn(),
  });
  expect(put).toHaveBeenCalledWith("shared/assignments", { items: [stored] });
});

// A refused save must not put the board from before the edit over what others saved since.
type Board = { title: string; tasks: WorkItem[]; subgoals: Subgoal[] };

/** The screen's state as React holds it: an update is the next board or makes it from the one shown. */
function screen(start: Board) {
  let now = start;
  const update = vi.fn((next: Board | ((was: Board) => Board)) => {
    now = typeof next === "function" ? next(now) : next;
  });
  return { now: () => now, update };
}

/** A project whose saves are answered by the test; `held` is the last record of the tasks it knows. */
function project(start: WorkItem[]) {
  const answers: { resolve: (took: boolean) => void; reject: (error: Error) => void }[] = [];
  const state = { held: { items: start, subgoals: [] as Subgoal[] } };
  const server = {
    put: vi.fn(
      (_key: "shared/assignments", _value: unknown) =>
        new Promise<boolean>((resolve, reject) => answers.push({ resolve, reject })),
    ),
    assignments: (next: Board) => ({ items: next.tasks }),
    work: () => state.held,
  };
  return { server, state, answer: () => first(answers.splice(0, 1), "a waiting save") };
}

const start = (): WorkItem[] => [task(), task({ id: "t2" })];
const meanwhile = (): { items: WorkItem[]; subgoals: Subgoal[] } => ({
  items: [
    task({ output: { agentId: "a", text: "A result saved meanwhile", at: 1 } }),
    task({ id: "t2", detail: "Another's edit" }),
  ],
  subgoals: [{ id: "g1", title: "Saved meanwhile", reason: "" }],
});
const quiet = { remember: vi.fn(), collect: vi.fn() };

/** Edits `id` on the shown board and saves it. */
function edit(shown: ReturnType<typeof screen>, server: ReturnType<typeof project>["server"], id: string, detail: string) {
  const purpose = shown.now();
  const tasks = purpose.tasks.map((row) => (row.id === id ? { ...row, detail } : row));
  return saveTasks({ server, purpose, tasks, update: shown.update, ...quiet });
}

test.each(["refused", "failed"])("a %s save shows what the project holds now, and the next edit keeps it", async (how) => {
  const { server, state, answer } = project(start());
  const shown = screen({ title: "T", tasks: start(), subgoals: [] });
  const saved = edit(shown, server, "t1", "Ours");
  state.held = meanwhile();
  // The goal was renamed while the save waited: that is not undone.
  shown.update({ ...shown.now(), title: "Renamed" });
  if (how === "refused") {
    answer().resolve(false);
    expect(await saved).toBe(false);
  } else {
    answer().reject(new Error("offline"));
    await expect(saved).rejects.toThrow("offline");
  }
  expect(shown.now()).toEqual({ title: "Renamed", tasks: meanwhile().items, subgoals: meanwhile().subgoals });
  // Nothing of ours is sent again by itself.
  expect(server.put).toHaveBeenCalledTimes(1);

  const next = edit(shown, server, "t2", "A later edit");
  expect(server.put).toHaveBeenLastCalledWith("shared/assignments", {
    items: [meanwhile().items[0], { ...meanwhile().items[1], detail: "A later edit" }],
  });
  answer().resolve(true);
  expect(await next).toBe(true);
});

test("a save that went through changes the screen once; with no record of the tasks a refusal restores the board", async () => {
  const { server, answer } = project(start());
  const shown = screen({ title: "T", tasks: start(), subgoals: [] });
  const saved = edit(shown, server, "t1", "Ours");
  answer().resolve(true);
  expect(await saved).toBe(true);
  expect(shown.update).toHaveBeenCalledTimes(1);

  const before = shown.now();
  const bare = { ...server, work: () => undefined };
  const refused = saveTasks({ server: bare, purpose: before, tasks: [], update: shown.update, ...quiet });
  answer().resolve(false);
  expect(await refused).toBe(false);
  expect(shown.now()).toBe(before);
});

test("the form of a task whose save was refused or failed stays as it was and says so", async () => {
  const { server, answer } = project(start());
  const shown = screen({ title: "T", tasks: start(), subgoals: [] });
  const form = task({ detail: "Typed by the captain" });
  const closed = vi.fn();
  const save = (draft: WorkItem) => whenSaved(edit(shown, server, draft.id, draft.detail), closed);

  const refused = taskSubmitter().submit(form, { draft: false, save });
  answer().resolve(false);
  expect(await refused).toBe("notSaved");
  const failed = taskSubmitter().submit(form, { draft: false, save });
  answer().reject(new Error("offline"));
  await expect(failed).rejects.toThrow("offline");
  expect(closed).not.toHaveBeenCalled();
  expect(form.detail).toBe("Typed by the captain");
});
