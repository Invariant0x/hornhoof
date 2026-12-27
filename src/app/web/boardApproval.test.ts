import { describe, expect, it, vi } from "vitest";
import type { WorkItem } from "@contract";
import { saveTasks } from "../../slices/shared/assignments/ui/web";
import { emptyBoard, type Board, type Purpose } from "../../slices/shared/goals/ui/web";
import { saveBoard } from "./boardApproval";
import previewSrc from "./preview.tsx?raw";

// Approving the board saves it and keeps what arrived while the server was answering: a task's result is not put
// back, so the next save of the tasks does not erase it on the server.
const task: WorkItem = { id: "t1", title: "Draft", detail: "", ownerIds: ["kai"], status: "active" };
const finished: WorkItem = { ...task, status: "done", output: { text: "Ready.", agentId: "kai", at: 100 } };
const approved: Board = { ...emptyBoard(), label: "Approved" };

function screen() {
  let now: Purpose = { title: "Ship", board: emptyBoard(), tasks: [task] };
  return {
    now: () => now,
    update: (change: (previous: Purpose) => Purpose) => {
      now = change(now);
    },
  };
}

/** Approves the board; a task's result arrives before the server answers. */
async function approveWhileAResultArrives() {
  const view = screen();
  let answer: (saved: boolean) => void = () => {};
  const save = () => new Promise<boolean>((resolve) => (answer = resolve));
  const approving = saveBoard({ board: approved, save, update: view.update });
  const arrived = [finished];
  view.update((previous) => ({ ...previous, tasks: arrived }));
  answer(true);
  expect(await approving).toBe(true);
  return { view, arrived };
}

describe("approving the board", () => {
  it("lays the board over the purpose as it is when the server answered", async () => {
    const { view, arrived } = await approveWhileAResultArrives();
    expect(view.now().board).toBe(approved);
    expect(view.now().tasks).toBe(arrived);
  });

  it("leaves the result for the next save of the tasks to take to the server", async () => {
    const { view } = await approveWhileAResultArrives();
    const put = vi.fn<(key: "shared/assignments", value: unknown) => Promise<boolean>>(async () => true);
    await saveTasks({
      server: { put, assignments: (next: Purpose) => next.tasks, work: () => undefined },
      purpose: view.now(),
      tasks: view.now().tasks,
      update: () => {},
      remember: () => {},
      collect: () => {},
    });
    expect(put).toHaveBeenCalledWith("shared/assignments", [finished]);
  });

  it("changes nothing when the server refused", async () => {
    const view = screen();
    const before = view.now();
    expect(await saveBoard({ board: approved, save: async () => false, update: view.update })).toBe(false);
    expect(view.now()).toBe(before);
  });

  it("is what the host's approval does, with its own update", () => {
    const approve = /async function approveBoard\(\) \{[\s\S]*?\n  \}\n/.exec(previewSrc)?.[0] ?? "";
    expect(approve).toMatch(/saveBoard\(\{[\s\S]*[{,]\s*update\s*[,}]/);
    expect(approve).not.toMatch(/update\(next\)/);
  });
});
