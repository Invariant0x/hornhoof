import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import { decodePlan } from "../ui/web/decode";
import { PlanCard } from "../ui/web/PlanCard";

const task = {
  title: "Gather evidence",
  role: "Researcher",
  detail: "Collect the results in a table.",
  criteria: "Verified summary table",
  difficulty: 6,
  skills: ["User research"],
};
const first = {
  title: "Discovery",
  reason: "Understand the audience.",
  tasks: [task, { ...task, title: "Compare options", skills: ["User research", "Comparison"] }],
};
const second = {
  title: "Delivery",
  reason: "Prepare a release.",
  tasks: [
    { ...task, title: "Build page", role: "Developer" },
    { ...task, title: "Approve release", role: "Captain" },
  ],
};
const payload = { title: "Publish a website", result: "Receive one enquiry", branches: [first, second] };
test("a plan's text is kept as written, and a long one is read without stalling", () => {
  const taken = (detail: string) =>
    decodePlan(JSON.stringify({ ...payload, branches: [{ ...first, tasks: [{ ...task, detail }] }] })).branches[0]!
      .tasks[0]!.detail;
  const kept =
    "alex@example.com https://x.com/a/status/1234567890123?token=abc localhost 127.0.0.1 task-description-long";
  expect(taken(kept)).toBe(kept);
  const code = "Answers in < 200 ms, version >= 2, `Vec<String>`";
  expect(taken(code)).toBe(code);
  expect(taken("Crew \u202e\u{1F469}\u200d\u{1F680}")).toBe("Crew \u{1F469}\u200d\u{1F680}");
  const many = { ...payload, branches: Array.from({ length: 30 }, () => ({ ...first, reason: "Довод. ".repeat(40) })) };
  expect(JSON.stringify(many).length).toBeGreaterThan(8000);
  expect(decodePlan(JSON.stringify(many)).branches).toHaveLength(30);
  // The card shows what will start: nothing of a long task is cut off.
  expect(taken("a".repeat(1 << 20))).toHaveLength(1 << 20);
});

test("a task of the captain is said in the language of the page, a role as it was written", () => {
  const block = JSON.stringify({ ...payload, branches: [{ ...second, tasks: [task, { ...task, role: "captain" }] }] });
  const card = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <PlanCard block={block} />
    </LocaleProvider>,
  );
  expect(card).toContain("<small>Researcher</small>");
  expect(card).toContain("<small>Капитан</small>");
});

test("a department without purpose is shown without a separator, while one with purpose keeps it", () => {
  const block = JSON.stringify({
    ...payload,
    departments: [{ name: "Ops" }, { name: "Design", purpose: "Brand and pages" }],
  });
  const card = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <PlanCard block={block} />
    </LocaleProvider>,
  );
  expect(card).toContain("<p><b>Department:</b> Ops</p>");
  expect(card).toContain("<p><b>Department:</b> Design · Brand and pages</p>");
});
