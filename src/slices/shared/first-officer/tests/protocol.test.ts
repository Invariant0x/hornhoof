import { isWatch } from "../ui/web/plan";
import { expect, test, vi } from "vitest";
import type { Directory, ReplySchema } from "@contract";
import { decodePlan, decodeReply } from "../ui/web/decode";
import {
  discuss,
  goalContinuationRule,
  preparePlan,
  MISSION_DIALOGUE,
} from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import type { Discussion, Line } from "../ui/web/plan";
import {
  dialoguePrompt,
  GOAL_CONTINUATION_RULE,
  LIMITS,
  proposalPrompt,
  proposalSchema,
} from "../ui/web/protocol";

test("proposal schema is closed, complete and bounded", () => {
  const main = proposalSchema("main");
  if (main.type !== "object") throw Error("Expected proposal");
  const branches = main.properties.branches;
  if (branches?.type !== "array" || branches.items.type !== "object") throw Error("Expected branches");
  expect(main.additionalProperties).toBe(false);
  expect(main.required).toEqual(["title", "result", "branches", "departments", "now"]);
  // The child grammar is one subgoal and never carries departments.
  expect(Object.keys((proposalSchema("child") as { properties: object }).properties)).toEqual(["title", "result", "branches"]);
  expect(branches.maxItems).toBe(3);
  expect(branches.items.properties.tasks?.type === "array" && branches.items.properties.tasks.maxItems).toBe(2);
  expect(JSON.stringify(proposalSchema("child"))).toContain('"maxItems":1');
  expect(proposalSchema("edit")).toMatchObject({required: ["title","reason"]});
  expect(JSON.stringify(main)).not.toContain("message");
});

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

test("only enabled custom skills reach the chat and proposal, each once, and mission-dialogue alone opens goal discovery", async () => {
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
  await preparePlan({ kind: "main", history: talk }, send, profile, on, "ru");
  // A secret in a switched-off skill neither leaks nor blocks the conversation.
  const prompts = [send.mock.calls[0]![0], send.mock.calls[1]![0]];
  expect(chat.message).toBe("Расскажите подробнее.");
  for (const prompt of prompts) {
    expect(count(prompt, "Answer warmly.")).toBe(1);
    expect(count(prompt, "Keep a calm tone.")).toBe(1);
    expect(prompt).not.toContain("OFF RULE");
    expect(prompt).not.toContain("disabled-and-never-sent");
  }
  expect(send.mock.calls[0]![0]).toContain("Goal discovery is active");

  // Without the stable ID there is no discovery, even if a
  // disabled skill or the profile talks about goal discovery.
  const off = officer({ skills: ["warm"], customSkills: skills });
  await discuss({ kind: "main" }, "Привет", send, "goal discovery please", off, "ru");
  expect(send.mock.calls[2]![0]).not.toContain("Goal discovery is active");
  expect(send.mock.calls[2]![0]).toContain("Answer warmly.");

  // A record that predates the skills list keeps every rule it was given.
  const legacy = officer({ customSkills: [skills[0]!, skills[1]!] });
  await discuss({ kind: "main" }, "Привет", send, "", legacy, "ru");
  const old = send.mock.calls[3]![0];
  expect(old).toContain("Answer warmly.");
  expect(old).toContain("OFF RULE");
});

// Fill every string and array to its schema ceiling with distinct Cyrillic text.
function largest(schema: ReplySchema, next: () => number, key?: string): unknown {
  if (schema.type === "string") {
    if (key === "difficulty") return "10";
    if (key === "lead") return "1";
    const tag = "ж" + String(next());
    return tag + "я".repeat(schema.maxLength - tag.length);
  }
  if (schema.type === "array") {
    // Task numbers of a department: distinct digits, within the six tasks the grammar allows.
    if ((key === "tasks" || key === "now") && schema.items.type === "string") {
      return Array.from({ length: schema.maxItems }, (_, i) => String(i + 1));
    }
    return Array.from({ length: schema.maxItems }, () => largest(schema.items, next));
  }
  return Object.fromEntries(
    Object.entries(schema.properties).map(([k, v]) => [k, largest(v, next, k)]),
  );
}

// Mirror reply_schema.rs bounds: nodes <= 64, depth <= 8, props <= 12, walk <= 4096.
function measureSchema(schema: ReplySchema, depth = 1): { nodes: number; maxDepth: number; maxProps: number; walk: number } {
  if (schema.type === "string") {
    return { nodes: 1, maxDepth: depth, maxProps: 0, walk: schema.maxLength + 2 };
  }
  if (schema.type === "array") {
    const inner = measureSchema(schema.items, depth + 1);
    return {
      nodes: 1 + inner.nodes,
      maxDepth: inner.maxDepth,
      maxProps: inner.maxProps,
      walk: 2 + schema.maxItems * inner.walk + Math.max(0, schema.maxItems - 1),
    };
  }
  const entries = Object.entries(schema.properties);
  let nodes = 1;
  let maxDepth = depth;
  let maxProps = entries.length;
  let walk = 2 + Math.max(0, entries.length - 1);
  for (const [k, v] of entries) {
    const inner = measureSchema(v, depth + 1);
    nodes += inner.nodes;
    maxDepth = Math.max(maxDepth, inner.maxDepth);
    maxProps = Math.max(maxProps, inner.maxProps);
    walk += k.length + 3 + inner.walk;
  }
  return { nodes, maxDepth, maxProps, walk };
}

test("anything the closed grammar admits passes strict decode, and the prompt promises no more than the grammar", () => {
  for (const kind of ["main", "child", "edit"] as const) {
    const schema = proposalSchema(kind);
    const bounds = measureSchema(schema);
    expect(bounds.nodes).toBeLessThanOrEqual(64);
    expect(bounds.maxDepth).toBeLessThanOrEqual(8);
    expect(bounds.maxProps).toBeLessThanOrEqual(12);
    expect(bounds.walk).toBeLessThanOrEqual(4096);

    let n = 0;
    const raw = JSON.stringify(largest(schema, () => ++n));
    expect(raw.length).toBeLessThan(3900);
    const reply = decodeReply(raw, kind);
    expect(reply.kind).toBe(kind === "edit" ? "edit" : "plan");

    const prompt = proposalPrompt({ kind, history: talk }, "", "ru");
    expect(prompt).not.toContain('"message"');
    expect(prompt).not.toMatch(/message is optional|up to (?:140|360|700|500|64|48)\b|Two or three|four only/);
    expect(prompt).toContain(`up to ${LIMITS.title} characters`);
    expect(prompt).toContain(`reason up to ${LIMITS.reason}`);
  }
  // The smallest valid answer: a single branch with one task and no skills.
  const small = { title: "Сайт", result: "Есть план", branches: [{ title: "Тексты", reason: "Нужен перевод", tasks: [{ title: "Собрать тексты", detail: "Список страниц", criteria: "Полный список страниц", difficulty: "5", role: "Редактор", skills: [] }] }] };
  expect(decodeReply(JSON.stringify(small), "main").kind).toBe("plan");
  expect(decodeReply(JSON.stringify(small), "child").kind).toBe("plan");
  expect(proposalPrompt({ kind: "main", history: talk }, "", "ru")).toContain("one is right for a single result");

  // The grammar cannot express these; decode still rejects them.
  const task = small.branches[0]!.tasks[0]!;
  for (const change of [{ detail: "см. https://example.com" }, { title: "Две\nстроки" }, { role: "a@b.co" }, { skills: ["SEO", "seo"] }]) {
    expect(() => decodePlan(JSON.stringify({ ...small, branches: [{ ...small.branches[0], tasks: [{ ...task, ...change }] }] }))).toThrow();
  }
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
  const result = await preparePlan(thread, send, "", team, "ru");
  expect(send).toHaveBeenCalledTimes(1);
  const prompt = send.mock.calls[0]![0];
  expect(prompt).toContain("Exactly one branch");
  expect(prompt).toContain("Перевести главную");
  expect(prompt).toContain("shortened to the limits above");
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
  expect((await preparePlan(thread, bad, "", team, "ru")).message).toBe(mission.ru.invalid);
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
  const res = await preparePlan(thread, send, "", team, "ru");
  expect(send).toHaveBeenCalledTimes(1);
  expect(res.show).toBe(true);
  expect(res.message).toBe("");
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
  const unwrapped = await preparePlan(thread, async () => "Here is the plan:\n" + wrappedObj, "", team, "en");
  expect(unwrapped.show).toBe(true);
  expect(unwrapped.next?.plan?.roles[0]?.role).toBe("UI/UX Designer");
  expect(unwrapped.next?.plan?.roles[0]?.skills).toEqual([]);

  // Broken fenced JSON never leaks raw JSON into chat as plain text.
  const brokenFence = await preparePlan(
    thread,
    async () => 'Вот план:\n```json\n{"title":"Bad","branches":[]}\n```',
    "",
    team,
    "ru",
  );
  expect(brokenFence.next).toBeUndefined();
  expect(brokenFence.message).toBe(mission.ru.invalid);
  expect(brokenFence.issue).toBe("structure");

  // Single-key conversational JSON wrappers preserve genuine model replies in chat and preparePlan.
  const chatWrap = await discuss(thread, "С чего начать?", async () => '{"reply":"С определения целевой аудитории."}', "", team, "ru");
  expect(chatWrap.message).toBe("С определения целевой аудитории.");
  expect(chatWrap.next?.history?.at(-1)).toEqual({ role: "assistant", text: "С определения целевой аудитории." });

  const clarifyWrap = await preparePlan(thread, async () => '{"text":"Какой срок запуска вы планируете?"}', "", team, "ru");
  expect(clarifyWrap.show).toBeFalsy();
  expect(clarifyWrap.message).toBe("Какой срок запуска вы планируете?");
  expect(clarifyWrap.next?.plan).toBeUndefined();
});

test("Captain/First Officer variants map accurately while confused, placeholder roles and internal skill IDs are rejected without fake hires", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const thread: Discussion = { kind: "main", history: talk };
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
    const res = await preparePlan(thread, async () => withTask(capRole), "", team, "en");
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
    const res = await preparePlan(thread, async () => withTask(offRole), "", team, "ru");
    expect(res.show).toBe(true);
    expect(res.next!.plan!.tasks[0]!.ownerIds).toEqual(["mira"]);
    expect(res.next!.plan!.roles.every((r) => r.skills.includes("ops-task-watch"))).toBe(true);
  }

  // Confused mixed roles and generic placeholder roles are rejected with a role-specific localized error and no retry.
  const badRoles = [
    "Captain / First Officer",
    "Captain / Analyst",
    "First Officer & Developer",
    "Капитан и старпом",
    "Старпом / Дизайнер",
    "Analyst (Captain)",
    "Agent",
    "Specialist",
    "Assistant",
    "TBD",
    "Исполнитель",
    "Помощник",
    "Специалист",
    "Agente",
    "Assistente",
    "Role 1",
    "agent_42",
    "agent_alpha",
  ];
  for (const badRole of badRoles) {
    const send = vi.fn(async () => withTask(badRole));
    const res = await preparePlan(thread, send, "", team, "ru");
    expect(send).toHaveBeenCalledTimes(1);
    expect(res.next).toBeUndefined();
    expect(res.issue).toBe("role");
    expect(res.message).toBe(mission.ru.invalidRole);
  }

  // Reserved internal skill IDs cannot be spoofed by the model.
  for (const badSkill of [
    "ops-task-watch",
    "mission-dialogue",
    "goal-discovery",
    "tpl-first-officer-planning",
    "skill_123",
    "a50e8400-e29b-41d4-a716-4466ab44cd00",
  ]) {
    const res = await preparePlan(thread, async () => withTask("Copywriter", [badSkill]), "", team, "pt-BR");
    expect(res.next).toBeUndefined();
    expect(res.issue).toBe("skill");
    expect(res.message).toBe(mission["pt-BR"].invalidSkill);
  }

  // Neutral repair hint guides the next manual Prepare Plan without leaking raw text.
  const retryPrompt = proposalPrompt({ ...thread, repair: "role" }, "", "ru");
  expect(retryPrompt).toContain("Correction from the previous failed proposal");
  expect(retryPrompt).toContain("specific specialist role title");
});

test("project and catalog skill blocks are offered neutrally by label, transferred to approved roles, and privileged/arbitrary IDs never add rights", async () => {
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
  const thread: Discussion = { kind: "main", history: talk };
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

  const res = await preparePlan(thread, send, "", team, "en", library);
  const sentPrompt = send.mock.calls[0]![0];
  expect(sentPrompt).toContain("Page layout");
  expect(sentPrompt).toContain("Localization");
  expect(sentPrompt).toContain("Release checklist");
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
    const blocked = await preparePlan(
      thread,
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
    expect(blocked.next).toBeUndefined();
    expect(blocked.issue).toBe("skill");
    expect(blocked.message).toBe(mission.en.invalidSkill);
  }
});

test("difficulty validates strictly, prompts link skills to content/criteria/difficulty, and infinite voyage rule follows mission-dialogue", async () => {
  const team = officer({ skills: [MISSION_DIALOGUE] });
  const thread: Discussion = { kind: "main", history: talk };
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

  // Rejects missing or invalid difficulty with localized message, repair note, and no retry.
  for (const bad of [0, 11, 3.5, "0", "11", "05", "high", null]) {
    const send = vi.fn(async () => makeRaw(bad));
    const res = await preparePlan(thread, send, "", team, "ru");
    expect(send).toHaveBeenCalledTimes(1);
    expect(res.next).toBeUndefined();
    expect(res.issue).toBe("difficulty");
    expect(res.message).toBe(mission.ru.invalidDifficulty);
  }
  const missingSend = vi.fn(async () => makeRaw(undefined, false));
  const missingRes = await preparePlan(thread, missingSend, "", team, "en");
  expect(missingSend).toHaveBeenCalledTimes(1);
  expect(missingRes.next).toBeUndefined();
  expect(missingRes.issue).toBe("structure");

  const repairPrompt = proposalPrompt({ ...thread, repair: "difficulty" }, "", "en");
  expect(repairPrompt).toContain('integer from "1" to "10"');

  // Skill prompt ties library selection to content, criteria, and difficulty 1-10.
  const skillPrompt = proposalPrompt(thread, "", "en", [
    { id: "tech-write", label: "Technical writing", source: "catalog" },
  ]);
  expect(skillPrompt).toContain("task content, readiness criterion, and difficulty 1-10");
  expect(skillPrompt).toContain("never pick a skill from the difficulty number alone");

  // Infinite voyage continuation rule is gated strictly by mission-dialogue.
  expect(goalContinuationRule(team)).toBe(GOAL_CONTINUATION_RULE);
  expect(dialoguePrompt(thread, "We achieved the goal", "", "en", true)).toContain(GOAL_CONTINUATION_RULE);
  const off = officer({ skills: [] });
  expect(goalContinuationRule(off)).toBe("");
  expect(dialoguePrompt(thread, "We achieved the goal", "", "en", false)).not.toContain(GOAL_CONTINUATION_RULE);
});
