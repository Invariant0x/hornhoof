import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { expect, test } from "vitest";
import { Review } from "../ui/web/Review";
import { decodeReply } from "../ui/web/decode";
import { initialChoices, proposal, selectedPlan } from "../ui/web/plan";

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

const makeRated = () =>
  proposal(
    {
      title: "Publish a website",
      result: "Receive one enquiry",
      branches: [
        {
          title: "Discovery",
          reason: "Understand the audience.",
          tasks: [
            {
              title: "Gather evidence",
              detail: "Collect the results in a table.",
              criteria: "Verified summary table",
              difficulty: 6,
              role: "Researcher",
              skills: ["User research"],
            },
          ],
        },
      ],
    },
    team,
  );

test("F54 difficulty & criteria flow to Brief.tasks, survive revisions, support legacy plans cleanly", () => {
  const built = makeRated();
  expect(built.tasks[0]!.difficulty).toBe(6);
  expect(built.tasks[0]!.acceptanceCriteria).toBe("Verified summary table");

  const choices = initialChoices(built);
  choices.difficulties = new Map([[built.tasks[0]!.id, 9]]);
  const revised = makeRated();
  const nextChoices = initialChoices(revised, built, choices);
  expect(nextChoices.difficulties?.get(revised.tasks[0]!.id)).toBe(9);
  const approved = selectedPlan(
    revised,
    nextChoices.tasks,
    nextChoices.staff,
    nextChoices.accounts,
    nextChoices.skills,
    team,
    nextChoices.difficulties,
  );
  expect(approved.tasks[0]!.difficulty).toBe(9);

  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Review plan={revised} team={team} choices={nextChoices} onAccept={async () => {}} onBack={() => {}} />
    </LocaleProvider>,
  );
  expect(html).toContain("Сложность · Gather evidence");
  expect(html).toContain("Verified summary table");
  expect(html).toContain("Критерий готовности");

  const legacyBrief = proposal(
    {
      title: "Legacy goal",
      result: "Legacy result",
      branches: [
        {
          title: "Step",
          reason: "Why",
          tasks: [{ title: "Old task", detail: "Old detail", role: "Analyst", skills: [] }],
        },
      ],
    },
    team,
    "en",
  );
  expect(legacyBrief.tasks[0]!.difficulty).toBeUndefined();
  expect(legacyBrief.tasks[0]!.acceptanceCriteria).toBeUndefined();
  const legacyHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Review plan={legacyBrief} team={team} onAccept={async () => {}} onBack={() => {}} />
    </LocaleProvider>,
  );
  expect(legacyHtml).toContain("—");
  expect(legacyHtml).not.toContain("Readiness criteria");
});

test("a result of up to 240 characters saved earlier is read and shown whole; keys nobody reads are ignored", () => {
  const result = "r".repeat(240);
  const task = { title: "Task", role: "Researcher", detail: "Collect the facts.", skills: [] };
  const reply = decodeReply(
    JSON.stringify({ title: "Goal", result, now: ["1"], branches: [{ title: "Step", reason: "Needed.", tasks: [task] }] }),
    "main",
  );
  if (reply.kind !== "plan") throw new Error("not a plan");
  expect(reply.plan).not.toHaveProperty("now");
  const plan = proposal(reply.plan, team);
  expect(plan.result).toBe(result);
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Review plan={plan} team={team} onAccept={async () => {}} onBack={() => {}} />
    </LocaleProvider>,
  );
  expect(html).toContain(result);
});
