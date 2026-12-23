import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { discuss } from "../ui/web/mission";
import { dialoguePrompt, LIMITS } from "../ui/web/protocol";

// F06 P4 part 3 (Liza 21.12): the officer names a task's area of work. The host hands the catalog's areas (crew
// profileOptions) like the skill library; the closed grammar has `area` as a required string, "" when none fits.
const areas = [
  { id: "software", label: "Software development" },
  { id: "data-analytics", label: "Data and analytics" },
];
const talk = [{ role: "user" as const, text: "Build a small shop with orders" }];

test("a subgoal prompt lists the areas by id and name and asks for one id or an empty area", () => {
  const prompt = dialoguePrompt({ kind: "child", history: talk }, "Go", "", "en", false, areas);
  expect(prompt).toContain('"area":"..."');
  expect(prompt).toContain("software (Software development)");
  expect(prompt).toContain("data-analytics (Data and analytics)");
  expect(prompt).toContain("write only the id");
  const none = dialoguePrompt({ kind: "child", history: talk }, "Go", "", "en");
  expect(none).not.toContain("software (");
  expect(none).toMatch(/area[^\n]*""/);
  expect(dialoguePrompt({ kind: "edit", history: talk }, "Go", "", "en", false, areas)).not.toContain("software (");
});

test("a turn about a subgoal sends the host's areas in the prompt", async () => {
  const team: Directory = {
    members: [
      { id: "captain", name: "Owner", kind: "human", role: "Captain" },
      { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "acc" },
    ],
    subscriptions: [{ id: "acc", name: "Main", provider: "Claude", profileId: "p", machineId: "m", ownerId: "captain", enabled: true }],
    machines: [{ id: "m", name: "keel", online: true, platform: "Linux" }],
  };
  const send = vi.fn((_prompt: string) => Promise.resolve("Which shop?"));
  await discuss({ kind: "child", history: talk }, "Which?", send, "", team, "en", undefined, [], areas);
  expect(send).toHaveBeenCalledTimes(1);
  expect(send.mock.calls[0]?.[0]).toContain("software (Software development)");
});

test("the shorter task detail (87, Liza 21.12) is what the subgoal prompt promises in every language, with no longer example", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const prompt = dialoguePrompt({ kind: "child", history: talk }, "Go", "", language, false, areas);
    expect(prompt).toContain(`detail ${LIMITS.detail},`);
    for (const [, example] of prompt.matchAll(/"detail":"([^"]*)"/g)) expect([...(example ?? "")].length).toBeLessThanOrEqual(LIMITS.detail);
  }
  expect(LIMITS.detail).toBe(87);
  expect(LIMITS.area).toBe(16);
});
