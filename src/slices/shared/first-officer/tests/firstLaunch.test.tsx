import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { discuss, instructions, preparePlan, proposalInstructions } from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import { firstTask, initialChoices, proposal, selectedPlan, submitOnce, type Discussion } from "../ui/web/plan";
import { Review } from "../ui/web/Review";
import { launchOf } from "./launchOf";

// F54: the captain approves the proposal once. That approval starts the first task; there is no second form.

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
const brief = () =>
  proposal(
    {
      title: "Reach the agreed result",
      result: "One observable outcome",
      branches: [
        {
          title: "First step",
          reason: "It unblocks the rest.",
          tasks: [
            {
              title: "Gather evidence",
              role: "Researcher",
              detail: "Collect the facts.",
              criteria: "Summary exists",
              difficulty: 4,
              skills: [],
              area: "",
            },
          ],
        },
      ],
    },
    team,
  );
const render = (props: Partial<Omit<Parameters<typeof Review>[0], "onAccept" | "atOnce">> = {}, language: "en" | "ru" | "pt-BR" = "en") => {
  const plan = brief();
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Review plan={plan} team={team} choices={initialChoices(plan)} onBack={() => {}} onAccept={async () => {}} {...props} />
    </LocaleProvider>,
  );
};
const checkboxes = (html: string) => html.match(/type="checkbox"/g)?.length ?? 0;

test("the review has no launch control: only roles and tasks can be toggled, and approval carries the first task", () => {
  const plan = brief();
  const html = render({ plan, choices: initialChoices(plan) });
  // Roles and tasks only. The former "run the first task" checkbox is gone.
  expect(checkboxes(html)).toBe(plan.roles.length + plan.tasks.length);
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const localized = render({ plan, choices: initialChoices(plan) }, language);
    expect(localized).toContain(`role="note"`);
    expect(localized).toContain(mission[language].first);
    expect(localized).toContain(mission[language].request);
    expect(localized).toContain("Gather evidence");
  }
  const approved = selectedPlan(plan, initialChoices(plan).tasks, initialChoices(plan).staff);
  expect(launchOf(approved, team)).toEqual({
    launch: { taskId: approved.tasks[0]!.id, agentId: approved.roles[0]!.id },
    accountId: "acc",
  });
  expect(launchOf(approved, team)).not.toHaveProperty("consent");
});

test("the button and the note say that approval starts work only when it will", () => {
  const plan = brief();
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = render({ plan, choices: initialChoices(plan) }, language);
    expect(html).toContain(mission[language].approveStart + " · 1");
    expect(html).not.toContain(mission[language].hold.busy);
  }
});

test("when approval will not start anything, the reason is shown, the plan stays approvable and the task stays on the board", () => {
  const plan = brief();
  const reasons = (html: string, language: "en" | "ru" | "pt-BR") =>
    (["person", "resource", "busy"] as const).filter((code) => html.includes(mission[language].hold[code]));
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const words = mission[language];
    // The host is busy or paused: nothing is promised.
    const busy = render({ plan, choices: initialChoices(plan), canRun: false }, language);
    expect(reasons(busy, language)).toEqual(["busy"]);
    expect(busy).toContain(words.board);
    expect(busy).not.toContain(words.first);
    expect(busy).toContain(words.approve + " · 1");
    expect(busy).not.toContain(words.approveStart);
    // The first task needs a person: the captain's own task.
    const mine = { ...plan, tasks: [{ ...plan.tasks[0]!, ownerIds: ["captain"] }] };
    const person = render({ plan: mine, choices: initialChoices(plan) }, language);
    expect(reasons(person, language)).toEqual(["person"]);
    expect(person).toContain(words.board);
    // No active subscription on an online machine.
    const offline = { ...team, machines: [{ ...team.machines[0]!, online: false }] };
    const resource = render({ plan, team: offline, choices: initialChoices(plan) }, language);
    expect(reasons(resource, language)).toEqual(["resource"]);
    expect(resource).toContain(words.board);
  }
  // The captain declines the only task: nothing to start, nothing to explain.
  const declined = initialChoices(plan);
  declined.tasks.clear();
  const none = render({ plan, choices: declined });
  expect(none).not.toContain(mission.en.first);
  expect(none).not.toContain(mission.en.board);
});

test("a subgoal edit never carries or explains a launch", () => {
  const plan = brief();
  const edit = { ...plan, tasks: [], roles: [], subgoals: [plan.subgoals![0]!] };
  const html = render({ plan: edit, choices: initialChoices(edit) });
  expect(html).toContain(mission.en.saveEdit);
  expect(html).not.toContain(mission.en.first);
  expect(html).not.toContain(mission.en.board);
  expect(firstTask(edit, team)).toBeUndefined();
  expect(launchOf(edit, team)).toBeUndefined();
});

test("approval hands over the first task once; a repeated press or a reopened review starts nothing more", async () => {
  const plan = brief();
  const approved = selectedPlan(plan, initialChoices(plan).tasks, initialChoices(plan).staff);
  const run = launchOf(approved, team)!.launch;
  let release = () => {};
  const onAccept = vi.fn(() => new Promise<void>((done) => (release = done)));
  const busy = { current: false };
  const first = submitOnce(busy, onAccept, approved, run);
  // A second press while the first is in flight sends nothing.
  expect(await submitOnce(busy, onAccept, approved, run)).toBe(false);
  release();
  expect(await first).toBe(true);
  expect(onAccept).toHaveBeenCalledTimes(1);
  expect(onAccept).toHaveBeenCalledWith(approved, run);
  expect(busy.current).toBe(false);
  // A failed save frees the press again and reports the failure to the caller.
  const failing = vi.fn(async () => {
    throw new Error("save failed");
  });
  await expect(submitOnce(busy, failing, approved, run)).rejects.toThrow("save failed");
  expect(busy.current).toBe(false);
  // After acceptance the task is no longer pending: reopening gives no second launch.
  for (const status of ["active", "done", "handed-off", "cancelled", "blocked"] as const) {
    const later = { ...approved, tasks: [{ ...approved.tasks[0]!, status }] };
    expect(launchOf(later, team)).toBeUndefined();
    expect(firstTask(later, team)).toEqual({ hold: "person" });
  }
});

test("a task that needs a person or carries a prepared action is never launched by approval", () => {
  const plan = brief();
  const state = initialChoices(plan);
  const approved = selectedPlan(plan, state.tasks, state.staff);
  const mine = { ...approved, tasks: [{ ...approved.tasks[0]!, ownerIds: ["captain"] }] };
  expect(launchOf(mine, team)).toBeUndefined();
  expect(firstTask(mine, team)).toEqual({ hold: "person" });
});

test("the conversation settles result, check and resources in the captain's own words, with no preset topic", async () => {
  const thread: Discussion = { kind: "main" };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const prompt = instructions(thread, language, "I want something better", "")!;
    expect(prompt).toContain("how success will be checked");
    expect(prompt).toContain("approving it starts the first task");
    expect(prompt).toContain("never start work yourself");
    expect(prompt).not.toMatch(/hornhoof|terminal|trading|latency/i);
  }
  const send = vi.fn(async () => "What would count as success for you?");
  const answer = await discuss(thread, "make it faster", send, "", team, "en");
  expect(answer.message).toBe("What would count as success for you?");
  expect(answer.next?.plan).toBeUndefined();
  expect(answer).not.toHaveProperty("launch");
  expect(answer.next?.history).toEqual([
    { role: "user", text: "make it faster" },
    { role: "assistant", text: "What would count as success for you?" },
  ]);
});

test("the proposal prompt makes approval the single start and asks for the smallest team", async () => {
  const thread: Discussion = { kind: "main", history: [{ role: "user", text: "ship the report" }, { role: "assistant", text: "Ok." }] };
  const prompt = proposalInstructions(thread, "en", "")!;
  expect(prompt).toContain("single consent to start");
  expect(prompt).toContain("existing task board");
  expect(prompt).toContain("smallest team");
  expect(prompt).not.toContain("does not change the project or start any work");
  // An unclear goal still ends in a question, never a started plan.
  const send = vi.fn(async () => "Which result do you need?");
  const unclear = await preparePlan(thread, send, "", team, "en");
  expect(unclear.next?.plan).toBeUndefined();
  expect(unclear.show).toBeFalsy();
});
