import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { decodeReply } from "../ui/web/decode";
import { mission } from "../ui/web/missionCopy";
import {
  firstTask,
  initialChoices,
  launches,
  proposal,
  selectedPlan,
  submitApproval,
  type AtOnce,
  type PlanBrief,
} from "../ui/web/plan";
import { Review } from "../ui/web/Review";

// F54 S1-A: the plan may mark tasks that need no other task's result. Several start on the one approval only when the
// host offers it through `atOnce`; without it nothing changes.

const team: Directory = {
  members: [
    { id: "captain", name: "Captain", kind: "human", role: "Owner" },
    { id: "mira", name: "Officer", kind: "agent", role: "First officer", subscriptionId: "acc" },
  ],
  subscriptions: [
    { id: "acc", name: "Main", provider: "Local", profileId: "p1", machineId: "home", enabled: true, ownerId: "captain" },
  ],
  machines: [{ id: "home", name: "Workstation", platform: "mac", online: true }],
};

const task = (title: string, role: string) => ({
  title,
  role,
  detail: "Collect the facts.",
  criteria: "Summary exists",
  difficulty: "4",
  skills: [] as string[],
  area: "",
});
const reply = (extra: object = {}, roles = ["Researcher", "Writer", "Analyst"], result = "One observable outcome") =>
  JSON.stringify({
    title: "Reach the agreed result",
    result,
    branches: roles.map((role, i) => ({ title: `Step ${i + 1}`, reason: "Needed.", tasks: [task(`Task ${i + 1}`, role)] })),
    ...extra,
  });
const planOf = (raw: string) => {
  const parsed = decodeReply(raw, "main");
  if (parsed.kind !== "plan") throw new Error("not a plan");
  return parsed.plan;
};
const brief = (extra: object = {}, roles?: string[], result?: string) => proposal(planOf(reply(extra, roles, result)), team);
const approve = (plan: PlanBrief) => {
  const choices = initialChoices(plan);
  return selectedPlan(plan, choices.tasks, choices.staff, undefined, undefined, team);
};
const titles = (plan: PlanBrief, runs: ReturnType<typeof launches>["runs"]) =>
  runs.map((run) => plan.tasks.find((item) => item.id === run.launch.taskId)!.title);
const render = (plan: PlanBrief, atOnce?: AtOnce, language: "en" | "ru" | "pt-BR" = "en") => {
  const shared = { plan, team, choices: initialChoices(plan), onBack: () => {} };
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      {atOnce ? <Review {...shared} atOnce={atOnce} /> : <Review {...shared} onAccept={async () => {}} />}
    </LocaleProvider>,
  );
};
const offered: AtOnce = { busyAgentIds: [], onAccept: async () => {} };

// Approval has exactly one receiver: the single launch or the list. tsc checks these lines.
export function receivers(plan: PlanBrief) {
  const shared = { plan, team, onBack: () => {} };
  return [
    // @ts-expect-error nobody would get the approval
    <Review key="none" {...shared} />,
    // @ts-expect-error never both
    <Review key="both" {...shared} atOnce={offered} onAccept={async () => {}} />,
  ];
}

test("marks are the numbers of this plan's tasks, each once; the rest are left out", () => {
  expect(planOf(reply({ now: ["1", "3"] })).now).toEqual([1, 3]);
  expect(planOf(reply({ now: [2] })).now).toEqual([2]);
  expect(planOf(reply({ now: ["1", 1, "x", "9", "0"] })).now).toEqual([1]);
  for (const none of [{}, { now: [] }, { now: null }]) expect(planOf(reply(none))).not.toHaveProperty("now");
  expect(decodeReply(reply({ now: ["1"] }, ["Researcher"]), "child")).not.toHaveProperty("plan.now");
});

test("without marks the only launch is the first task, as before", () => {
  const plan = approve(brief());
  expect(launches(plan, team, [], true).runs).toEqual([firstTask(plan, team)]);
});

test("marked tasks start in plan order, one per agent, and busy or unready ones stay on the board", () => {
  const plan = approve(brief({ now: ["3", "2"] }));
  expect(titles(plan, launches(plan, team, [], true).runs)).toEqual(["Task 1", "Task 2", "Task 3"]);
  // An unmarked task never starts.
  const one = approve(brief({ now: ["3"] }));
  expect(titles(one, launches(one, team, [], true).runs)).toEqual(["Task 1", "Task 3"]);
  // The same agent gets one task: the first in order.
  const shared = approve(brief({ now: ["2", "3"] }, ["Researcher", "Researcher", "Writer"]));
  expect(titles(shared, launches(shared, team, [], true).runs)).toEqual(["Task 1", "Task 3"]);
  const second = plan.tasks[1]!;
  for (const change of [
    { ownerIds: ["captain"] },
    { ownerIds: [second.ownerIds[0]!, plan.tasks[2]!.ownerIds[0]!] },
    { action: { kind: "note" } as never },
    { output: { text: "done", agentId: second.ownerIds[0]!, at: 1 } },
    { status: "active" as const },
  ]) {
    const changed = { ...plan, tasks: [plan.tasks[0]!, { ...second, ...change }, plan.tasks[2]!] };
    expect(titles(changed, launches(changed, team, [], true).runs)).toEqual(["Task 1", "Task 3"]);
  }
  const unpaid = { ...plan, roles: plan.roles.map((r) => (r.id === second.ownerIds[0] ? { ...r, subscriptionId: "gone" } : r)) };
  expect(titles(unpaid, launches(unpaid, team, [], true).runs)).toEqual(["Task 1", "Task 3"]);
  expect(titles(plan, launches(plan, team, [second.ownerIds[0]!], true).runs)).toEqual(["Task 1", "Task 3"]);
});

test("a held first task does not hold the marked ones; with nothing to start its reason is told", () => {
  const plan = approve(brief({ now: ["2"] }));
  const mine = { ...plan, tasks: [{ ...plan.tasks[0]!, ownerIds: ["captain"] }, ...plan.tasks.slice(1)] };
  const started = launches(mine, team, [], true);
  expect(titles(mine, started.runs)).toEqual(["Task 2"]);
  expect(started.hold).toBeUndefined();
  const agents = plan.tasks.map((item) => item.ownerIds[0]!);
  expect(launches(mine, team, agents, true)).toEqual({ runs: [], hold: "person" });
  expect(launches(plan, team, agents, true)).toEqual({ runs: [], hold: "busy" });
  expect(launches(plan, team, [], false)).toEqual({ runs: [], hold: "busy" });
  const offline = { ...team, machines: [{ ...team.machines[0]!, online: false }] };
  expect(launches(plan, offline, [], true)).toEqual({ runs: [], hold: "resource" });
  expect(launches({ ...plan, tasks: [] }, team, [], true)).toEqual({ runs: [] });
});

test("a task the captain removes drops its mark", () => {
  const plan = brief({ now: ["2", "3"] });
  expect(plan.now).toEqual([plan.tasks[1]!.id, plan.tasks[2]!.id]);
  const choices = initialChoices(plan);
  choices.tasks.delete(plan.tasks[1]!.id);
  const approved = selectedPlan(plan, choices.tasks, choices.staff, undefined, undefined, team);
  expect(approved.now).toEqual([plan.tasks[2]!.id]);
  expect(titles(approved, launches(approved, team, [], true).runs)).toEqual(["Task 1", "Task 3"]);
  // A declined specialist hands the task to the first officer, who still takes only one.
  choices.tasks.add(plan.tasks[1]!.id);
  choices.staff.clear();
  const officer = selectedPlan(plan, choices.tasks, choices.staff, undefined, undefined, team);
  expect(titles(officer, launches(officer, team, [], true).runs)).toEqual(["Task 1"]);
});

test("the window names every launch only when the host offers several", () => {
  const plan = brief({ now: ["2", "3"] });
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = mission[language];
    const html = render(plan, offered, language);
    expect(html).toContain(words.together);
    expect(html).toContain(words.requestMany);
    expect(html).not.toContain(words.first);
    for (const title of ["Task 1 · Researcher", "Task 2 · Writer", "Task 3 · Analyst"]) expect(html).toContain(title);
    expect(html).toContain(words.approveStart + " · 3");
  }
  const busy = render(plan, { ...offered, busyAgentIds: plan.roles.map((r) => r.id) });
  expect(busy).toContain(mission.en.hold.busy);
  expect(busy).not.toContain(mission.en.approveStart);
});

test("without the host's offer marks change nothing: the same window, the same one launch", async () => {
  const marked = brief({ now: ["2", "3"] });
  const { now: _now, ...plain } = marked;
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(render(marked, undefined, language)).toBe(render(plain, undefined, language));
  }
  expect(render(marked)).toContain(mission.en.first);
  const onAccept = vi.fn(async () => {});
  const approved = approve(marked);
  const run = { taskId: approved.tasks[0]!.id, agentId: approved.tasks[0]!.ownerIds[0]! };
  await submitApproval({ current: false }, approved, { onAccept, run });
  const { now: _marks, ...handed } = approved;
  expect(onAccept).toHaveBeenCalledExactlyOnceWith(handed, run);
});

test("with the offer the whole list is handed over once, and the marks stay in the slice", async () => {
  const approved = approve(brief({ now: ["2"] }));
  const runs = launches(approved, team, [], true).runs.map((ready) => ready.launch);
  let release = () => {};
  const several = vi.fn(() => new Promise<void>((done) => (release = done)));
  const busy = { current: false };
  const atOnce = { busyAgentIds: [], onAccept: several };
  const first = submitApproval(busy, approved, { atOnce, runs });
  expect(await submitApproval(busy, approved, { atOnce, runs })).toBe(false);
  release();
  expect(await first).toBe(true);
  const { now: _now, ...handed } = approved;
  expect(several).toHaveBeenCalledExactlyOnceWith(handed, runs);
});

test("a result of up to 240 characters saved earlier opens, is revised and is accepted whole", async () => {
  const result = "r".repeat(240);
  const draft = planOf(reply({}, ["Researcher"], result));
  expect(draft.result).toBe(result);
  const plan = brief({}, ["Researcher"], result);
  expect(render(plan)).toContain(result);
  const onAccept = vi.fn(async (_brief: PlanBrief) => {});
  await submitApproval({ current: false }, approve(plan), { onAccept });
  expect(onAccept.mock.calls[0]![0].result).toBe(result);
});
