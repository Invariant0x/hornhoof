import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { decodePlan, decodeReply } from "../ui/web/decode";
import { preparePlan } from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import { initialChoices, proposal, selectedPlan, type Discussion } from "../ui/web/plan";
import { proposalPrompt } from "../ui/web/protocol";
import { Review } from "../ui/web/Review";
import { officerWords } from "../ui/web/words";

// F54→F55: a department only when the first officer proposes one with the plan. No form, no flags, no repeat of tasks.

const team: Directory = {
  members: [
    { id: "captain", name: "Captain", kind: "human", role: "Owner" },
    { id: "mira", name: "Officer", kind: "agent", role: "First officer", subscriptionId: "acc" },
    { id: "dev", name: "Dana", kind: "agent", role: "Developer", subscriptionId: "acc" },
  ],
  subscriptions: [
    { id: "acc", name: "Main", provider: "Local", profileId: "p1", machineId: "home", enabled: true, ownerId: "captain" },
  ],
  machines: [{ id: "home", name: "Workstation", platform: "mac", online: true }],
};
const task = (title: string, role: string) => ({
  title,
  detail: "Do it.",
  criteria: "Observable result",
  difficulty: "4",
  role,
  skills: [],
});
const base = {
  title: "Reach the result",
  result: "One observable outcome",
  branches: [
    { title: "Find", reason: "Learn first.", tasks: [task("Gather evidence", "Researcher")] },
    { title: "Build", reason: "Then make it.", tasks: [task("Build the part", "Developer")] },
    { title: "Decide", reason: "Own it.", tasks: [task("Approve release", "Captain")] },
  ],
};
const department = { name: "Delivery", purpose: "Keeps the work moving.", lead: "2", tasks: ["1", "2"] };
const decode = (extra: object) => decodePlan(JSON.stringify({ ...base, ...extra }));
const refused = (extra: object) => expect(() => decode(extra)).toThrowError(/Invalid proposal/);

test("a plan without departments is unchanged: no field, no section, no new control", () => {
  for (const extra of [{}, { departments: [] }, { departments: null }]) {
    const brief = proposal(decode(extra), team);
    expect(brief).not.toHaveProperty("departments");
    const choices = initialChoices(brief);
    expect(selectedPlan(brief, choices.tasks, choices.staff)).not.toHaveProperty("departments");
  }
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Review plan={proposal(decode({}), team)} team={team} onBack={() => {}} onAccept={async () => {}} />
    </LocaleProvider>,
  );
  expect(html).not.toContain(mission.en.department + ":");
});

test("a proposed department keeps local ids and a lead taken from the plan's own assignee", () => {
  const brief = proposal(decode({ departments: [department] }), team);
  const [dept] = brief.departments!;
  expect(dept).toEqual({
    name: "Delivery",
    purpose: "Keeps the work moving.",
    leadId: "dev",
    taskIds: [brief.tasks[0]!.id, brief.tasks[1]!.id],
  });
  // A department without a lead is allowed; the lead may be a role the plan hires.
  const none = proposal(decode({ departments: [{ ...department, lead: "" }] }), team);
  expect(none.departments![0]).not.toHaveProperty("leadId");
  const hired = proposal(decode({ departments: [{ ...department, lead: "1" }] }), team);
  expect(hired.departments![0]!.leadId).toBe(hired.roles[0]!.id);
  // Numbers may arrive as JSON numbers; they mean the same tasks.
  expect(proposal(decode({ departments: [{ ...department, lead: 2, tasks: [1, 2] }] }), team).departments![0]!.taskIds).toHaveLength(2);
});

test("a wrong department refuses the whole proposal, like a wrong task", () => {
  refused({ departments: [{ ...department, tasks: ["1", "9"] }] }); // not a task of the plan
  refused({ departments: [{ ...department, tasks: ["0"], lead: "" }] });
  refused({ departments: [{ ...department, tasks: [] }] }); // an empty department
  refused({ departments: [{ ...department, tasks: ["1", "1"] }] });
  refused({ departments: [department, { ...department, name: "Other", tasks: ["2"], lead: "" }] }); // a task in two
  refused({ departments: [{ ...department, lead: "3" }] }); // a lead outside its own tasks
  refused({ departments: [department, { ...department, name: "  delivery ", tasks: ["3"], lead: "" }] }); // a repeated name
  refused({ departments: [{ ...department, name: "" }] });
  refused({ departments: [{ ...department, purpose: "see https://example.com" }] });
  // Nothing the host or F55 owns may ride along.
  for (const key of ["orders", "firstOrder", "repositories", "agentIds", "leadId"]) {
    refused({ departments: [{ ...department, [key]: ["x"] }] });
  }
  // A captain-owned task cannot lead: the proposal is refused when it is built.
  const lead = decode({ departments: [{ ...department, tasks: ["3"], lead: "3" }] });
  expect(() => proposal(lead, team)).toThrowError(/Invalid proposal/);
  // A subgoal proposal never carries a department.
  const child = JSON.stringify({ ...base, branches: [base.branches[0]], departments: [{ ...department, tasks: ["1"], lead: "" }] });
  expect(() => decodeReply(child, "child")).toThrowError(/Invalid proposal/);
});

test("a task the captain declines leaves its department; the last one removes it; a declined role leaves no lead", () => {
  const brief = proposal(decode({ departments: [department, { name: "Review", purpose: "Checks.", tasks: ["3"] }] }), team);
  const choices = initialChoices(brief);
  const [first, second, third] = brief.tasks;
  choices.tasks.delete(first!.id);
  let approved = selectedPlan(brief, choices.tasks, choices.staff);
  expect(approved.departments!.map((d) => d.taskIds)).toEqual([[second!.id], [third!.id]]);
  expect(approved.departments![0]!.leadId).toBe("dev");
  choices.tasks.delete(second!.id);
  choices.tasks.delete(third!.id);
  approved = selectedPlan(brief, new Set(), choices.staff);
  expect(approved.departments).toBeUndefined();
  // The role "Researcher" is declined: tasks fall back to the officer, and a lead that was that role is dropped.
  const hired = proposal(decode({ departments: [{ ...department, lead: "1" }] }), team);
  const state = initialChoices(hired);
  state.staff.delete(hired.roles[0]!.id);
  const kept = selectedPlan(hired, state.tasks, state.staff);
  expect(kept.departments![0]).not.toHaveProperty("leadId");
  expect(kept.departments![0]!.taskIds).toHaveLength(2);
});

test("Review shows a department as a plan line, with no new control, in every language", () => {
  const brief = proposal(decode({ departments: [department] }), team);
  const choices = initialChoices(brief);
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Review plan={brief} team={team} choices={choices} onBack={() => {}} onAccept={async () => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain(`${mission[language].department}:</b> Delivery`);
    expect(html).toContain("Dana");
    expect(html).toContain("Gather evidence, Build the part");
    expect((html.match(/type="checkbox"/g) ?? []).length).toBe(brief.roles.length + brief.tasks.length);
    expect(officerWords[language].departmentFailed.length).toBeGreaterThan(10);
    // The message may follow an approval that started nothing: it must not claim a start.
    expect(officerWords[language].departmentFailed).not.toMatch(/запущ|started|iniciad/i);
  }
  // A declined task leaves the line at once.
  choices.tasks.delete(brief.tasks[0]!.id);
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Review plan={brief} team={team} choices={choices} onBack={() => {}} onAccept={async () => {}} />
    </LocaleProvider>,
  );
  expect(html).not.toContain("Gather evidence, Build the part");
});

test("the prompt describes only the field's format and imposes no department or topic", () => {
  const thread: Discussion = { kind: "main", history: [{ role: "user", text: "ship it" }, { role: "assistant", text: "Ok." }] };
  const prompt = proposalPrompt(thread, "", "en");
  expect(prompt).toContain("departments is optional");
  expect(prompt).toContain("unless the conversation shows");
  expect(prompt).not.toMatch(/orders|repositor|agentIds|firstOrder|hornhoof|terminal|trading/i);
  expect(proposalPrompt({ kind: "child", history: thread.history }, "", "en")).not.toContain("departments");
  expect(proposalPrompt({ kind: "edit", history: thread.history }, "", "en")).not.toContain("departments");
});

test("a bad department answer keeps the conversation, tells why and asks for a correction next time", async () => {
  const thread: Discussion = { kind: "main", history: [{ role: "user", text: "ship it" }, { role: "assistant", text: "Ok." }] };
  const bad = JSON.stringify({ ...base, departments: [{ ...department, tasks: ["7"] }] });
  const send = vi.fn(async (_prompt: string) => bad);
  const result = await preparePlan(thread, send, "", team, "en");
  expect(result.next).toBeUndefined();
  expect(result.issue).toBe("department");
  expect(result.message).toBe(mission.en.invalidDepartment);
  const retry = await preparePlan({ ...thread, repair: result.issue }, send, "", team, "en");
  expect(send.mock.calls[1]![0]).toContain("in departments, name tasks only by their number");
  expect(retry.issue).toBe("department");
});
