import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { preparePlan } from "../ui/web/mission";
import { LIMITS, proposalPrompt, proposalSchema } from "../ui/web/protocol";

// F06 P4 part 3 (Liza 21.12): the officer names a task's area of work. The host hands the catalog's areas (crew
// profileOptions) like the skill library; the closed grammar has `area` as a required string, "" when none fits.
const areas = [
  { id: "software", label: "Software development" },
  { id: "data-analytics", label: "Data and analytics" },
];
const talk = [{ role: "user" as const, text: "Build a small shop with orders" }];

test("every task of the grammar has a required area of at most LIMITS.area characters, possibly empty", () => {
  const main = proposalSchema("main");
  if (main.type !== "object") throw Error("Expected proposal");
  const branches = main.properties.branches;
  if (branches?.type !== "array" || branches.items.type !== "object") throw Error("Expected branches");
  const tasks = branches.items.properties.tasks;
  if (tasks?.type !== "array" || tasks.items.type !== "object") throw Error("Expected tasks");
  expect(tasks.items.properties.area).toEqual({ type: "string", minLength: 0, maxLength: LIMITS.area });
  expect(tasks.items.required).toContain("area");
  expect(JSON.stringify(proposalSchema("edit"))).not.toContain("area");
});

test("the prompt lists the areas by id and name and asks for one id or an empty area", () => {
  const prompt = proposalPrompt({ kind: "main", history: talk }, "", "en", undefined, areas);
  expect(prompt).toContain('"area":"..."');
  expect(prompt).toContain("software (Software development)");
  expect(prompt).toContain("data-analytics (Data and analytics)");
  expect(prompt).toMatch(/area[^\n]*""/);
  const none = proposalPrompt({ kind: "main", history: talk }, "", "en");
  expect(none).not.toContain("software (");
  expect(none).toMatch(/area[^\n]*""/);
  expect(proposalPrompt({ kind: "edit", history: talk }, "", "en", undefined, areas)).not.toContain("software (");
});

test("preparing a plan sends the host's areas in the prompt", async () => {
  const team: Directory = {
    members: [
      { id: "captain", name: "Owner", kind: "human", role: "Captain" },
      { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "acc" },
    ],
    subscriptions: [{ id: "acc", name: "Main", provider: "Claude", profileId: "p", machineId: "m", ownerId: "captain", enabled: true }],
    machines: [{ id: "m", name: "keel", online: true, platform: "Linux" }],
  };
  const send = vi.fn((_prompt: string) => Promise.resolve("Which shop?"));
  await preparePlan({ kind: "main", history: talk }, send, "", team, "en", undefined, areas);
  expect(send).toHaveBeenCalledTimes(1);
  expect(send.mock.calls[0]?.[0]).toContain("software (Software development)");
});

test("the shorter task detail (87, Liza 21.12) is what the prompt promises in every language, with no longer example", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const prompt = proposalPrompt({ kind: "main", history: talk }, "", language, undefined, areas);
    expect(prompt).toContain(`task detail up to ${LIMITS.detail}`);
    for (const [, example] of prompt.matchAll(/"detail":"([^"]*)"/g)) expect([...(example ?? "")].length).toBeLessThanOrEqual(LIMITS.detail);
  }
  expect(LIMITS.detail).toBe(87);
  expect(LIMITS.area).toBe(16);
});
