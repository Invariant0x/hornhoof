import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { eligibleWatchStaff } from "../ui/web/usePatrol";

const agent = (id: string, skills: string[], connected: boolean) =>
  ({ id, kind: "agent", name: id, role: "r", skills, subscriptionId: connected ? "on" : "off" }) as Member;
const directory = {
  machines: [],
  subscriptions: [],
  members: [
    { id: "captain", kind: "human", name: "Captain", role: "Captain" },
    agent("watcher", ["ops-task-watch"], true),
    agent("other", ["mission-display"], true),
    agent("offline", ["ops-task-watch"], false),
  ],
} as unknown as Directory;
const crew = {
  skillIds: (m: Member) => m.skills ?? [],
  activeAccount: (_d: Directory, m?: Member) => (m?.subscriptionId === "on" ? { id: "on" } : undefined),
};

test("only connected ops-task-watch staff who are not dismissed are on patrol", () => {
  expect(eligibleWatchStaff(directory, [], crew as never)).toEqual(["watcher"]);
  expect(eligibleWatchStaff(directory, ["watcher"], crew as never)).toEqual([]);
});

test("the task-watch duty is recognised among the skills", async () => {
  const { watchesOps } = await import("../ui/web/usePatrol");
  expect(watchesOps(["a", "ops-task-watch"])).toBe(true);
  expect(watchesOps(["a"])).toBe(false);
});
