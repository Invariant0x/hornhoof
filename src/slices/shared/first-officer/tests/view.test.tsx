import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { decodeChat, decodePlan } from "../ui/web/decode";
import { delivered, discuss, restoreThread, scope, useMission } from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import { PlanCard } from "../ui/web/PlanCard";
import type { Discussion, Line } from "../ui/web/protocol";

const team: Directory = {
  members: [
    { id: "captain", name: "Sensitive person", kind: "human", role: "Researcher" },
    {
      id: "mira",
      name: "Private nickname",
      kind: "agent",
      role: "Officer",
      subscriptionId: "account-id",
    },
    {
      id: "web",
      name: "Existing agent",
      kind: "agent",
      role: "Developer",
      subscriptionId: "account-id",
    },
  ],
  subscriptions: [
    {
      id: "account-id",
      name: "Private link",
      profileId: "private-id",
      provider: "provider",
      machineId: "home",
      enabled: true,
      ownerId: "captain",
    },
  ],
  machines: [{ id: "home", name: "Workstation", platform: "Private machine", online: true }],
};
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
const json = JSON.stringify(payload);
const thread: Discussion = { kind: "main" };

test("the plan card shows the plan and nothing to press", () => {
  const shown = (block: string) =>
    renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <PlanCard block={block} />
      </LocaleProvider>,
    );
  const html = shown(JSON.stringify({ ...payload, departments: [{ name: "Studio", purpose: "Ships it", lead: "1", tasks: ["1"] }] }));
  for (const word of ["Publish a website", "Receive one enquiry", "Discovery", "Gather evidence", "Approve release", "Captain", "Verified summary table", "Studio", "Ships it", mission.ru.department, mission.ru.criteria]) {
    expect(html).toContain(word);
  }
  expect(html).not.toMatch(/<(button|input|select)\b/);
  for (const bad of ["Just words.", '{"branches":[]}']) expect(shown(bad)).toBe("");
});

test("the first message and short follow-ups stay plain text with no JSON prompt or goal coercion", async () => {
  const send = vi.fn(
    async (_prompt: string, _history: readonly Line[], _display: string) => "Привет! Конечно, говорим по-русски.",
  );
  const style = "Identity: Nova (first officer). Captain nickname: Alex.\nUse a conversational tone.";
  const initial = await discuss(thread, "привет, по русски давай говорить", send, style, team, "en");
  expect(send).toHaveBeenCalledTimes(1);
  const firstPrompt = send.mock.calls[0]![0];
  expect(firstPrompt).toContain(style);
  expect(firstPrompt).toContain("привет, по русски давай говорить");
  expect(firstPrompt).not.toMatch(/\bjson\b/i);
  expect(firstPrompt).not.toContain("branches");
  expect(firstPrompt).not.toContain("Write user-facing text in English");
  expect(send.mock.calls[0]![1]).toEqual([]);
  expect(send.mock.calls[0]![2]).toBe("привет, по русски давай говорить");
  expect(initial.message).toBe("Привет! Конечно, говорим по-русски.");

  // If a stubborn model still wraps a greeting in JSON, use only its safe message without technical errors or leaks.
  send.mockResolvedValueOnce(
    '\x60\x60\x60json\n{"title":"Hidden","analysis":"secret","branches":[],"message":"Конечно, говорим по-русски."}\n\x60\x60\x60',
  );
  const wrapped = await discuss(initial.next!, "что?", send, style, team, "en");
  expect(send).toHaveBeenCalledTimes(2);
  expect(send.mock.calls[1]![1]).toEqual([
    { role: "user", text: "привет, по русски давай говорить" },
    { role: "assistant", text: initial.message },
  ]);
  expect(send.mock.calls[1]![0]).not.toContain(initial.message);
  expect(wrapped.message).toBe("Конечно, говорим по-русски.");

  // Analysis tokens and wrappers without a safe message are never leaked; a plan block is not a line of talk.
  for (const bad of [
    "<think>internal reasoning</think>Привет",
    "<|channel|>analysis<|message|>Привет",
    '{"message":"<think>secret</think>Привет"}',
    '{"branches":[]}',
    json,
  ]) {
    expect(() => decodeChat(bad)).toThrow();
  }
  const unsolicited = await discuss(thread, "привет", async () => json, "", team, "ru");
  expect(unsolicited.message).toBe(mission.ru.invalid);
  expect(unsolicited.next).toBeUndefined();
});

test("useMission keeps host compatibility and localizes its words", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    let captured: ReturnType<typeof useMission> | undefined;
    function Probe() {
      captured = useMission(team);
      return null;
    }
    renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Probe />
      </LocaleProvider>,
    );
    expect(captured).toBeDefined();
    expect(captured!.text.review).toBe(mission[language].review);
    expect(typeof captured!.reply).toBe("function");
  }
});

test("each successful exchange keeps one complete pair and errors do not invent replies", async () => {
  let current = thread;
  for (let n = 0; n < 10; n++) {
    const next = await discuss(current, "question " + n, async () => "answer " + n, "", team, "en");
    current = next.next!;
  }
  expect(current.history).toHaveLength(12);
  expect(current.history?.[0]).toEqual({ role: "user", text: "question 4" });
  const send = vi.fn(async () => {
    throw { status: 429 };
  });
  const failed = await discuss(current, "ask", send, "", team, "en");
  expect(failed).toEqual({ message: mission.en.limit });
  expect(send).toHaveBeenCalledTimes(1);
});

test("a failed turn rejects with a localized reason, mutates nothing and is never retried", async () => {
  const open: Discussion = {
    kind: "main",
    history: [
      { role: "user", text: "Hi" },
      { role: "assistant", text: "Hello" },
    ],
  };
  const snapshot = structuredClone(open);
  const send = vi.fn(async () => {
    throw { status: 401 };
  });
  const denied = await discuss(open, "Ask", send, "", team, "pt-BR");
  expect(send).toHaveBeenCalledTimes(1);
  expect(denied.next).toBeUndefined();
  expect(() => delivered(denied)).toThrow(mission["pt-BR"].access);
  const garbled = await discuss(open, "Ask", async () => '{"branches":[]}', "", team, "ru");
  expect(garbled.next).toBeUndefined();
  expect(() => delivered(garbled)).toThrow(mission.ru.invalid);
  expect(open).toEqual(snapshot);
  expect(delivered({ message: "" })).toBe("");
  expect(delivered({ message: "ok", next: open })).toBe("ok");

  // Busy and stale sessions reject instead of reporting success, and never reach the model.
  let captured: ReturnType<typeof useMission> | undefined;
  function Probe() {
    captured = useMission(team);
    return null;
  }
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Probe />
    </LocaleProvider>,
  );
  const hook = captured!;
  const guarded = vi.fn(async () => "never");
  await expect(hook.reply("Hi", guarded)).rejects.toThrow(mission.en.busy);
  await expect(hook.open(guarded)).rejects.toThrow(mission.en.busy);
  hook.start();
  await expect(hook.reply("Hi", guarded)).rejects.toThrow(mission.en.cancelled);
  await expect(hook.open(guarded)).rejects.toThrow(mission.en.cancelled);
  expect(guarded).not.toHaveBeenCalled();
});

test("what the captain writes goes to the officer as written, the history too", async () => {
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => "Понял.");
  const words =
    "пароль: secret, alex@example.com, https://server.internal/api/x, 127.0.0.1, +7 999 123-45-67, sk-0123456789xyz";
  const history: Line[] = [{ role: "user", text: words }];
  const result = await discuss({ ...thread, history }, words, send, words, team, "ru");
  expect(result.message).toBe("Понял.");
  expect(send.mock.calls[0]![0]).toContain(words);
  expect(send.mock.calls[0]![1]).toEqual(history);
  expect(send.mock.calls[0]![2]).toBe(words);
});

test("a plan's text is kept as written, and a long one is read without stalling", () => {
  const taken = (detail: string) =>
    decodePlan(JSON.stringify({ ...payload, branches: [{ ...first, tasks: [{ ...task, detail }] }] })).branches[0]!
      .tasks[0]!.detail;
  const kept =
    "alex@example.com https://x.com/a/status/1234567890123?token=abc localhost 127.0.0.1 task-description-long";
  expect(taken(kept)).toBe(kept);
  const code = "Answers in < 200 ms, version >= 2, `Vec<String>`";
  expect(taken(code)).toBe(code);
  const many = { ...payload, branches: Array.from({ length: 30 }, () => ({ ...first, reason: "Довод. ".repeat(40) })) };
  expect(JSON.stringify(many).length).toBeGreaterThan(8000);
  expect(decodePlan(JSON.stringify(many)).branches).toHaveLength(30);
  // The card shows what will start: nothing of a long task is cut off.
  expect(taken("a".repeat(1 << 20))).toHaveLength(1 << 20);
});

test("operator instructions are sent whole or the request is stopped, never silently shortened", async () => {
  const send = vi.fn(async (_prompt: string) => "Understood.");
  const style = "x".repeat(100_000) + "final";
  const result = await discuss(thread, "Publish", send, style, team, "en");
  expect(result.message).toBe("Understood.");
  expect(send.mock.calls[0]![0]).toContain(style);
  expect((await discuss(thread, "y".repeat(1 << 20), send, style, team, "en")).message).toBe(
    mission.en.longPrompt,
  );
  expect(send).toHaveBeenCalledTimes(1);
});

test("public addresses stay text, and goal discovery guides the model", async () => {
  // Harmless public source URLs pass safely as plain text in chat, the prompt carries no JSON.
  const discoveryTeam: Directory = {
    ...team,
    members: team.members.map((m) =>
      m.id === "mira"
        ? {
            ...m,
            skills: ["goal-discovery", "brief-style"],
            customSkills: [{ id: "brief-style", label: "Brief style", instruction: "Keep replies concise." }],
          }
        : m,
    ),
  };
  const send = vi.fn(async (_prompt: string) => "Понял, учту https://example.com/guide как текст.");
  const chat = await discuss(
    thread,
    "Привет! Наш сайт https://example.com/guide",
    send,
    "",
    discoveryTeam,
    "ru",
  );
  expect(send).toHaveBeenCalledTimes(1);
  expect(chat.message).toContain("https://example.com/guide");
  const prompt = send.mock.calls[0]![0];
  expect(prompt).toContain("Infinite voyage rule");
  expect(prompt).toContain("Keep replies concise.");
  expect(prompt).not.toMatch(/\bjson\b/i);
  expect(prompt).not.toContain("Captain and Mira");
});

test("useMission exposes restore and restoreThread only seeds a fresh main thread within bounds and guards", async () => {
  let captured: ReturnType<typeof useMission> | undefined;
  function Probe() {
    captured = useMission(team);
    return null;
  }
  renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Probe />
    </LocaleProvider>,
  );
  expect(typeof captured?.restore).toBe("function");

  const current = scope(team);
  const switched = scope({
    ...team,
    members: team.members.map((m) => (m.id === "mira" ? { ...m, subscriptionId: "other-account" } : m)),
  });
  const okGuard = {
    serial: 2,
    currentSerial: 2,
    boundIdentity: current,
    currentIdentity: current,
    mounted: true,
    active: false,
    touched: false,
  };
  const inbox: Line[] = [
    { role: "assistant", text: "Добро пожаловать" },
    { role: "user", text: "  Запускаем магазин\r\nс доставкой  " },
    { role: "user", text: "api_key=value" },
    { role: "assistant", text: "Расскажите о каталоге и https://example.com/guide" },
    { role: "assistant", text: "   " },
  ];
  const seeded = restoreThread(thread, inbox, okGuard);
  expect(seeded).toEqual({
    kind: "main",
    // The model's own opening line is kept at the head: it was said, and the thread knows it.
    history: [
      { role: "assistant", text: "Добро пожаловать" },
      { role: "user", text: "Запускаем магазин\nс доставкой" },
      { role: "user", text: "api_key=value" },
      { role: "assistant", text: "Расскажите о каталоге и https://example.com/guide" },
    ],
  });
  // Restored history travels to the model on follow-up chat.
  const send = vi.fn(async (_prompt: string, _history: readonly Line[]) => "Учту бюджет.");
  await discuss(seeded!, "Бюджет небольшой", send, "", team, "ru");
  expect(send.mock.calls[0]![1]).toEqual(seeded!.history);

  // Bounds: newest 12 lines and <= 32 000 chars.
  const many: Line[] = Array.from({ length: 16 }, (_, i) => ({
    role: i % 2 === 0 ? "user" : "assistant",
    text: `line ${i}`,
  }));
  const bounded = restoreThread(thread, many, okGuard);
  expect(bounded?.history).toHaveLength(12);
  expect(bounded?.history?.[0]).toEqual({ role: "user", text: "line 4" });
  // A conversation the model opened and the captain has not answered yet is restored as it was: its own line only.
  expect(restoreThread(thread, [{ role: "assistant", text: "opening line" }], okGuard)?.history).toEqual([
    { role: "assistant", text: "opening line" },
  ]);
  expect(
    restoreThread(
      thread,
      [
        { role: "user", text: "a".repeat(20_000) },
        { role: "assistant", text: "b".repeat(20_000) },
      ],
      okGuard,
    )?.history,
  ).toEqual([{ role: "assistant", text: "b".repeat(20_000) }]);

  // Guards block stale serial, profile switch, unmount, prior conversation or pending work.
  const blockedCases: Array<[Discussion | undefined, typeof okGuard]> = [
    [undefined, okGuard],
    [seeded, okGuard],
    [thread, { ...okGuard, serial: 0, currentSerial: 0 }],
    [thread, { ...okGuard, serial: 1 }],
    [thread, { ...okGuard, serial: 1.5, currentSerial: 1.5 }],
    [thread, { ...okGuard, currentIdentity: switched }],
    [thread, { ...okGuard, mounted: false }],
    [thread, { ...okGuard, active: true }],
    [thread, { ...okGuard, touched: true }],
  ];
  for (const [candidate, guard] of blockedCases) {
    expect(restoreThread(candidate, inbox, guard)).toBeUndefined();
  }
});
