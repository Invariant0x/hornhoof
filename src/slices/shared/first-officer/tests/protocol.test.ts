import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { discuss, goalContinuationRule, MISSION_DIALOGUE } from "../ui/web/mission";
import { dialoguePrompt, GOAL_CONTINUATION_RULE, type Line } from "../ui/web/protocol";

const officer = (extra: Partial<Directory["members"][number]>): Directory => ({
  members: [
    { id: "captain", name: "Captain person", kind: "human", role: "Owner" },
    { id: "mira", name: "Officer", kind: "agent", role: "Officer", subscriptionId: "acc", ...extra },
  ],
  subscriptions: [
    { id: "acc", name: "Main", profileId: "p", provider: "provider", machineId: "m", enabled: true, ownerId: "captain" },
  ],
  machines: [{ id: "m", name: "Air", platform: "mac", online: true }],
});
test("the profile goes to the model as it is, and mission-dialogue alone opens goal discovery", async () => {
  const profile = "Identity: Nova.\nAnswer warmly.";
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => "Расскажите подробнее.");
  const chat = await discuss({ kind: "main" }, "Привет", send, profile, officer({ skills: [MISSION_DIALOGUE] }), "ru");
  expect(chat.message).toBe("Расскажите подробнее.");
  expect(send.mock.calls[0]![0]).toContain(profile);
  expect(send.mock.calls[0]![0]).toContain(GOAL_CONTINUATION_RULE);

  // Without the stable ID there is no discovery, even if the profile talks about it.
  await discuss({ kind: "main" }, "Привет", send, "goal discovery please", officer({ skills: ["warm"] }), "ru");
  expect(send.mock.calls[1]![0]).not.toContain(GOAL_CONTINUATION_RULE);

  // A record that predates the skills list goes by its profile.
  await discuss({ kind: "main" }, "Привет", send, "goal discovery please", officer({}), "ru");
  expect(send.mock.calls[2]![0]).toContain(GOAL_CONTINUATION_RULE);
});

test("the infinite voyage rule follows mission-dialogue", () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  // Infinite voyage continuation rule is gated strictly by mission-dialogue.
  expect(goalContinuationRule(team)).toBe(GOAL_CONTINUATION_RULE);
  expect(dialoguePrompt("We achieved the goal", "", true)).toContain(GOAL_CONTINUATION_RULE);
  const off = officer({ skills: [] });
  expect(goalContinuationRule(off)).toBe("");
  expect(dialoguePrompt("We achieved the goal", "", false)).not.toContain(GOAL_CONTINUATION_RULE);
});
