import { beforeEach, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { useMission } from "../ui/web/mission";

// Several letters handed over at once while a plan is proposed: an answer may carry a revised plan.

// A tiny hook runner: no DOM is installed.
const rig = vi.hoisted(() => ({ slots: [] as any[], i: 0, effects: [] as (() => void)[] }));
vi.mock("react", async (real) => {
  const slot = (make: () => unknown) => {
    const n = rig.i++;
    if (!(n in rig.slots)) rig.slots[n] = make();
    return n;
  };
  const effect = (run: () => void, deps?: unknown[]) => {
    const n = slot(() => ({}));
    const old = rig.slots[n].deps as unknown[] | undefined;
    if (!old || !deps || deps.some((d, k) => d !== old[k])) {
      rig.slots[n].deps = deps;
      rig.effects.push(run);
    }
  };
  return {
    ...(await real<object>()),
    useRef: (value: unknown) => rig.slots[slot(() => ({ current: value }))],
    useState: (value: unknown) => {
      const n = slot(() => (typeof value === "function" ? (value as () => unknown)() : value));
      return [rig.slots[n], (next: unknown) => (rig.slots[n] = typeof next === "function" ? (next as (old: unknown) => unknown)(rig.slots[n]) : next)];
    },
    useEffect: effect,
    useLayoutEffect: effect,
  };
});
vi.mock("#locale", async (real) => ({ ...(await real<object>()), useLocale: () => ({ language: "en" }) }));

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
const task = (title: string, role: string) => ({ title, role, detail: "Collect the facts.", criteria: "Done", difficulty: "4", skills: [], area: "" });
const gather = task("Gather evidence", "Researcher");
const write = task("Write the note", "Writer");
// A subgoal has one branch; its plan is read from the answer by the page.
const plan = (title: string) =>
  JSON.stringify({
    title,
    result: "One observable outcome",
    branches: [{ title: "Facts", reason: "Needed.", tasks: [gather, write] }],
  });

function mission() {
  rig.i = 0;
  const value = useMission(team);
  rig.effects.splice(0).forEach((run) => run());
  return value;
}
/** A subgoal talked over, a plan proposed and its window closed again. */
async function proposed() {
  mission().start("Goal");
  await mission().reply("goal", async () => "What for?");
  await mission().reply("go", async () => plan("First plan"));
  mission().review(false);
}
const letters = [
  { requestId: "a", text: "rename it" },
  { requestId: "b", text: "and shorter" },
];
/** Hands both letters over; each is answered by its own reply, an Error meaning the send failed. */
const handOver = (a: string | Error, b: string | Error) =>
  mission().handOver(letters, async (letter) => {
    const reply = letter.requestId === "a" ? a : b;
    if (reply instanceof Error) throw reply;
    return reply;
  });
const shown = () => {
  const now = mission();
  return {
    plan: now.thread!.plan!.title,
    draft: (now.thread!.draft as { title: string }).title,
    visible: now.visible,
    said: now.thread!.history!.slice(-4).map((line) => `${line.role}: ${line.text}`),
  };
};

beforeEach(() => {
  rig.slots.length = 0;
});

it("a plan revised by the second letter replaces the proposed one and is shown", async () => {
  await proposed();
  await handOver("Which name?", plan("Revised B"));
  expect(shown()).toEqual({
    plan: "Revised B",
    draft: "Revised B",
    visible: true,
    said: ["user: rename it", "assistant: Which name?", "user: and shorter", "assistant: Revised B"],
  });
});

it("of two revised plans the last is taken", async () => {
  await proposed();
  await handOver(plan("Revised A"), plan("Revised B"));
  expect(shown()).toMatchObject({ plan: "Revised B", draft: "Revised B", visible: true });
});

it("a plan from the first letter stays when the second is answered in words", async () => {
  await proposed();
  await handOver(plan("Revised A"), "Done.");
  expect(shown()).toEqual({
    plan: "Revised A",
    draft: "Revised A",
    visible: true,
    said: ["user: rename it", "assistant: Revised A", "user: and shorter", "assistant: Done."],
  });
});

it("a failed second letter keeps the first one's plan, and the failure is told", async () => {
  await proposed();
  await expect(handOver(plan("Revised A"), Object.assign(new Error("offline"), { status: 429 }))).rejects.toThrow();
  expect(shown()).toMatchObject({ plan: "Revised A", draft: "Revised A", visible: true });
  expect(mission().thread!.history!.slice(-2).map((line) => line.text)).toEqual(["rename it", "Revised A"]);
});

it("answers without a plan leave the proposed one and its closed window as before", async () => {
  await proposed();
  await handOver("Which name?", "Done.");
  expect(shown()).toEqual({
    plan: "First plan",
    draft: "First plan",
    visible: false,
    said: ["user: rename it", "assistant: Which name?", "user: and shorter", "assistant: Done."],
  });
});

it("a task the captain unchecked stays unchecked in the revised plan", async () => {
  await proposed();
  const before = mission();
  const [kept, dropped] = before.thread!.plan!.tasks;
  const choices = before.reviewProps.choices!;
  before.reviewProps.onChoices({ ...choices, tasks: new Set([kept!.id]) });
  await handOver("Which name?", plan("Revised B"));
  const after = mission();
  expect(after.thread!.plan!.title).toBe("Revised B");
  const revised = after.thread!.plan!.tasks;
  expect(revised.map((t) => t.title)).toEqual([kept!.title, dropped!.title]);
  expect(revised.map((t) => after.reviewProps.choices!.tasks.has(t.id))).toEqual([true, false]);
});

// The goal's plan comes from the talk: the server cuts its JSON block off and the page takes it.
const goalPlan = (title: string) =>
  JSON.stringify({
    title,
    result: "One observable outcome",
    branches: [
      { title: "Facts", reason: "Needed.", tasks: [gather] },
      { title: "Text", reason: "Needed.", tasks: [write] },
    ],
  });
const take = (id: string, block: string) => {
  mission().take({ id, block });
  return mission();
};
const keepFirstTask = () => {
  const now = mission();
  const choices = now.reviewProps.choices!;
  now.reviewProps.onChoices({ ...choices, tasks: new Set([now.thread!.plan!.tasks[0]!.id]) });
};

it("take draws the card from a block and shows it", () => {
  mission().start();
  const now = take("one", goalPlan("First plan"));
  expect(now.thread!.plan!.title).toBe("First plan");
  expect(now.thread!.plan!.tasks).toHaveLength(2);
  expect(now.reviewProps.choices!.tasks.size).toBe(2);
  expect(now.visible).toBe(true);
});

it("the same id taken twice keeps the captain's changed choices", () => {
  mission().start();
  take("one", goalPlan("First plan"));
  keepFirstTask();
  const now = take("one", goalPlan("First plan"));
  expect(now.reviewProps.choices!.tasks.size).toBe(1);
});

it("a newer id replaces the plan, and an unchecked task stays unchecked", () => {
  mission().start();
  take("one", goalPlan("First plan"));
  keepFirstTask();
  const now = take("two", goalPlan("Second plan"));
  expect(now.thread!.plan!.title).toBe("Second plan");
  expect(now.thread!.plan!.tasks.map((item) => now.reviewProps.choices!.tasks.has(item.id))).toEqual([true, false]);
});

it("a block that does not decode draws nothing", () => {
  mission().start();
  for (const [i, block] of ['{"branches":[]}', "Just words."].entries()) {
    const now = take(`bad-${i}`, block);
    expect(now.thread!.plan).toBeUndefined();
    expect(now.reviewProps.choices).toBeUndefined();
  }
});

it("words handed over on the goal thread leave the taken plan as it is", async () => {
  mission().start();
  take("one", goalPlan("First plan"));
  await handOver("Which name?", "Done.");
  expect(mission().thread!.plan!.title).toBe("First plan");
});

it("a yes in words draws the card once and presses it once", async () => {
  mission().start();
  const block = goalPlan("First plan");
  mission().take({ id: "one", block });
  expect(mission().reviewProps.go).toBe(false);
  mission().take({ id: "one", block, go: "yes-1" });
  expect(mission().visible).toBe(true);
  expect(mission().reviewProps.go).toBe(true);
  mission().reviewProps.onGo();
  mission().take({ id: "one", block, go: "yes-1" });
  expect(mission().reviewProps.go).toBe(false);
});

it("a plan taken before the chat loaded still gets the saved history", () => {
  mission().start();
  const serial = mission().serial;
  take("one", goalPlan("First plan"));
  mission().restore([{ role: "user", text: "Хочу сайт" }], serial);
  expect(mission().thread!.history).toHaveLength(1);
  expect(mission().thread!.plan!.title).toBe("First plan");
});

it("the same answer read twice names the same newcomers and tasks, so a hire asked twice is one", () => {
  const ids = () => {
    mission().start();
    const plan = take("l-7f3a", goalPlan("First plan")).thread!.plan!;
    return [...plan.tasks, ...plan.roles, ...plan.subgoals!].map((item) => item.id);
  };
  const first = ids();
  mission().stop();
  expect(first.every((id) => id.startsWith("l7f3a-"))).toBe(true);
});
