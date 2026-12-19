import { expect, it, vi } from "vitest";
import type { Session } from "@contract";
import { Project, storageWrites } from "./project";

const project = () => new Project({} as Session, () => undefined);

it("tells which of the ship's records changed", () => {
  const p = project();
  let notify!: (keys: Set<string>, message?: string) => void;
  vi.spyOn(p, "listen").mockImplementation((callback) => {
    notify = callback as never;
    return () => undefined;
  });
  const seen = vi.fn();
  p.watch(seen);
  notify(new Set(["workspace/crew", "worlds/ship/decor"]), "x");
  expect(seen).toHaveBeenCalledWith(
    { crew: true, goals: false, assignments: false, shipyard: false, decor: true },
    "x",
  );
});

it("starts a project with only the records it is given", async () => {
  const p = project();
  const initialize = vi.spyOn(p, "initialize").mockResolvedValue(undefined);
  await p.start({ crew: { members: [], machines: [], subscriptions: [] }, goal: { name: "Keel", title: "", board: { v: 2, label: "", glyph: "overview", blocks: [] } } as never });
  expect(Object.keys(initialize.mock.calls[0]![0]).sort()).toEqual(["workspace/crew", "workspace/goals"]);
});

it("waits out a full disk at the project, every record's state, mailbox sends, and department/tool writes — and nowhere else", () => {
  for (const path of [
    "/api/project",
    "/api/workspace/crew/state",
    "/api/worlds/ship/shipyard/state",
    "/api/worlds/ship/decor/state",
    "/api/workspace/inbox/send",
    "/api/workspace/inbox/m1/complete",
    "/api/workspace/departments",
    "/api/workspace/departments/d1",
    "/api/workspace/departments/d1/orders",
    "/api/workspace/departments/d1/orders/o1/start",
    "/api/workspace/project-tools",
    "/api/workspace/project-tools/t1/versions",
    "/api/workspace/project-tools/t1/versions/1/activate",
  ])
    expect(storageWrites.test(path), path).toBe(true);
  for (const path of [
    "/api/project?since=1",
    "/api/workspace/inbox/",
    "/api/workspace/departments/",
    "/api/workspace/departments?expectedRevision=1",
    "/api/workspace/departmentsx",
    "/api/workspace/project-tools/",
    "/api/workspace/project-tools?from=1",
    "/api/workspace/project-toolsx",
    "/api/workspace/membership",
    "/api/other/state",
    "/api/workspace/a/b/state",
  ])
    expect(storageWrites.test(path), path).toBe(false);
});
