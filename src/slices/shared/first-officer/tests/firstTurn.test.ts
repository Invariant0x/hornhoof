import { expect, test, vi } from "vitest";
import type { Directory, Member } from "@contract";
import { officerWords } from "../ui/web/words";
import { mayDeliverHeld, mayOpenOfficer, officerReadiness, officerSeat, withOfficer, withoutOpeningLabel, type NotReady } from "../ui/web/officerRules";
import { bubbles } from "../ui/web/officerRules";
import { dialoguePrompt, openingPrompt } from "../ui/web/protocol";
import { discuss, handOverTurns, openConversation, restoreThread } from "../ui/web/mission";
import { attemptKey, settled } from "../ui/web/attempt";
import { mission } from "../ui/web/missionCopy";

// The officer's first message is the selected model's own turn. Nothing is written for it in advance.

const LANGUAGES = ["en", "ru", "pt-BR"] as const;
// The sentences the old scenario fixed. None of them may be found in any word table, prompt or bubble again.
const OLD_LINES = ["Where are we headed", "Куда отправимся", "Para onde vamos", "fixed greeting", "do not greet again"];

const ready: Directory = {
  members: [
    { id: "captain", name: "Captain", kind: "human", role: "Owner" },
    { id: "mira", name: "Officer", kind: "agent", role: "First officer", subscriptionId: "acc" },
  ],
  subscriptions: [{ id: "acc", name: "Main", provider: "Local", profileId: "p1", machineId: "home", enabled: true, ownerId: "captain" }],
  machines: [{ id: "home", name: "Workstation", platform: "mac", online: true }],
};

test("no fixed first line exists: not in the words, not in a prompt, not in a bubble", () => {
  for (const language of LANGUAGES) {
    expect(officerWords[language]).not.toHaveProperty("greeting");
    const everything = [
      JSON.stringify(officerWords[language]),
      dialoguePrompt({ kind: "main" }, "I don't know", "", language, true),
      dialoguePrompt({ kind: "main" }, "hi", "Sharp, terse.", language),
      openingPrompt("Friendly and warm.", language, true),
    ].join("\n");
    for (const line of OLD_LINES) expect(everything).not.toContain(line);
  }
  // With no saved line there is nothing to show: the chat is empty until the model speaks.
  expect(bubbles([])).toEqual([]);
});

test("the opening prompt carries the officer's own profile and language, and no sentence, example or topic", () => {
  const profile = "Identity: Nova, first officer. Character: sharp and brief.";
  const prompt = openingPrompt(profile, "ru");
  expect(prompt).toContain(profile);
  expect(prompt).toContain("Russian");
  expect(prompt).toContain("one short question about the goal");
  expect(prompt).not.toMatch(/\?/); // the prompt itself asks nothing and quotes no question
  expect(prompt).not.toMatch(/for example|e\.g\.|such as|hornhoof|terminal|trading/i);
  expect(prompt).not.toMatch(/json/i);
  expect(openingPrompt("", "en")).not.toContain("Your profile");
});

test("the captain's own first message is answered on the merits, with no earlier greeting assumed", () => {
  const prompt = dialoguePrompt({ kind: "main" }, "I don't know", "", "en", true);
  expect(prompt).toMatch(/first message in this conversation/i);
  expect(prompt).toMatch(/not a generic list/i);
  expect(prompt).toMatch(/real working goal/i);
  const later = dialoguePrompt({ kind: "main", history: [{ role: "user", text: "a" }, { role: "assistant", text: "b" }] }, "x", "", "en", true);
  expect(later).not.toMatch(/first message in this conversation/i);
  expect(dialoguePrompt({ kind: "child", parent: "p" }, "x", "", "en", true)).not.toMatch(/first message in this conversation/i);
});

test("one real turn opens an empty conversation, once, through the sender it is given", async () => {
  const send = vi.fn(async (_prompt: string, _history: readonly unknown[], _visible: string) => "Capitán? Dime, ¿qué quieres lograr?");
  const result = await openConversation({ kind: "main" }, send, "Identity: Nova.", ready, "en");
  expect(result.message).toBe("Capitán? Dime, ¿qué quieres lograr?");
  expect(send).toHaveBeenCalledTimes(1);
  const [prompt, history, visible] = send.mock.calls[0]!;
  expect(prompt).toContain("Identity: Nova.");
  expect(history).toEqual([]);
  expect(visible).toBe(mission.en.opening); // a routing label, never a captain utterance
  // The officer's own line is the first line of the thread, so nothing later claims that nothing was said.
  expect(result.next).toEqual({ kind: "main", history: [{ role: "assistant", text: "Capitán? Dime, ¿qué quieres lograr?" }] });
  // A thread that already has anything in it is never opened again.
  for (const thread of [{ kind: "main" as const, history: [{ role: "user" as const, text: "hi" }, { role: "assistant" as const, text: "yes" }] }, { kind: "child" as const, parent: "p" }, { kind: "edit" as const }]) {
    expect((await openConversation(thread, send, "", ready, "en")).message).toBe("");
  }
  expect(send).toHaveBeenCalledTimes(1);
});

test("a failed opening shows no line from the agent and keeps the thread as it was", async () => {
  const fail = vi.fn(async () => {
    throw Object.assign(new Error("down"), { status: 429 });
  });
  const result = await openConversation({ kind: "main" }, fail, "", ready, "en");
  expect(result.next).toBeUndefined();
  expect(result.message).toBe(mission.en.limit);
  const bad = await openConversation({ kind: "main" }, vi.fn(async () => '{"plan":{}}'), "", ready, "en");
  expect(bad.next).toBeUndefined();
});

test("the model opens only when it is ready, the thread is empty and the captain has not written", () => {
  const base = { ready: true, thread: { kind: "main" }, confirmed: false, lines: 0, held: false, typed: false, opening: false };
  expect(mayOpenOfficer(base)).toBe(true);
  for (const patch of [
    { ready: false },
    { confirmed: true },
    { lines: 2 }, // a saved conversation: a return or a second window opens nothing
    { held: true }, // the captain wrote first and waits for a model
    { typed: true },
    { opening: true }, // one opening in flight
    { thread: undefined },
    { thread: { kind: "main", history: [{ role: "user" }] } },
    { thread: { kind: "main", draft: {} } },
    { thread: { kind: "main", plan: {} } },
    { thread: { kind: "child", parent: "p" } },
    { thread: { kind: "edit", selected: {} } },
  ])
    expect(mayOpenOfficer({ ...base, ...patch })).toBe(false);
});

test("officerReadiness reports why a model is not ready, while officer copy stays plain and free of technical chat notices", () => {
  const ok = { directory: ready, canLink: true, paused: false };
  expect(officerReadiness(ok)).toEqual({ ready: true });
  const without = (patch: Partial<Directory["subscriptions"][number]>): Directory => ({ ...ready, subscriptions: [{ ...ready.subscriptions[0]!, ...patch }] });
  const cases: Array<[NotReady, Parameters<typeof officerReadiness>[0]]> = [
    ["pause", { ...ok, paused: true }],
    ["session", { ...ok, canLink: false }],
    ["subscription", { ...ok, directory: { ...ready, members: ready.members.map((m) => (m.id === "mira" ? { ...m, subscriptionId: undefined } : m)) } }],
    ["disabled", { ...ok, directory: without({ enabled: false }) }],
    ["profile", { ...ok, directory: without({ profileId: " " }) }],
    ["machine", { ...ok, directory: { ...ready, machines: [{ ...ready.machines[0]!, online: false }] } }],
  ];
  for (const [reason, state] of cases) {
    expect(officerReadiness(state)).toEqual({ ready: false, reason });
  }
  for (const language of LANGUAGES) expect(Object.values(officerWords[language]).every((word) => typeof word === "string")).toBe(true);
  expect(officerReadiness({ ...ok, paused: true, canLink: false })).toEqual({ ready: false, reason: "pause" });
});

test("a retry of the same attempt keeps its key; a new attempt gets a new one", () => {
  let n = 0;
  const make = () => `k${++n}`;
  const send = { kind: "mission" as const, recipient: "mira", scope: "held:c:main", text: "  Ship the report " };
  const first = attemptKey(undefined, send, make);
  expect(first).toMatchObject({ key: "k1", reused: false });
  // A refusal or a lost answer: the same attempt (the text counts after trim) is the same letter.
  expect(attemptKey(first, { ...send, text: "Ship the report" }, make)).toMatchObject({ key: "k1", reused: true });
  expect(n).toBe(1);
  // Anything else about it is a new attempt.
  for (const change of [{ text: "Ship the report now" }, { recipient: "dev" }, { kind: "direct" as const }, { scope: "held:c:child" }])
    expect(attemptKey(first, { ...send, ...change }, make).reused).toBe(false);
  // An answered attempt is dropped; the same text afterwards is a new attempt with a new key.
  const again = attemptKey(settled(), send, make);
  expect(again.reused).toBe(false);
  expect(again.key).not.toBe(first.key);
});

test("an answer held while no model is ready is delivered once the officer is reachable, and not twice", () => {
  const ready = { held: true, canLink: true, connected: true, paused: false, confirmed: false, busy: false };
  expect(mayDeliverHeld(ready)).toBe(true);
  for (const patch of [{ held: false }, { canLink: false }, { connected: false }, { paused: true }, { confirmed: true }, { busy: true }])
    expect(mayDeliverHeld({ ...ready, ...patch })).toBe(false);
});

// F54/P3 edge: the welcome skipped, the starting crew holds only the captain.

const captainOnly: Directory = { members: [{ id: "captain", kind: "human", name: "", role: "Captain" }], subscriptions: [], machines: [] };
const fresh = (): Member => ({ id: "mira", kind: "agent", name: "Mira", role: "First officer" });

test("a captain-only crew gets the existing officer seat: one mira, no subscription, made once", () => {
  let made = 0;
  const make = () => (made++, fresh());
  expect(officerSeat(captainOnly, [])).toBe("seat");
  const seated = withOfficer(captainOnly, [], make);
  expect(made).toBe(1);
  expect(seated.members.filter((m) => m.id === "mira")).toEqual([fresh()]);
  expect(seated.members.find((m) => m.id === "mira")?.subscriptionId).toBeUndefined();
  expect(seated.subscriptions).toEqual([]);
  // Seated already: the same officer stays, nothing new is made (no second officer, no second history).
  expect(officerSeat(seated, [])).toBe("present");
  expect(withOfficer(seated, [], make)).toBe(seated);
  expect(made).toBe(1);
});

test("an officer excluded on the server or gone through the airlock is never brought back", () => {
  const excluded: Directory = { ...captainOnly, members: [...captainOnly.members, { ...fresh(), excluded: { at: 1, by: "captain" } }] };
  const human: Directory = { ...captainOnly, members: [...captainOnly.members, { id: "mira", kind: "human", name: "Mira", role: "Guest" }] };
  for (const [crew, gone] of [[excluded, []], [captainOnly, ["mira"]], [human, []]] as const) {
    let made = 0;
    expect(officerSeat(crew, gone)).toBe("gone");
    expect(withOfficer(crew, gone, () => (made++, fresh()))).toBe(crew);
    expect(made).toBe(0);
    // Nothing to greet from and nothing to ask a model: the officer's chat is simply absent.
    expect(crew.members.filter((m) => m.id === "mira").length).toBeLessThanOrEqual(1);
  }
});

test("the captain's first answer after the opening is sent with the opening line, and is not called the first thing said", async () => {
  const opened = await openConversation({ kind: "main" }, async () => "Where are you headed?", "", ready, "en");
  const send = vi.fn(async (_prompt: string, _history: readonly unknown[], _visible: string) => "Mars is far. Why Mars?");
  const reply = await discuss(opened.next!, "To Mars", send, "", ready, "en");
  const [prompt, history] = send.mock.calls[0]!;
  expect(history).toEqual([{ role: "assistant", text: "Where are you headed?" }]);
  expect(prompt).not.toMatch(/nothing was said|first message in this conversation/i);
  expect(reply.next?.history).toEqual([
    { role: "assistant", text: "Where are you headed?" },
    { role: "user", text: "To Mars" },
    { role: "assistant", text: "Mars is far. Why Mars?" },
  ]);
});

test("after a reload the history is the same: the saved lines restore the opening line and what followed", async () => {
  const opened = await openConversation({ kind: "main" }, async () => "Where are you headed?", "", ready, "en");
  const guard = { serial: 1, currentSerial: 1, boundIdentity: "a", currentIdentity: "a", mounted: true, active: false, preparing: false, hasChoices: false, visible: false, touched: false };
  // Only the opening was said: the saved page holds its one line and the thread is restored from it.
  expect(restoreThread({ kind: "main" }, [{ role: "assistant", text: "Where are you headed?" }], guard)).toEqual(opened.next);
  // After the captain answered, the same lines give the same history as the live thread had.
  const lines = [
    { role: "assistant" as const, text: "Where are you headed?" },
    { role: "user" as const, text: "To Mars" },
    { role: "assistant" as const, text: "Mars is far. Why Mars?" },
  ];
  expect(restoreThread({ kind: "main" }, lines, guard)?.history).toEqual(lines);
});

test("the routing label of the opening is never a line of the captain's, in any language", () => {
  for (const language of LANGUAGES) {
    const label = mission[language].opening;
    expect(withoutOpeningLabel([{ role: "user", text: label }, { role: "assistant", text: "Where to?" }])).toEqual([{ role: "assistant", text: "Where to?" }]);
  }
  const said = [{ role: "user", text: "To Mars" }, { role: "assistant", text: "Why?" }];
  expect(withoutOpeningLabel(said)).toEqual(said);
  // A label with no answer after it is not a routing label of an opening that spoke: it stays.
  const alone = [{ role: "user", text: mission.en.opening }];
  expect(withoutOpeningLabel(alone)).toEqual(alone);
});

test("waiting letters are handed over before any is answered, each as itself, with the earlier ones behind it", async () => {
  const sent: Array<{ id: string; visible: string; history: string[]; prompt: string }> = [];
  const answers: Array<(text: string) => void> = [];
  const turns = handOverTurns(
    { kind: "main", history: [{ role: "assistant", text: "Where to?" }] },
    [
      { requestId: "mission_a", text: "To Mars" },
      { requestId: "mission_b", text: "And then Venus" },
    ],
    (letter, prompt, history, visible) => {
      sent.push({ id: letter.requestId, visible, history: history.map((line) => line.text), prompt });
      return new Promise<string>((resolve) => answers.push(resolve));
    },
    "",
    ready,
    "en",
  );
  // Both went in the same pass: nothing was awaited between them.
  expect(sent.map((s) => [s.id, s.visible, s.history])).toEqual([
    ["mission_a", "To Mars", ["Where to?"]],
    ["mission_b", "And then Venus", ["Where to?", "To Mars"]],
  ]);
  expect(sent[0]!.prompt).toContain("To Mars");
  answers.forEach((answer, i) => answer(`Answer ${i + 1}`));
  expect((await Promise.all(turns)).map((reply) => reply.message)).toEqual(["Answer 1", "Answer 2"]);
});
