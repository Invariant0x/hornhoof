import { expect, test, vi } from "vitest";
import type { WorkItem } from "@contract";
import { awardTasks, readTasks } from "../ui/web/tasks";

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
  expect(put).toHaveBeenCalledWith("workspace/assignments", { items: done });
  expect(remember).not.toHaveBeenCalled();
  saveTasks({ server: undefined, purpose, tasks: done, update, remember, collect });
  expect(remember).toHaveBeenCalledWith({ title: "T", tasks: done });
  expect(collect).toHaveBeenCalledTimes(1);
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
