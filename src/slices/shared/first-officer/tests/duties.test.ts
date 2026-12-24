import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { ARCHITECT_SKILL, WATCH_SKILL } from "../../crew/ui/web";
import type { Plan } from "../ui/web/decode";
import { initialChoices, proposal, selectedPlan } from "../ui/web/plan";
import { isReservedSkillId } from "../ui/web/roles";

// F95: the duty employee is recommended to every project, the architecture reviewer to a software one.
const team = (extra: Member[] = []): Directory => ({
  members: [
    { id: "captain", name: "Owner", kind: "human", role: "Captain" },
    { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "acc" },
    ...extra,
  ],
  subscriptions: [{ id: "acc", name: "Main", provider: "Claude", profileId: "p", machineId: "m", ownerId: "captain", enabled: true }],
  machines: [{ id: "m", name: "keel", online: true, platform: "Linux" }],
});
const planOf = (area?: string): Plan => ({
  title: "Shop",
  result: "Orders work",
  branches: [
    {
      title: "Orders",
      reason: "First",
      tasks: [{ title: "Order form", detail: "Build it", role: "Web developer", skills: [], difficulty: 3, ...(area ? { area } : {}) }],
    },
  ],
});
const duties = (roles: readonly { skills: string[] }[]) =>
  roles.flatMap((role) => role.skills.filter((s) => s === WATCH_SKILL || s === ARCHITECT_SKILL));
const agent = (id: string, fields: Partial<Member>): Member => ({ id, name: id, kind: "agent", role: id, ...fields });

test("a software area in the plan adds the architecture reviewer beside the duty employee", () => {
  expect(duties(proposal(planOf("software"), team(), "ru").roles)).toEqual([WATCH_SKILL, ARCHITECT_SKILL]);
});

test("a plan that leaves the area empty, or names another, recommends no architecture reviewer", () => {
  expect(duties(proposal(planOf(), team()).roles)).toEqual([WATCH_SKILL]);
  expect(duties(proposal(planOf("research"), team()).roles)).toEqual([WATCH_SKILL]);
});

test("somebody aboard with the software profile makes the project a software one, a removed person does not", () => {
  const developer = agent("dev", { profiles: ["software"] });
  expect(duties(proposal(planOf(), team([developer])).roles)).toContain(ARCHITECT_SKILL);
  const gone = { ...developer, excluded: { at: 1 } } as unknown as Member;
  expect(duties(proposal(planOf(), team([gone])).roles)).not.toContain(ARCHITECT_SKILL);
});

test("a duty already held is not recommended again", () => {
  const held = agent("arch", { skills: [ARCHITECT_SKILL] });
  expect(duties(proposal(planOf("software"), team([held])).roles)).toEqual([WATCH_SKILL]);
});

test("the reviewer is hired only while its box is checked, and the refusal survives a revision", () => {
  const plan = proposal(planOf("software"), team(), "en");
  const architect = plan.roles.find((r) => r.skills.includes(ARCHITECT_SKILL))!;
  const choices = initialChoices(plan);
  expect(selectedPlan(plan, choices.tasks, choices.staff).roles.some((r) => r.id === architect.id)).toBe(true);
  const staff = new Set([...choices.staff].filter((id) => id !== architect.id));
  expect(selectedPlan(plan, choices.tasks, staff).roles.some((r) => r.skills.includes(ARCHITECT_SKILL))).toBe(false);
  const revised = proposal(planOf("software"), team(), "ru");
  const next = initialChoices(revised, plan, { ...choices, staff });
  expect(next.staff.has(revised.roles.find((r) => r.skills.includes(ARCHITECT_SKILL))!.id)).toBe(false);
});

test("a model cannot grant the skill by its id or its name", () => {
  for (const name of [ARCHITECT_SKILL, "Architecture check", "Проверка архитектуры", "Verificação de arquitetura"])
    expect(isReservedSkillId(name)).toBe(true);
});

test("a connected repository alone makes it a software project: a team without profiles gets both", () => {
  const hands = [agent("one", {}), agent("two", {})];
  expect(duties(proposal(planOf(), { ...team(hands), repositoryConnected: true } as Directory).roles)).toEqual([WATCH_SKILL, ARCHITECT_SKILL]);
  expect(duties(proposal(planOf(), team(hands)).roles)).toEqual([WATCH_SKILL]);
});
