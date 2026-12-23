import { describe, expect, test, vi } from "vitest";
import type { HandIn, TaskDepartments, WorkItem } from "@contract";
import {
  editsAfter,
  formOf,
  ownersAfter,
  statusSeenAfter,
  writeForm,
  writeHandIn,
  type BoardNow,
} from "../ui/web/view";
import { handInRetrier } from "../ui/web/handIn";
import { taskSubmitter } from "../ui/web/repositories";

// A task form and a hand-in retry wait while the board goes on. What they write is the person's own changes over the
// board as it stands at the write, never over the board of the press.

const opened: WorkItem = {
  id: "t1",
  title: "Fix the footer",
  detail: "",
  ownerIds: ["dev"],
  status: "pending",
  dueOn: "2026-12-31",
  repository: { departmentId: "web", repositoryId: "site" },
};
const arrived: WorkItem = {
  ...opened,
  status: "active",
  output: { text: "Patch", agentId: "dev", at: 1000 },
  handIn: { outcome: "taken", commit: "c1" },
  review: { reviewerId: "rev", status: "approved", version: { at: 1000, commit: "c1", resultHash: "h" } },
};
const other: WorkItem = { id: "t2", title: "Another", detail: "", ownerIds: ["dev"], status: "active" };

const writer = () => vi.fn<(items: WorkItem[]) => Promise<boolean>>(async () => true);
const board = (items: WorkItem[], write = writer(), running?: string) => {
  const now: BoardNow = { current: { items, write, running } };
  return { now, write };
};
const written = (write: ReturnType<typeof writer>) => write.mock.calls[0]?.[0] ?? [];

describe("an edit of a task", () => {
  test("keeps what arrived while the form was open: the result, its hand-in, the verdict and the status", async () => {
    const { now, write } = board([arrived]);
    const done = vi.fn();
    await writeForm(now, formOf(arrived, { title: "Fix the header" }), false, done);
    expect(written(write)).toEqual([{ ...arrived, title: "Fix the header" }]);
    expect(done).toHaveBeenCalledTimes(1);
  });

  test("writes the status the person chose, and a cleared date does not come back", async () => {
    const { now, write } = board([arrived]);
    await writeForm(now, formOf(arrived, { status: "pending", dueOn: undefined }), false, () => undefined);
    expect(written(write)[0]).toMatchObject({ status: "pending", handIn: arrived.handIn, review: arrived.review });
    expect(written(write)[0]).not.toHaveProperty("dueOn");
  });

  test("is not written while the task runs, nor when the board cannot write", () => {
    const running = board([arrived], undefined, "t1");
    const done = vi.fn();
    expect(writeForm(running.now, arrived, false, done)).toBeUndefined();
    expect(writeForm({ current: { items: [arrived] } }, arrived, false, done)).toBeUndefined();
    expect(running.write).not.toHaveBeenCalled();
    expect(done).not.toHaveBeenCalled();
  });
});

test("a new task with a repository is written over the list as it is after the departments answered", async () => {
  const { now, write } = board([opened]);
  const load: TaskDepartments = async () => {
    // Another task got its result while the departments were asked.
    now.current = { ...now.current, items: [arrived] };
    return { departments: [{ id: "web", name: "Web", repositories: [{ id: "site", name: "Site", branch: "main" }] }] };
  };
  const draft: WorkItem = { ...other, id: "t3", repository: { departmentId: "web", repositoryId: "site" } };
  const save = (form: WorkItem) => writeForm(now, form, false, () => undefined);
  expect(await taskSubmitter().submit(draft, { draft: true, save, load })).toBeUndefined();
  expect(written(write).map((row) => row.id)).toEqual(["t1", "t3"]);
  expect(written(write)[0]).toEqual(arrived);
});

test("a retried hand-in is saved through the board's write of the time it answers", async () => {
  const { now, write: old } = board([arrived]);
  const next = writer();
  const answer: HandIn = { outcome: "unchanged", commit: "c2" };
  const result = await handInRetrier().retry(
    async () => {
      now.current = { items: [arrived, other], write: next };
      return answer;
    },
    (handIn) => writeHandIn(now, arrived, handIn),
  );
  expect(result).toBe("done");
  expect(old).not.toHaveBeenCalled();
  expect(written(next)).toEqual([{ ...arrived, handIn: answer }, other]);
});

describe("the executors the person ticked", () => {
  const form: WorkItem = { ...opened, ownerIds: ["a"] };
  const grown: WorkItem = { ...form, ownerIds: ["a", "b"] };

  test("one added joins the one added by someone else meanwhile", () => {
    const owners = ownersAfter(form, {}, "c", true);
    expect(formOf(grown, {}, owners).ownerIds).toEqual(["a", "b", "c"]);
  });

  test("one removed stays removed, and the new one stays", () => {
    const owners = ownersAfter(form, {}, "a", false);
    expect(formOf(grown, {}, owners).ownerIds).toEqual(["b"]);
  });

  test("one added by both is there once, and a tick put back is no mark", () => {
    expect(formOf(grown, {}, ownersAfter(form, {}, "b", true)).ownerIds).toEqual(["a", "b"]);
    expect(ownersAfter(form, ownersAfter(form, {}, "a", false), "a", true)).toEqual({});
    expect(ownersAfter(form, ownersAfter(form, {}, "c", true), "c", false)).toEqual({});
  });
});

describe("a value put back to what the board shows", () => {
  const active: WorkItem = { ...opened, status: "active" };

  test("is no edit, so a newer value of the board stands", () => {
    const blocked = editsAfter(opened, {}, { status: "blocked" });
    // The board moves on to `active` after the person has put `pending` back.
    const back = editsAfter(opened, blocked, { status: "pending" });
    expect(back).toEqual({});
    expect(formOf(active, back).status).toBe("active");
  });

  test("is an edit when the board already shows another", () => {
    const chosen = editsAfter(active, {}, { status: "pending" });
    expect(formOf(active, chosen).status).toBe("pending");
  });

  test("an empty field or the normal priority of a task that has none is no edit; a cleared filled one is", () => {
    expect(editsAfter(opened, {}, { priority: "normal", reason: "", acceptanceCriteria: undefined })).toEqual({});
    const cleared = editsAfter(opened, {}, { dueOn: undefined });
    expect(Object.keys(cleared)).toEqual(["dueOn"]);
    expect(formOf(opened, cleared).dueOn).toBeUndefined();
  });
});

describe("a status chosen over a board that moved on", () => {
  const accepted: WorkItem = {
    ...opened,
    status: "done",
    output: { text: "Patch", agentId: "dev", at: 1000 },
    acceptance: {
      id: "acc:1:s:t1",
      acceptedBy: "owner",
      acceptedAt: 2000,
      resultHash: "h",
      outputAgentId: "dev",
      outputAt: 1000,
      contributions: [],
    },
  };
  const done = () => undefined;

  test("is refused, so an accepted task is not rolled back; the next save without a choice goes through", () => {
    const next = { status: "blocked", reason: "Waiting", title: "Fix the header" } as const;
    const seen = statusSeenAfter(opened, undefined, next);
    expect(seen).toBe("pending");
    const { now, write } = board([accepted]);
    const draft = formOf(accepted, editsAfter(opened, {}, next));
    expect(() => writeForm(now, draft, false, done, seen)).toThrow(expect.objectContaining({ key: "statusChanged" }));
    expect(write).not.toHaveBeenCalled();
    writeForm(now, formOf(accepted, { title: "Fix the header" }), false, done);
    expect(written(write)).toEqual([{ ...accepted, title: "Fix the header" }]);
  });

  test("goes through while the board has not moved, or shows the chosen status already", () => {
    const active: WorkItem = { ...opened, status: "active" };
    const seen = statusSeenAfter(active, undefined, { status: "pending" });
    const still = board([active]);
    writeForm(still.now, formOf(active, { status: "pending" }), false, done, seen);
    expect(written(still.write)[0]?.status).toBe("pending");
    const same = board([active]);
    writeForm(same.now, active, false, done, "pending");
    expect(written(same.write)[0]?.status).toBe("active");
  });

  test("is remembered from the latest choice only, and not at all for a value put back", () => {
    const active: WorkItem = { ...opened, status: "active" };
    expect(statusSeenAfter(opened, undefined, { status: "pending" })).toBeUndefined();
    expect(statusSeenAfter(active, "pending", { status: "blocked" })).toBe("active");
    expect(statusSeenAfter(active, "pending", { title: "x" })).toBe("pending");
  });
});
