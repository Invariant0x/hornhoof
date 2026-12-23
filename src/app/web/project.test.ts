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
  notify(new Set(["shared/crew", "directions/ship/decor"]), "x");
  expect(seen).toHaveBeenCalledWith(
    { crew: true, goals: false, assignments: false, shipyard: false, decor: true },
    "x",
  );
});

it("starts a project with only the records it is given", async () => {
  const p = project();
  const initialize = vi.spyOn(p, "initialize").mockResolvedValue(undefined);
  await p.start({ crew: { members: [], machines: [], subscriptions: [] }, goal: { name: "Keel", title: "", board: { v: 2, label: "", glyph: "overview", blocks: [] } } as never });
  expect(Object.keys(initialize.mock.calls[0]![0]).sort()).toEqual(["shared/crew", "shared/goals"]);
});

it("waits out a full disk at the project, every record's state, mailbox sends, and department/tool writes — and nowhere else", () => {
  for (const path of [
    "/api/project",
    "/api/shared/crew/state",
    "/api/directions/ship/shipyard/state",
    "/api/directions/ship/decor/state",
    "/api/shared/inbox/send",
    "/api/shared/inbox/m1/complete",
    "/api/shared/departments",
    "/api/shared/departments/d1",
    "/api/shared/departments/d1/orders",
    "/api/shared/departments/d1/orders/o1/start",
    "/api/shared/project-tools",
    "/api/shared/project-tools/t1/versions",
    "/api/shared/project-tools/t1/versions/1/activate",
  ])
    expect(storageWrites.test(path), path).toBe(true);
  for (const path of [
    "/api/project?since=1",
    "/api/shared/inbox/",
    "/api/shared/departments/",
    "/api/shared/departments?expectedRevision=1",
    "/api/shared/departmentsx",
    "/api/shared/project-tools/",
    "/api/shared/project-tools?from=1",
    "/api/shared/project-toolsx",
    "/api/shared/membership",
    "/api/other/state",
    "/api/shared/a/b/state",
  ])
    expect(storageWrites.test(path), path).toBe(false);
});
