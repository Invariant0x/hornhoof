import { isWatch } from "../ui/web/plan";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { decodePlan, decodeReply } from "../ui/web/decode";
import {
  discuss,
  goalContinuationRule,
  MISSION_DIALOGUE,
} from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import { type Discussion, type Line } from "../ui/web/plan";
import {
  dialoguePrompt,
  GOAL_CONTINUATION_RULE,
  LIMITS,
  openingPrompt,
} from "../ui/web/protocol";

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

test("only enabled custom skills reach the chat and a subgoal turn, each once, and mission-dialogue alone opens goal discovery", async () => {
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
  await discuss({ kind: "child", history: talk }, "Дальше", send, profile, on, "ru");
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

// A reply filled to the ceilings the model is told, with distinct Cyrillic text.
const fill = (max: number, tag: number) => "ж" + tag + "я".repeat(max - 1 - String(tag).length);
function largest(branches: number) {
  const L = LIMITS;
  let n = 0;
  return {
    title: fill(L.title, ++n),
    result: fill(L.result, ++n),
    branches: Array.from({ length: branches }, () => ({
      title: fill(L.title, ++n),
      reason: fill(L.reason, ++n),
      tasks: [{ title: fill(L.taskTitle, ++n), detail: fill(L.detail, ++n), criteria: fill(L.criteria, ++n), difficulty: "10", role: fill(L.role, ++n), skills: [fill(L.skill, ++n), fill(L.skill, ++n)], area: "software" }],
    })),
  };
}

test("a reply at every told ceiling passes strict decode, and the subgoal and edit prompts tell those ceilings", () => {
  expect(decodeReply(JSON.stringify(largest(LIMITS.branches)), "main").kind).toBe("plan");
  expect(decodeReply(JSON.stringify(largest(1)), "child").kind).toBe("plan");
  expect(decodeReply(JSON.stringify({ title: fill(LIMITS.title, 1), reason: fill(LIMITS.reason, 2) }), "edit").kind).toBe("edit");
  for (const kind of ["child", "edit"] as const) {
    const prompt = dialoguePrompt({ kind, history: talk }, "Дальше", "", "ru");
    expect(prompt).not.toContain('"message"');
    expect(prompt).toContain(`Title up to ${LIMITS.title} characters`);
    expect(prompt).toContain(`reason ${kind === "edit" ? "up to " : ""}${LIMITS.reason}`);
  }
  // The smallest valid answer: a single branch with one task and no skills.
  const small = { title: "Сайт", result: "Есть план", branches: [{ title: "Тексты", reason: "Нужен перевод", tasks: [{ title: "Собрать тексты", detail: "Список страниц", criteria: "Полный список страниц", difficulty: "5", role: "Редактор", skills: [] }] }] };
  expect(decodeReply(JSON.stringify(small), "main").kind).toBe("plan");
  expect(decodeReply(JSON.stringify(small), "child").kind).toBe("plan");

  // What cannot stand in a field is made to fit, whatever the model was told.
  const task = small.branches[0]!.tasks[0]!;
  const title = decodePlan(JSON.stringify({ ...small, branches: [{ ...small.branches[0], tasks: [{ ...task, title: "Две\nстроки" }] }] }));
  expect(title.branches[0]!.tasks[0]!.title).toBe("Две строки");
});

test("the goal thread's prompt carries no plan shape; a subgoal and an edit carry their own", () => {
  const prompt = (kind: Discussion["kind"]) => dialoguePrompt({ kind, history: talk }, "Дальше", "", "en", true);
  expect(prompt("main")).not.toContain("JSON shape");
  expect(prompt("main")).not.toContain("asks for the proposal");
  expect(prompt("main")).not.toMatch(/\bjson\b/i);
  for (const kind of ["child", "edit"] as const) {
    expect(prompt(kind)).toContain("JSON shape");
    expect(prompt(kind)).toContain("asks for the proposal");
  }
  expect(openingPrompt("", "en")).toContain("one short question about the goal");
  expect(openingPrompt("", "en")).not.toContain("JSON shape");
});

test("a Russian one-subgoal revision keeps the draft, maps the translated officer role and is sent once without retry or apply", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const draft = decodePlan(JSON.stringify({
    title: "Раздел английской версии",
    result: "Готов английский раздел",
    branches: [{ title: "Перевод", reason: "Нужны тексты", tasks: [{ title: "Перевести главную", detail: "Черновик перевода", difficulty: 5, role: "Переводчик", skills: [] }] }],
  }));
  const thread: Discussion = { kind: "child", parent: "Двуязычный сайт", history: talk, draft };
  const answer = JSON.stringify({
    title: "Раздел английской версии",
    result: "Готов английский раздел",
    branches: [{ title: "Перевод", reason: "Согласовать тексты", tasks: [
      { title: "Согласовать глоссарий", detail: "Свести термины", difficulty: "4", role: "Первый помощник", skills: ["Координация"] },
      { title: "Перевести главную", detail: "Черновик перевода", difficulty: "6", role: "Капитан", skills: [] },
    ] }],
  });
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => answer);
  const result = await discuss(thread, "Да", send, "", team, "ru");
  expect(send).toHaveBeenCalledTimes(1);
  const prompt = send.mock.calls[0]![0];
  expect(prompt).toContain("Exactly one branch");
  expect(prompt).toContain("Its branches: Перевод");
  expect(result.show).toBe(true);
  const plan = result.next!.plan!;
  expect(plan.roles.filter((r) => !isWatch(r))).toEqual([]);
  expect(plan.tasks.map((t) => t.ownerIds)).toEqual([["mira"], ["captain"]]);
  expect(plan.tasks.every((t) => t.status === "pending")).toBe(true);
  expect(thread.plan).toBeUndefined();

  // A valid second branch is still refused for one subgoal, once, with no retry.
  const extra = { title: "Ещё", reason: "Лишнее", tasks: [{ title: "Другая задача", detail: "Нет", difficulty: 3, role: "Редактор", skills: [] }] };
  const twice = JSON.parse(answer) as { branches: unknown[] };
  expect(() => decodePlan(JSON.stringify({ ...twice, branches: [...twice.branches, extra] }))).not.toThrow();
  const bad = vi.fn(async () => JSON.stringify({ ...twice, branches: [...twice.branches, extra] }));
  expect((await discuss(thread, "Да", bad, "", team, "ru")).message).toBe(mission.ru.invalid);
  expect(bad).toHaveBeenCalledTimes(1);
});

test("small-model format quirks recover cleanly without leaking raw JSON, losing replies or retrying", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const thread: Discussion = { kind: "main", history: talk };
  const validBody = `{
    "title": "Запуск подкаста",
    "result": "Опубликован первый выпуск",
    "branches": [
      {
        "title": "Подготовка выпуска",
        "reason": "Определить формат и записать пилот",
        "tasks": [
          {
            "title": "Написать сценарий пилота",
            "detail": "Составить структуру на 20 минут",
            "criteria": "Готова структура с таймингом",
            "difficulty": "6",
            "role": "Сценарист",
            "skills": "Редактура",
          },
          {
            "title": "Согласовать выпуск",
            "detail": "Проверить итоговый монтаж",
            "difficulty": 4,
            "role": "Капитан (вы)",
          },
        ],
      },
    ],
  }`;

  // Fenced JSON wrapped in short polite prose + trailing commas + string/omitted skills.
  const fencedWithProse = "Вот предварительный план:\n```json\n" + validBody + "\n```\nЕсли нужно, поправим.";
  const send = vi.fn(async () => fencedWithProse);
  const child: Discussion = { kind: "child", parent: "Подкаст", history: talk };
  const res = await discuss(child, "Да", send, "", team, "ru");
  expect(send).toHaveBeenCalledTimes(1);
  expect(res.show).toBe(true);
  expect(res.message).toBe("Запуск подкаста");
  expect(res.next?.plan?.tasks[0]?.ownerIds).toHaveLength(1);
  expect(res.next?.plan?.tasks[1]?.ownerIds).toEqual(["captain"]);
  expect(res.next?.plan?.roles[0]?.role).toBe("Сценарист");
  expect(res.next?.plan?.roles[0]?.skills).toEqual(["Редактура"]);

  // Wrapper object {"proposal": ...} with short intro without fences also recovers cleanly.
  const wrappedObj = JSON.stringify({
    proposal: {
      title: "Neighborhood library",
      result: "First 50 books catalogued",
      branches: [
        {
          title: "Catalogue",
          reason: "Track inventory",
          tasks: [{ title: "Set up spreadsheet", detail: "Add title and author columns", difficulty: 5, role: "UI/UX Designer", skills: null }],
        },
      ],
    },
  });
  const unwrapped = await discuss(child, "Go", async () => "Here is the plan:\n" + wrappedObj, "", team, "en");
  expect(unwrapped.show).toBe(true);
  expect(unwrapped.next?.plan?.roles[0]?.role).toBe("UI/UX Designer");
  expect(unwrapped.next?.plan?.roles[0]?.skills).toEqual([]);

  // Broken fenced JSON never leaks raw JSON into chat as plain text.
  const broken = 'Вот план:\n```json\n{"title":"Bad","branches":[]}\n```';
  const brokenFence = await discuss(child, "Да", async () => broken, "", team, "ru");
  expect(brokenFence.next).toBeUndefined();
  expect(brokenFence.message).toBe(mission.ru.invalid);
  expect(() => decodeReply(broken, "child")).toThrow(expect.objectContaining({ issue: "structure" }));

  // Single-key conversational JSON wrappers preserve genuine model replies on the goal thread and a subgoal.
  const chatWrap = await discuss(thread, "С чего начать?", async () => '{"reply":"С определения целевой аудитории."}', "", team, "ru");
  expect(chatWrap.message).toBe("С определения целевой аудитории.");
  expect(chatWrap.next?.history?.at(-1)).toEqual({ role: "assistant", text: "С определения целевой аудитории." });

  const clarifyWrap = await discuss(child, "Что дальше?", async () => '{"text":"Какой срок запуска вы планируете?"}', "", team, "ru");
  expect(clarifyWrap.show).toBeFalsy();
  expect(clarifyWrap.message).toBe("Какой срок запуска вы планируете?");
  expect(clarifyWrap.next?.plan).toBeUndefined();
});

test("Captain/First Officer variants map accurately while confused, placeholder roles and internal skill IDs are rejected without fake hires", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const thread: Discussion = { kind: "child", parent: "Launch", history: talk };
  const withTask = (role: string, skills: string[] = []) =>
    JSON.stringify({
      title: "Launch project",
      result: "Delivered milestone",
      branches: [
        {
          title: "Core",
          reason: "Execute first step",
          tasks: [{ title: "Prepare brief", detail: "Outline key scope", difficulty: 5, role, skills }],
        },
      ],
    });

  // Multilingual Captain & First Officer aliases never spawn duplicate hires.
  for (const capRole of ["Capitao", "Captain (you)", "Captain / Owner", "Владелец проекта", "Капитан команды", "Capitão (você)"]) {
    const res = await discuss(thread, "Go", async () => withTask(capRole), "", team, "en");
    expect(res.show).toBe(true);
    expect(res.next!.plan!.tasks[0]!.ownerIds).toEqual(["captain"]);
    expect(res.next!.plan!.roles.every((r) => r.skills.includes("ops-task-watch"))).toBe(true);
  }
  for (const offRole of [
    "First-Officer",
    "1st Officer",
    "Старший помощник",
    "Координатор команды",
    "Старпом (Нова)",
    "Imediata",
    "First Officer / Coordinator",
  ]) {
    const res = await discuss(thread, "Да", async () => withTask(offRole), "", team, "ru");
    expect(res.show).toBe(true);
    expect(res.next!.plan!.tasks[0]!.ownerIds).toEqual(["mira"]);
    expect(res.next!.plan!.roles.every((r) => r.skills.includes("ops-task-watch"))).toBe(true);
  }

  // A role the words do not place is taken as it is; a reserved internal skill is left out.
  for (const role of ["Captain / Analyst", "Specialist", "Assistant"]) {
    const res = await discuss(thread, "Да", async () => withTask(role), "", team, "ru");
    expect(res.next!.plan!.roles.map((r) => r.role)).toContain(role);
  }
  for (const reserved of ["ops-task-watch", "mission-dialogue", "tpl-first-officer-planning", "skill_123"]) {
    const res = await discuss(thread, "Sim", async () => withTask("Copywriter", [reserved]), "", team, "pt-BR");
    expect(res.next!.plan!.roles.find((r) => r.role === "Copywriter")!.skills).toEqual([]);
  }
});

test("library skill labels are transferred to approved roles, internal IDs never reach the prompt, and privileged/arbitrary IDs never add rights", async () => {
  const team = officer({
    skills: [MISSION_DIALOGUE, "custom-editorial"],
    customSkills: [
      { id: "custom-editorial", label: "Editorial checklist", instruction: "Verify citations and tone." },
      { id: "custom-secret", label: "Leaky", instruction: "api_key=never-expose" },
    ],
  });
  const snapshot = structuredClone(team);
  const library = [
    { id: "eng-markup-layout", label: "Page layout", source: "catalog" as const },
    { id: "ops-localization", label: "Localization", source: "catalog" as const },
    { id: "ops-task-watch", label: "Safety watch", source: "catalog" as const },
    { id: "ops-schedule", label: "Work schedule", source: "catalog" as const },
    { id: "sk-project-qa", label: "Release checklist", source: "project" as const },
  ];
  const thread: Discussion = { kind: "child", parent: "Handbook", history: talk };
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) =>
    JSON.stringify({
      title: "Bilingual handbook",
      result: "Published handbook in two languages",
      branches: [
        {
          title: "Editing",
          reason: "Prepare bilingual chapters",
          tasks: [
            {
              title: "Review chapter layout",
              detail: "Check formatting and translation",
              criteria: "Both languages match layout",
              difficulty: "7",
              role: "Technical Editor",
              skills: ["localization", "Editorial checklist"],
            },
          ],
        },
      ],
    }),
  );

  const res = await discuss(thread, "Go", send, "", team, "en", library);
  const sentPrompt = send.mock.calls[0]![0];
  expect(sentPrompt).toContain("Editorial checklist");
  // Raw IDs, restricted custom skills and privileged rights never enter the prompt.
  expect(sentPrompt).not.toContain("eng-markup-layout");
  expect(sentPrompt).not.toContain("custom-editorial");
  expect(sentPrompt).not.toContain("sk-project-qa");
  expect(sentPrompt).not.toContain("Safety watch");
  expect(sentPrompt).not.toContain("Work schedule");
  expect(sentPrompt).not.toContain("never-expose");

  expect(res.show).toBe(true);
  const editor = res.next!.plan!.roles.find((r) => r.role === "Technical Editor")!;
  expect(editor.skills).toEqual(["Localization", "Editorial checklist"]);
  // Original humans, existing agents and subscriptions remain untouched.
  expect(team).toEqual(snapshot);

  // Privileged skill labels and arbitrary internal IDs are blocked from granting rights.
  for (const forbidden of [
    "Safety watch",
    "Дежурный контроль",
    "Work schedule",
    "Расписание работы",
    "Team meetings",
    "custom-injected",
    "sk-qa-1",
    "sig-task-blocked",
    "eng-programming",
  ]) {
    const blocked = await discuss(
      thread,
      "Go",
      async () =>
        JSON.stringify({
          title: "Project",
          result: "Done",
          branches: [
            {
              title: "Step",
              reason: "Why",
              tasks: [{ title: "Do work", detail: "Details", difficulty: 5, role: "Designer", skills: [forbidden] }],
            },
          ],
        }),
      "",
      team,
      "en",
      library,
    );
    expect(blocked.next!.plan!.roles.find((r) => r.role === "Designer")!.skills).toEqual([]);
  }
});

test("difficulty outside 1 to 10 is left out, and the infinite voyage rule follows mission-dialogue", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const thread: Discussion = { kind: "child", parent: "Guide", history: talk };
  const makeRaw = (diff: unknown, includeDiff = true) =>
    JSON.stringify({
      title: "Launch guide",
      result: "Published guide",
      branches: [
        {
          title: "Drafting",
          reason: "Prepare docs",
          tasks: [
            {
              title: "Write guide",
              detail: "Cover setup",
              criteria: "Verified checklist",
              ...(includeDiff ? { difficulty: diff } : {}),
              role: "Technical Writer",
              skills: [],
            },
          ],
        },
      ],
    });

  // Accepts integer 1..=10 and canonical strings "1".."10".
  for (const ok of [1, 5, 10, "1", "7", "10"]) {
    const parsed = decodePlan(makeRaw(ok));
    expect(parsed.branches[0]!.tasks[0]!.difficulty).toBe(Number(ok));
    expect(parsed.branches[0]!.tasks[0]!.criteria).toBe("Verified checklist");
  }

  // Anything else is no difficulty at all, not a refused plan.
  for (const odd of [0, 11, 3.5, "11", "high", null, undefined]) {
    expect(decodePlan(makeRaw(odd, odd !== undefined)).branches[0]!.tasks[0]).not.toHaveProperty("difficulty");
  }

  // Infinite voyage continuation rule is gated strictly by mission-dialogue.
  expect(goalContinuationRule(team)).toBe(GOAL_CONTINUATION_RULE);
  expect(dialoguePrompt(thread, "We achieved the goal", "", "en", true)).toContain(GOAL_CONTINUATION_RULE);
  const off = officer({ skills: [] });
  expect(goalContinuationRule(off)).toBe("");
  expect(dialoguePrompt(thread, "We achieved the goal", "", "en", false)).not.toContain(GOAL_CONTINUATION_RULE);
});
