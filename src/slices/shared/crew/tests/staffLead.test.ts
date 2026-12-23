import { expect, test } from "vitest";
import type { Brief, Directory } from "@contract";
import { staffPlan } from "../ui/web/staffing";

// F91, the captain: the first officer does not assign a lead for ordinary tasks.
const base: Directory = {
  members: [
    { id: "captain", name: "Owner", kind: "human", role: "Captain" },
    { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "sub-1" },
  ],
  subscriptions: [{ id: "sub-1", name: "Primary", provider: "Claude", profileId: "p1", machineId: "m-1", ownerId: "captain", enabled: true }],
  machines: [{ id: "m-1", name: "keel", online: true, platform: "Linux" }],
};
const plan = (roles: Brief["roles"]): Brief => ({ title: "Goal", result: "Result", roles, tasks: [] });

test("a plan of ordinary roles gives nobody a lead, even when its JSON carries one", () => {
  // A stray field in the model's plan is no assignment.
  const stray = { id: "writer", role: "Editor", skills: ["ops-localization"], subscriptionId: "sub-1", managerId: "mira" };
  const hired = staffPlan(base, plan([{ id: "dev", role: "Developer", skills: ["eng-programming"], subscriptionId: "sub-1" }, stray]));
  for (const id of ["dev", "writer"]) expect(hired.members.find((m) => m.id === id)).not.toHaveProperty("managerId");
});

test("a role with the operational duty still reports to the first officer, until the captain decides otherwise", () => {
  const hired = staffPlan(base, plan([{ id: "watch", role: "Duty officer", skills: ["ops-task-watch"], subscriptionId: "sub-1" }]));
  expect(hired.members.find((m) => m.id === "watch")?.managerId).toBe("mira");
});
