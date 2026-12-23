import { dutyOf } from "../../crew/ui/web";
import { expect, test } from "vitest";
import type { Directory } from "@contract";
import { decodePlan } from "../ui/web/decode";
import { proposal, selectedPlan } from "../ui/web/plan";

// F06 P4 (PROFILES.md, plan.ts:145): the plan finds an existing agent by the profile (area of work) its task needs,
// not only by the role's words; otherwise an old agent with a narrow role and a broad profile is hired twice.
const team: Directory = {
  members: [
    { id: "captain", name: "Owner", kind: "human", role: "Captain" },
    { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "sub-1" },
    { id: "ian", name: "Ian", kind: "agent", role: "iOS developer", subscriptionId: "sub-1", profiles: ["software"] },
    { id: "old", name: "Old", kind: "agent", role: "Backend developer", subscriptionId: "sub-1", profiles: ["software"], excluded: { at: 1, by: "captain" } },
  ],
  subscriptions: [{ id: "sub-1", name: "Primary", provider: "Claude", profileId: "p1", machineId: "m-1", ownerId: "captain", enabled: true }],
  machines: [{ id: "m-1", name: "keel", online: true, platform: "Linux" }],
};
const task = (role: string, extra: Record<string, unknown> = {}) => ({ title: `Task ${role}`, detail: "Do it", criteria: "Done", difficulty: "5", role, skills: [], ...extra });
const plan = (...tasks: ReturnType<typeof task>[]) =>
  decodePlan(JSON.stringify({ title: "Shop", result: "A shop", branches: [{ title: "Build", reason: "Orders", tasks }] }));

test("a task whose area an active agent holds goes to that agent, whatever the role's words", () => {
  const brief = proposal(plan(task("Backend developer", { area: "software" })), team, "en");
  expect(brief.tasks[0]?.ownerIds).toEqual(["ian"]);
  expect(brief.roles.filter((r) => !dutyOf(r.skills))).toEqual([]);
  expect(brief).not.toHaveProperty("roleProfiles");
});

test("choosing roles keeps the areas of the chosen roles only", () => {
  const brief = proposal(plan(task("Data analyst", { area: "data-analytics" }), task("Designer", { area: "ux-ui" })), team, "en");
  const [analyst] = brief.roles;
  const kept = selectedPlan(brief, new Set([brief.tasks[0]?.id ?? "?"]), new Set([analyst?.id ?? "?"]));
  expect(kept.roles.map((r) => r.id)).toEqual([analyst?.id]);
  expect(kept.roleProfiles).toEqual({ [analyst?.id ?? "?"]: ["data-analytics"] });
});

test("a new role carries the area its tasks named, once; without an area the role is matched by its words as before", () => {
  const brief = proposal(
    plan(task("Data analyst", { area: "data-analytics" }), task("Data analyst", { area: "data-analytics", title: "Second report" }), task("iOS developer")),
    team,
    "en",
  );
  expect(brief.roles.filter((r) => !dutyOf(r.skills))).toHaveLength(1);
  // Brief.roles keeps its locked shape; the areas travel beside it, keyed by role id.
  expect(brief.roles[0]).toMatchObject({ role: "Data analyst" });
  expect(brief.roles[0]).not.toHaveProperty("profiles");
  expect(brief.roleProfiles).toEqual({ [brief.roles[0]?.id ?? "?"]: ["data-analytics"] });
  expect(brief.tasks.map((t) => t.ownerIds[0])).toEqual([brief.roles[0]?.id, brief.roles[0]?.id, "ian"]);
});
