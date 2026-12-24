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
const count = (text: string, part: string) => text.split(part).length - 1;
const talk: Line[] = [
  { role: "user", text: "Хочу двуязычный сайт студии, русский и английский." },
  { role: "assistant", text: "Понял. С чего начнём?" },
];

test("only enabled custom skills reach the chat, each once, and mission-dialogue alone opens goal discovery", async () => {
  const skills = [
    { id: "warm", label: "Tone", instruction: "Answer warmly." },
    { id: "french", label: "Goal discovery", instruction: "OFF RULE: always reply in French." },
    { id: "leaky", label: "Old", instruction: "api_key=disabled-and-never-sent" },
  ];
  const on = officer({ skills: [MISSION_DIALOGUE, "warm"], customSkills: skills, prompt: "Keep a calm tone." });
  // The host profile already carries the enabled instruction: it must not be repeated.
  const profile = "Identity: Nova.\nAnswer warmly.";
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => "Расскажите подробнее.");
  const chat = await discuss({ kind: "main" }, "Привет", send, profile, on, "ru");
  send.mockResolvedValueOnce("Для кого сайт?");
  await discuss({ kind: "main", history: talk }, "Дальше", send, profile, on, "ru");
  // A secret in a switched-off skill neither leaks nor blocks the conversation.
  const prompts = [send.mock.calls[0]![0], send.mock.calls[1]![0]];
  expect(chat.message).toBe("Расскажите подробнее.");
  for (const prompt of prompts) {
    expect(count(prompt, "Answer warmly.")).toBe(1);
    expect(count(prompt, "Keep a calm tone.")).toBe(1);
    expect(prompt).not.toContain("OFF RULE");
    expect(prompt).not.toContain("disabled-and-never-sent");
  }
  expect(send.mock.calls[0]![0]).toContain(GOAL_CONTINUATION_RULE);

  // Without the stable ID there is no discovery, even if a
  // disabled skill or the profile talks about goal discovery.
  const off = officer({ skills: ["warm"], customSkills: skills });
  await discuss({ kind: "main" }, "Привет", send, "goal discovery please", off, "ru");
  expect(send.mock.calls[2]![0]).not.toContain(GOAL_CONTINUATION_RULE);
  expect(send.mock.calls[2]![0]).toContain("Answer warmly.");

  // A record that predates the skills list keeps every rule it was given.
  const legacy = officer({ customSkills: [skills[0]!, skills[1]!] });
  await discuss({ kind: "main" }, "Привет", send, "", legacy, "ru");
  const old = send.mock.calls[3]![0];
  expect(old).toContain("Answer warmly.");
  expect(old).toContain("OFF RULE");
});

test("the infinite voyage rule follows mission-dialogue", () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  // Infinite voyage continuation rule is gated strictly by mission-dialogue.
  expect(goalContinuationRule(team)).toBe(GOAL_CONTINUATION_RULE);
  expect(dialoguePrompt("We achieved the goal", "", "en", true)).toContain(GOAL_CONTINUATION_RULE);
  const off = officer({ skills: [] });
  expect(goalContinuationRule(off)).toBe("");
  expect(dialoguePrompt("We achieved the goal", "", "en", false)).not.toContain(GOAL_CONTINUATION_RULE);
});
