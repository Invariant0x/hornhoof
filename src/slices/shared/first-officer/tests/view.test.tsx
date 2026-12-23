import { DUTIES } from "../../crew/ui/web";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { decodeChat, decodePlan, decodeReply, restricted } from "../ui/web/decode";
import {
  delivered,
  discuss,
  instructions,
  preparePlan,
  proposalInstructions,
  readyToPrepare,
  restoreThread,
  scope,
  useMission,
} from "../ui/web/mission";
import { mission } from "../ui/web/missionCopy";
import {
  collectSkillLibrary,
  proposal,
  selectedPlan,
  initialChoices,
  available,
  isWatch,
  WATCH,
  type Discussion,
  type Line,
} from "../ui/web/plan";
import { isReservedSkillId } from "../ui/web/roles";
import { Review } from "../ui/web/Review";
import { launchOf } from "./launchOf";
// The list of `Select` exists only while it is open: a native one shows in static markup what is offered.
vi.mock("#controls", async (original) => ({
  ...(await original<typeof import("#controls")>()),
  Select: (p: import("#controls").SelectProps) => (
    <select aria-label={p["aria-label"]} aria-invalid={p["aria-invalid"]} disabled={p.disabled} defaultValue={p.value}>
      {p.options.map((o) => <option key={o.value} value={o.value} disabled={o.disabled}>{o.label}</option>)}
    </select>
  ),
}));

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
const make = () => proposal(decodePlan(json), team);

test("the real response is plain JSON or a single JSON fence, never executable metadata", () => {
  expect(decodePlan("\x60\x60\x60json\n" + json + "\n\x60\x60\x60")).toEqual(decodePlan(json));
  for (const change of [
    { status: "done" },
    { ownerIds: ["captain"] },
    { action: { id: "click" } },
    { profile: "other" },
    { id: "x" },
    { detail: "<a>Click</a>" },
    { detail: "https://internal.invalid/x" },
    { detail: "unsafe\u0001input" },
    { role: "Fake\u202ename" },
    { skills: ["One", " one "] },
    { title: "a".repeat(141) },
  ]) {
    expect(() =>
      decodePlan(JSON.stringify({ ...payload, branches: [{ ...first, tasks: [{ ...task, ...change }] }] })),
    ).toThrow();
  }
  for (const bad of [
    "",
    "The plan:\n" + json,
    '{"branches":[]}',
    JSON.stringify({ ...payload, branches: [first, first] }),
    JSON.stringify({ ...payload, branches: [first, { ...second, tasks: [task] }] }),
    json + " invalid",
    " ".repeat(8001),
  ]) {
    expect(() => decodePlan(bad)).toThrow();
  }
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
  expect(firstPrompt).toContain("Use plain text, no structured data");
  expect(firstPrompt).not.toMatch(/\bjson\b/i);
  expect(firstPrompt).not.toContain("branches");
  expect(firstPrompt).not.toContain("Write user-facing text in English");
  expect(send.mock.calls[0]![1]).toEqual([]);
  expect(send.mock.calls[0]![2]).toBe("привет, по русски давай говорить");
  expect(initial.message).toBe("Привет! Конечно, говорим по-русски.");
  expect(initial.show).toBeFalsy();
  expect(initial.next?.plan).toBeUndefined();
  expect(initial.next?.draft).toBeUndefined();
  expect(initial.next).not.toHaveProperty("goal");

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
  expect(wrapped.show).toBeFalsy();
  expect(wrapped.next?.plan).toBeUndefined();
  expect(wrapped.message).toBe("Конечно, говорим по-русски.");

  // Analysis tokens and wrappers without a safe message are never leaked; unsolicited plan JSON cannot open Review.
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
  expect(unsolicited.show).toBeFalsy();
  expect(unsolicited.next).toBeUndefined();
});

test("proposals are explicitly prepared after chat, clarify in text when needed, and omit directory secrets", async () => {
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => "Понял, запускаем сайт.");
  const style = "Identity: Nova. Prefer short labels.";
  const chat = await discuss(thread, "Launch the site", send, style, team, "en");
  expect(send).toHaveBeenCalledTimes(1);
  expect(chat.next?.plan).toBeUndefined();
  expect(chat.show).toBeFalsy();

  // Explicit prepare can return a single plain-text clarification without opening Review.
  send.mockResolvedValueOnce("Who is the target audience?");
  const clarification = await preparePlan(chat.next!, send, style, team, "en");
  expect(send).toHaveBeenCalledTimes(2);
  expect(send.mock.calls[1]![1]).toEqual(chat.next!.history);
  expect(send.mock.calls[1]![2]).toBe(mission.en.prepare);
  expect(clarification.message).toBe("Who is the target audience?");
  expect(clarification.show).toBeFalsy();
  expect(clarification.next?.plan).toBeUndefined();

  // Explicit prepare with a complete validated proposal opens Review and returns an empty string on plan success.
  send.mockResolvedValueOnce(JSON.stringify({ ...payload, message: "Here is the draft." }));
  const proposed = await preparePlan(clarification.next!, send, style, team, "en");
  expect(send).toHaveBeenCalledTimes(3);
  expect(proposed.show).toBe(true);
  expect(proposed.message).toBe("");
  expect(proposed.next!.plan).toMatchObject({ title: payload.title, result: payload.result });

  // Returning to chat after a proposal stays plain text and keeps the existing plan intact.
  send.mockResolvedValueOnce("What would you like to change?");
  const conversation = await discuss(proposed.next!, "How does this work?", send, "", team, "en");
  expect(send.mock.calls[3]![0]).not.toMatch(/\bjson\b/i);
  expect(conversation.next?.plan).toBe(proposed.next!.plan);
  expect(conversation.show).toBeFalsy();

  // Revising an existing draft via explicit prepare sends previousProposal JSON and omits private directory data.
  send.mockResolvedValueOnce(JSON.stringify({ ...payload, message: "Here is my revised proposal." }));
  const preparedRevision = await preparePlan(conversation.next!, send, style, team, "en");
  const preparePromptText = send.mock.calls[4]![0];
  expect(preparePromptText).toContain("Receive one enquiry");
  expect(preparePromptText).toContain(style);
  expect(preparePromptText).not.toMatch(
    /Private nickname|Sensitive person|Existing agent|account-id|private-id|Workstation/,
  );
  expect(preparePromptText).not.toContain(proposed.next!.plan!.tasks[0]!.id);
  expect(preparedRevision.show).toBe(true);
  expect(preparedRevision.message).toBe("");
  expect(preparedRevision.next?.plan?.subgoals).toHaveLength(2);

  // When a structured draft already exists, a valid revised envelope in chat updates it, while invalid JSON is rejected.
  send.mockResolvedValueOnce(JSON.stringify({ ...payload, message: "Updated with accessibility." }));
  const changed = await discuss(
    conversation.next!,
    "Include accessibility",
    send,
    style,
    team,
    "en",
  );
  expect(changed.show).toBe(true);
  expect(changed.message).toBe("Updated with accessibility.");
  expect(changed.next?.plan?.subgoals).toHaveLength(2);

  const invalid = await discuss(
    changed.next!,
    "One more revision",
    async () => '{"branches":[]}',
    "",
    team,
    "en",
  );
  expect(invalid.message).toBe(mission.en.invalid);
  expect(invalid.next).toBeUndefined();
  expect(() => decodeReply(JSON.stringify({ ...payload, subscriptionId: "secret" }), "main")).toThrow();
});

test("useMission keeps host compatibility, localizes prepare, and requires a successful turn with matching identity", () => {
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
    expect(captured!.text.prepare).toBe(mission[language].prepare);
    expect(captured!.preparing).toBe(false);
    expect(captured!.canPrepare).toBe(false);
    expect(typeof captured!.prepare).toBe("function");
    expect(typeof captured!.reply).toBe("function");
    expect(captured!.reviewProps).toHaveProperty("onChoices");
  }

  const current = scope(team);
  const switched = scope({
    ...team,
    members: team.members.map((m) => (m.id === "mira" ? { ...m, subscriptionId: "other-account" } : m)),
  });
  expect(readyToPrepare(undefined, current, current)).toBe(false);
  expect(readyToPrepare(thread, current, current)).toBe(false);
  const afterTurn: Discussion = {
    ...thread,
    history: [
      { role: "user", text: "Привет" },
      { role: "assistant", text: "Привет! Чем помочь?" },
    ],
  };
  expect(readyToPrepare(afterTurn, current, current)).toBe(true);
  expect(readyToPrepare(afterTurn, current, switched)).toBe(false);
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
  const failedPrepare = await preparePlan(current, send, "", team, "en");
  expect(failedPrepare).toEqual({ message: mission.en.limit });
  expect(send).toHaveBeenCalledTimes(2);
});

test("a failed turn rejects with a localized reason, mutates nothing and is never retried", async () => {
  const open: Discussion = {
    kind: "main",
    history: [
      { role: "user", text: "Hi" },
      { role: "assistant", text: "Hello" },
    ],
    draft: decodePlan(json),
  };
  const snapshot = structuredClone(open);
  const send = vi.fn(async () => {
    throw { status: 401 };
  });
  const denied = await discuss(open, "Ask", send, "", team, "pt-BR");
  expect(send).toHaveBeenCalledTimes(1);
  expect(denied.next).toBeUndefined();
  expect(() => delivered(denied)).toThrow(mission["pt-BR"].access);
  const garbled = await preparePlan(open, async () => '{"branches":[]}', "", team, "ru");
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
  await expect(hook.prepare(guarded)).rejects.toThrow(mission.en.busy);
  hook.start();
  await expect(hook.reply("Hi", guarded)).rejects.toThrow(mission.en.cancelled);
  await expect(hook.prepare(guarded)).rejects.toThrow(mission.en.cancelled);
  expect(guarded).not.toHaveBeenCalled();
});

test("sensitive data is stopped in any context before a model call", async () => {
  const send = vi.fn(async () => json);
  for (const snippet of [
    "api_key=123",
    "пароль: secret",
    "Bearer token",
    "senha=hidden",
    "alex@example.com",
    "https://server.internal/",
    "127.0.0.1",
    "sk-0123456789xyz",
  ]) {
    expect(restricted(snippet)).toBe(true);
    expect(instructions({ ...thread, parent: snippet }, "ru", "Done", "")).toBeUndefined();
    expect(proposalInstructions({ ...thread, parent: snippet }, "ru", "")).toBeUndefined();
    expect((await discuss(thread, "Done", send, snippet, team, "ru")).message).toBe(mission.ru.private);
    expect((await discuss(thread, snippet, send, "", team, "ru")).message).toBe(mission.ru.private);
    expect((await preparePlan(thread, send, snippet, team, "ru")).message).toBe(mission.ru.private);
  }
  expect(send).not.toHaveBeenCalled();
});

test("a subgoal is always discussed before an explicit one-branch proposal", async () => {
  const send = vi.fn(async (_prompt: string) => "Что хотите поменять?");
  const child: Discussion = { kind: "child", parent: "Parent project" };
  const question = await discuss(child, "Что?", send, "", team, "en");
  expect(send.mock.calls[0]![0]).toContain("Parent project");
  expect(question.next?.plan).toBeUndefined();
  const wrong = await preparePlan(question.next!, async () => json, "", team, "en");
  expect(wrong.message).toBe(mission.en.invalid);
  const branch = await preparePlan(
    question.next!,
    async () => JSON.stringify({ ...payload, branches: [second] }),
    "",
    team,
    "en",
  );
  expect(branch.show).toBe(true);
  expect(branch.message).toBe("");
  expect(branch.next?.plan?.subgoals).toMatchObject([{ title: second.title, reason: second.reason }]);
  expect(branch.next?.plan?.tasks.every((t) => t.goalId === branch.next!.plan!.subgoals![0]!.id)).toBe(true);
});

test("editing retains the original subgoal ID and even '=' is an ordinary user message", async () => {
  const send = vi.fn(async (_prompt: string) => "Какое изменение требуется?");
  const selected = { id: "sensitive-sub-id", title: "Old", reason: "Keep me" };
  const edit: Discussion = { kind: "edit", parent: "Main", selected };
  const step = await discuss(edit, "=", send, "", team, "ru");
  expect(send).toHaveBeenCalledTimes(1);
  expect(send.mock.calls[0]![0]).not.toContain(selected.id);
  expect(step.next?.plan).toBeUndefined();
  const malicious = await preparePlan(
    step.next!,
    async () => JSON.stringify({ title: "Other", reason: "New", id: "another" }),
    "",
    team,
    "en",
  );
  expect(malicious.message).toBe(mission.en.invalid);
  const next = await preparePlan(
    step.next!,
    async () => JSON.stringify({ title: "Precise name", reason: "Keep me" }),
    "",
    team,
    "ru",
  );
  expect(next.show).toBe(true);
  expect(next.message).toBe("");
  const update = selectedPlan(next.next!.plan!, new Set(), new Set());
  expect(update.subgoals).toEqual([{ ...selected, title: "Precise name" }]);
  expect(update.roles).toEqual([]);
  expect(update.tasks).toEqual([]);
  expect(launchOf(update, team)).toBeUndefined();
});

test("each new role uses an explicit available subscription and the first launch follows a reassignment", () => {
  const alternate = { ...team.subscriptions[0]!, id: "secondary", name: "Second", profileId: "p2" };
  const directory = {
    ...team,
    subscriptions: [alternate, ...team.subscriptions, { ...alternate, id: "disabled", enabled: false }],
  };
  expect(available(directory).map((a) => a.id)).toEqual(["secondary", "account-id"]);
  const draft = proposal(decodePlan(json), directory);
  const settings = initialChoices(draft);
  expect(draft.roles[0]!.subscriptionId).toBe("account-id");
  const original = launchOf(draft, directory)!;
  expect(original.accountId).toBe("account-id");
  settings.accounts.set(draft.roles[0]!.id, alternate.id);
  const approved = selectedPlan(draft, settings.tasks, settings.staff, settings.accounts);
  expect(approved.roles[0]!.subscriptionId).toBe(alternate.id);
  expect(launchOf(approved, directory)?.accountId).toBe(alternate.id);
  expect(launchOf(approved, team)).toBeUndefined();
  const revised = make();
  const kept = initialChoices(revised, draft, settings);
  expect(kept.accounts.get(revised.roles[0]!.id)).toBe(alternate.id);
  const html = renderToStaticMarkup(
    <Review plan={draft} team={directory} choices={settings} onBack={() => {}} onAccept={async () => {}} />,
  );
  expect(html).toContain('aria-label="Subscription · Researcher"');
  expect(html).toContain('value="secondary" selected=""');
  expect(html).not.toContain('value="disabled"');
  expect(html).not.toContain("private-id");
});
test("only the first eligible assignment can be offered for execution", () => {
  const plan = make();
  const state = initialChoices(plan);
  expect(plan.roles).toHaveLength(2);
  expect(plan.roles[0]?.skills).toEqual(["User research", "Comparison"]);
  expect(plan.roles[1]?.skills).toEqual([WATCH]);
  expect(plan.tasks.some((t) => t.ownerIds.includes(plan.roles[1]!.id))).toBe(false);
  const selected = selectedPlan(plan, state.tasks, state.staff);
  expect(selected.tasks.every((t) => t.status === "pending")).toBe(true);
  expect(launchOf(selected, team)?.launch).toEqual({
    taskId: plan.tasks[0]!.id,
    agentId: plan.roles[0]!.id,
  });
  expect(launchOf(selected, { ...team, machines: [] })).toBeUndefined();
  const owner = selectedPlan(plan, new Set([plan.tasks.at(-1)!.id]), state.staff);
  expect(launchOf(owner, team)).toBeUndefined();
  state.staff.clear();
  state.tasks.delete(plan.tasks[0]!.id);
  const fallback = selectedPlan(plan, state.tasks, state.staff);
  expect(launchOf(fallback, team)?.launch.agentId).toBe("mira");
  expect(fallback.tasks[1]!.ownerIds).toEqual(["web"]);
  const updated = make();
  const revised = initialChoices(updated, plan, state);
  expect(revised.tasks.has(updated.tasks[0]!.id)).toBe(false);
  expect(revised.staff.size).toBe(0);
});

test("the approval is localized and restored choices survive reopening without running anything", () => {
  const plan = make();
  const choices = initialChoices(plan);
  choices.tasks.delete(plan.tasks[1]!.id);
  const onAccept = vi.fn(async () => {});
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const render = () =>
      renderToStaticMarkup(
        <LocaleProvider initial={language}>
          <Review plan={plan} team={team} choices={choices} onBack={() => {}} onAccept={onAccept} />
        </LocaleProvider>,
      );
    const html = render();
    expect(html).toBe(render());
    expect(html).toContain(mission[language].first);
    expect(html).toContain(DUTIES[0]!.note[language]);
    expect(html).toContain("User research");
    expect(html).not.toContain(WATCH);
    expect(html).not.toMatch(/\bMira\b|Мира/i);
    expect(html.match(/checked=""/g)).toHaveLength(5);
  }
  expect(onAccept).not.toHaveBeenCalled();
});

test("operator instructions are sent whole or the request is stopped, never silently shortened", async () => {
  const send = vi.fn(async (_prompt: string) => "Understood.");
  const style = "x".repeat(11_995) + "final";
  const result = await discuss(thread, "Publish", send, style, team, "en");
  expect(result.message).toBe("Understood.");
  expect(send.mock.calls[0]![0]).toContain(style);
  expect((await discuss(thread, "Publish", send, style + "x", team, "en")).message).toBe(
    mission.en.longProfile,
  );
  expect((await discuss(thread, "y".repeat(12_500), send, style, team, "en")).message).toBe(
    mission.en.longPrompt,
  );
  expect(send).toHaveBeenCalledTimes(1);
});

test("operations watcher is optional on first project only, never double-hired, and survives revisions or offline refusal", async () => {
  const chat = await discuss(thread, "Сделаем сайт", async () => "Расскажите о цели.", "", team, "ru");
  const ruReply = await preparePlan(chat.next!, async () => json, "", team, "ru");
  expect(ruReply.show).toBe(true);
  expect(ruReply.message).toBe("");
  const ruPlan = ruReply.next!.plan!;
  const watch = ruPlan.roles.find(isWatch)!;
  expect(watch.role).toBe("Дежурный операционный специалист");
  expect(ruPlan.tasks.some((t) => t.ownerIds.includes(watch.id))).toBe(false);

  // A child subgoal of a crew without a duty officer recommends one too, unless the captain refused it.
  const childChat = await discuss(
    { kind: "child", parent: "Publish a website" },
    "Add branch",
    async () => "Okay, ready to draft.",
    "",
    team,
    "ru",
  );
  const child = await preparePlan(
    childChat.next!,
    async () => JSON.stringify({ ...payload, branches: [second] }),
    "",
    team,
    "ru",
  );
  expect(child.next!.plan!.roles.some(isWatch)).toBe(true);
  const refused = { ...team, declinedDuties: [WATCH] };
  expect(proposal(decodePlan(JSON.stringify({ ...payload, branches: [second] })), refused, "ru").roles.some(isWatch)).toBe(false);

  // Captain can decline the watcher with no fake task; refusal survives repeated proposals across locales.
  const declined = initialChoices(ruPlan);
  declined.staff.delete(watch.id);
  const withoutWatch = selectedPlan(ruPlan, declined.tasks, declined.staff, declined.accounts);
  expect(withoutWatch.roles.some(isWatch)).toBe(false);
  expect(withoutWatch.tasks).toHaveLength(ruPlan.tasks.length);
  const declinedHtml = renderToStaticMarkup(
    <Review plan={ruPlan} team={team} choices={declined} onBack={() => {}} onAccept={async () => {}} />,
  );
  expect(declinedHtml).toContain(mission.en.settings);
  expect(declinedHtml).not.toContain(mission.en.fallback);
  const resumedEn = proposal(decodePlan(json), team, "en");
  const resumedChoices = initialChoices(resumedEn, ruPlan, declined);
  expect(resumedChoices.staff.has(resumedEn.roles.find(isWatch)!.id)).toBe(false);

  // Keeping the watcher preserves its chosen subscription across repeated proposals.
  const alt = { ...team.subscriptions[0]!, id: "alt", name: "Backup", profileId: "p2" };
  const multi = { ...team, subscriptions: [alt, ...team.subscriptions] };
  const kept = initialChoices(ruPlan);
  kept.accounts.set(watch.id, alt.id);
  const nextMulti = proposal(decodePlan(json), multi, "pt-BR");
  const nextWatch = nextMulti.roles.find(isWatch)!;
  expect(initialChoices(nextMulti, ruPlan, kept).accounts.get(nextWatch.id)).toBe(alt.id);

  // No double hire if an existing agent already has the ops-task-watch skill or custom skill.
  const withWatchSkill: Directory = {
    ...team,
    members: [...team.members, { id: "ops", name: "Duty", kind: "agent", role: "Ops", skills: [WATCH] }],
  };
  const withCustomWatch: Directory = {
    ...team,
    members: [
      ...team.members,
      {
        id: "ops2",
        name: "Duty",
        kind: "agent",
        role: "Ops",
        customSkills: [{ id: WATCH, label: "Ops", instruction: "Watch" }],
      },
    ],
  };
  expect(proposal(decodePlan(json), withWatchSkill, "en").roles.some(isWatch)).toBe(false);
  expect(proposal(decodePlan(json), withCustomWatch, "en").roles.some(isWatch)).toBe(false);

  // Offline refusal blocks approval and task launch, and discuss fails cleanly without inventing a reply.
  const offlineTeam: Directory = { ...team, machines: [{ ...team.machines[0]!, online: false }] };
  const offlinePlan = proposal(decodePlan(json), offlineTeam, "en");
  const offlineHtml = renderToStaticMarkup(
    <Review plan={offlinePlan} team={offlineTeam} onBack={() => {}} onAccept={async () => {}} />,
  );
  expect(offlineHtml).toContain(mission.en.missing);
  expect(offlineHtml).toMatch(/disabled=""[^>]*>.*Approve plan/s);
  expect(launchOf(offlinePlan, offlineTeam)).toBeUndefined();
  const failed = await discuss(
    ruReply.next!,
    "Revise",
    async () => {
      throw new Error("offline");
    },
    "",
    offlineTeam,
    "en",
  );
  expect(failed).toEqual({ message: mission.en.offline });
});

test("first officer display name avoids hardcoded Mira, harmless public URLs stay text, and goal discovery guides the model", async () => {
  const plan = make();
  const fallbackChoices = initialChoices(plan);
  fallbackChoices.staff.clear();
  const namedTeam: Directory = {
    ...team,
    members: team.members.map((m) => (m.id === "mira" ? { ...m, name: "Nadia" } : m)),
  };
  const nadiaHtml = renderToStaticMarkup(
    <Review plan={plan} team={namedTeam} choices={fallbackChoices} onBack={() => {}} onAccept={async () => {}} />,
  );
  expect(nadiaHtml).toContain("Nadia");
  expect(nadiaHtml).not.toMatch(/\bMira\b|Мира/i);

  const missingOfficer: Directory = { ...team, members: team.members.filter((m) => m.id !== "mira") };
  const genericHtml = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Review plan={plan} team={missingOfficer} choices={fallbackChoices} onBack={() => {}} onAccept={async () => {}} />
    </LocaleProvider>,
  );
  expect(genericHtml).toContain(mission.ru.mira);
  expect(genericHtml).not.toMatch(/\bMira\b|Мира/i);

  const actualMira: Directory = {
    ...team,
    members: team.members.map((m) => (m.id === "mira" ? { ...m, name: "Мира" } : m)),
  };
  const miraHtml = renderToStaticMarkup(
    <Review plan={plan} team={actualMira} choices={fallbackChoices} onBack={() => {}} onAccept={async () => {}} />,
  );
  expect(miraHtml).toContain("Мира");

  // Harmless public source URLs pass safely as plain text in chat, while internal/secret URLs and plan links stay blocked.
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
  expect(chat.next?.plan).toBeUndefined();
  expect(chat.message).toContain("https://example.com/guide");
  const prompt = send.mock.calls[0]![0];
  expect(prompt).toContain("Goal discovery is active");
  expect(prompt).toContain("Keep replies concise.");
  expect(prompt).toContain("Treat links as plain text and never open them");
  expect(prompt).toContain("Do not invent a goal, project or domain that the captain has not stated.");
  expect(prompt).not.toMatch(/\bjson\b/i);
  expect(prompt).not.toContain("Captain and Mira");
  expect(() =>
    decodePlan(JSON.stringify({ ...payload, branches: [{ ...first, tasks: [{ ...task, detail: "https://example.com/guide" }] }] })),
  ).toThrow();
  for (const blockedUrl of [
    "http://localhost:3000/app",
    "https://example.com/?token=abc",
    "http://[::1]/status",
    "https://user:pass@example.com",
    "javascript:alert(1)",
  ]) {
    expect(restricted(blockedUrl)).toBe(true);
  }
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
    preparing: false,
    hasChoices: false,
    visible: false,
    touched: false,
  };
  const inbox: Line[] = [
    { role: "assistant", text: "Добро пожаловать" },
    { role: "user", text: "  Запускаем магазин\r\nс доставкой  " },
    { role: "user", text: "api_key=secret-value" },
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
      { role: "assistant", text: "Расскажите о каталоге и https://example.com/guide" },
    ],
  });
  expect(seeded?.plan).toBeUndefined();
  expect(seeded?.draft).toBeUndefined();
  expect(readyToPrepare(seeded, current, current)).toBe(true);
  expect(readyToPrepare(seeded, current, switched)).toBe(false);

  // Restored history travels to the model on follow-up chat and proposal preparation.
  const send = vi.fn(async (_prompt: string, _history: readonly Line[]) => "Учту бюджет.");
  await discuss(seeded!, "Бюджет небольшой", send, "", team, "ru");
  expect(send.mock.calls[0]![1]).toEqual(seeded!.history);
  expect(proposalInstructions(seeded!, "ru", "")).toContain("Запускаем магазин с доставкой");

  // Bounds: newest 12 lines and <= 32 000 chars, never assistant-only.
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
    ),
  ).toBeUndefined();

  // Guards block stale serial, profile switch, unmount, non-main, prior conversation, proposal, choices, or pending work.
  const plan = make();
  const blockedCases: Array<[Discussion | undefined, typeof okGuard]> = [
    [undefined, okGuard],
    [{ kind: "child", parent: "Goal" }, okGuard],
    [{ kind: "edit", parent: "Goal", selected: { id: "s1", title: "T", reason: "R" } }, okGuard],
    [seeded, okGuard],
    [{ ...thread, plan }, okGuard],
    [{ ...thread, draft: decodePlan(json) }, okGuard],
    [thread, { ...okGuard, serial: 0, currentSerial: 0 }],
    [thread, { ...okGuard, serial: 1 }],
    [thread, { ...okGuard, serial: 1.5, currentSerial: 1.5 }],
    [thread, { ...okGuard, currentIdentity: switched }],
    [thread, { ...okGuard, mounted: false }],
    [thread, { ...okGuard, active: true }],
    [thread, { ...okGuard, preparing: true }],
    [thread, { ...okGuard, hasChoices: true }],
    [thread, { ...okGuard, visible: true }],
    [thread, { ...okGuard, touched: true }],
  ];
  for (const [candidate, guard] of blockedCases) {
    expect(restoreThread(candidate, inbox, guard)).toBeUndefined();
  }
});

test("revision keeps refusals, profile and account choice across a unique rename", () => {
  const build = (title: string) =>
    proposal(
      decodePlan(
        JSON.stringify({
          ...payload,
          branches: [{ ...first, tasks: [task, { ...task, title, detail: "Use a matrix." }] }, second],
        }),
      ),
      team,
    );
  const old = build("Compare options");
  const next = build("Compare alternatives");
  const settings = initialChoices(old);
  settings.tasks.delete(old.tasks.find((t) => t.title === "Compare options")!.id);
  settings.staff.delete(old.roles.find(isWatch)!.id);
  settings.accounts.set(old.roles[0]!.id, "secondary");
  const kept = initialChoices(next, old, settings);
  expect(kept.tasks.has(next.tasks.find((t) => t.title === "Compare alternatives")!.id)).toBe(false);
  expect(kept.tasks.size).toBe(next.tasks.length - 1);
  expect(kept.staff.has(next.roles.find(isWatch)!.id)).toBe(false);
  expect(kept.accounts.get(next.roles[0]!.id)).toBe("secondary");
});

test("the approval note shows the first task, assignee and active connection; roles with no selected tasks show inactive state", () => {
  const plan = make();
  const choices = initialChoices(plan);
  const run = launchOf(plan, team);
  expect(run?.accountId).toBe("account-id");

  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Review plan={plan} team={team} choices={choices} onBack={() => {}} onAccept={async () => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain("Gather evidence · Researcher · Private link · provider · Workstation");
    expect(html).not.toContain("private-id");
  }

  // Unchecking all tasks of Researcher disables that specialist card with a clear localized notice.
  const noResearcher = initialChoices(plan);
  const researcher = plan.roles[0]!;
  for (const t of plan.tasks) {
    if (t.ownerIds.includes(researcher.id)) noResearcher.tasks.delete(t.id);
  }
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Review plan={plan} team={team} choices={noResearcher} onBack={() => {}} onAccept={async () => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain(mission[language].inactiveRole);
    expect(html).not.toContain(mission[language].fallback);
  }
});

test("subgoal edit review preserves original ID, omits the launch note and recovers wrapped edit JSON", async () => {
  const selected = { id: "sub-keep-42", title: "Old scope", reason: "Old reason" };
  const editThread: Discussion = {
    kind: "edit",
    parent: "Main project",
    selected,
    history: [
      { role: "user", text: "Уточним формулировку подцели" },
      { role: "assistant", text: "Как лучше сформулировать?" },
    ],
  };
  const reply = await preparePlan(
    editThread,
    async () => 'Вот обновлённая подцель:\n```json\n{"edit":{"title":"Refined scope","reason":"Clearer outcome"}}\n```',
    "",
    team,
    "ru",
  );
  expect(reply.show).toBe(true);
  expect(reply.next?.plan?.subgoals).toEqual([{ id: "sub-keep-42", title: "Refined scope", reason: "Clearer outcome" }]);
  expect(reply.next?.plan?.tasks).toEqual([]);
  expect(reply.next?.plan?.roles).toEqual([]);

  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Review plan={reply.next!.plan!} team={team} onBack={() => {}} onAccept={async () => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain(mission[language].editTitle);
    expect(html).toContain(mission[language].keep);
    expect(html).toContain(mission[language].saveEdit);
    expect(html).not.toContain(mission[language].first);
    expect(html).not.toContain("sub-keep-42");
  }
});

test("Review displays editable skill blocks from the library, preserves edits across revisions and strips privileged IDs", () => {
  const plan = make();
  const researcher = plan.roles[0]!;
  const library = [
    { id: "eng-testing", label: "Testing", source: "catalog" as const },
    { id: "sk-proj-check", label: "Project rubric", source: "project" as const },
    { id: "ops-task-watch", label: "Safety watch", source: "catalog" as const },
  ];
  const choices = initialChoices(plan);
  choices.skills = new Map([[researcher.id, ["User research", "Project rubric", "ops-task-watch", "custom-hack"]]]);
  const approved = selectedPlan(plan, choices.tasks, choices.staff, choices.accounts, choices.skills);
  expect(approved.roles[0]!.skills).toEqual(["User research", "Project rubric"]);

  // Skill edits survive a plan revision for the same role while dropping privileged IDs.
  const next = make();
  const kept = initialChoices(next, plan, choices);
  expect(kept.skills?.get(next.roles[0]!.id)).toEqual(["User research", "Project rubric"]);

  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Review plan={plan} team={team} choices={choices} skills={library} onBack={() => {}} onAccept={async () => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain(mission[language].addSkill);
    expect(html).toContain(mission[language].removeSkill);
    expect(html).toContain("Testing");
    expect(html).toContain("Project rubric");
    expect(html).not.toContain("Safety watch");
  }

  // Non-prefixed catalog IDs (such as product skills like user-research) are preserved by collectSkillLibrary.
  const withProduct = collectSkillLibrary(team, [
    { id: "user-research", label: "Исследование пользователей", source: "catalog" },
    { id: "product-metrics", label: "Продуктовые метрики", source: "catalog" },
    { id: "ops-schedule", label: "Work schedule", source: "catalog" },
  ]);
  expect(withProduct.map((x) => x.id)).toContain("user-research");
  expect(withProduct.map((x) => x.id)).toContain("product-metrics");
  expect(withProduct.map((x) => x.id)).not.toContain("ops-schedule");
});

test("proposal and the first launch never reuse excluded agents and keep watch recommendation when prior watch is excluded", () => {
  const excludedTeam: Directory = {
    ...team,
    members: [
      ...team.members,
      {
        id: "old-researcher",
        kind: "agent",
        name: "Former Analyst",
        role: "Data Analyst",
        subscriptionId: team.subscriptions[0]!.id,
        excluded: { at: 1700000000000, by: "captain" },
      },
      {
        id: "old-watch",
        kind: "agent",
        name: "Former Watch",
        role: "On-duty operations specialist",
        skills: ["ops-task-watch"],
        subscriptionId: team.subscriptions[0]!.id,
        excluded: { at: 1700000000000, by: "captain" },
      },
    ],
  };

  const built = proposal(
    {
      title: "Audit metrics",
      result: "Verified report",
      branches: [
        {
          title: "Analysis",
          reason: "Gather evidence",
          tasks: [{ title: "Review metrics", detail: "Check weekly numbers", role: "Data Analyst", skills: ["Product metrics"] }],
        },
      ],
    },
    excludedTeam,
    "en",
    [{ id: "product-metrics", label: "Product metrics", source: "catalog" }],
  );

  // Excluded Data Analyst must NOT be assigned the new task; a new hire role must be proposed instead.
  expect(built.tasks[0]!.ownerIds).not.toEqual(["old-researcher"]);
  expect(built.roles.some((r) => r.role === "Data Analyst" && built.tasks[0]!.ownerIds.includes(r.id))).toBe(true);
  // Excluded duty watch agent must NOT suppress the watch recommendation.
  expect(built.roles.some((r) => r.skills.includes("ops-task-watch"))).toBe(true);

  // An older unapproved draft pointing at an excluded agent must NOT offer first-run launch on them.
  const staleDraft = {
    ...built,
    tasks: [{ ...built.tasks[0]!, ownerIds: ["old-researcher"] }],
  };
  expect(launchOf(staleDraft, excludedTeam)).toBeUndefined();

  // Positive control: an active Data Analyst IS reused and eligible for first-run launch.
  const withActive: Directory = {
    ...excludedTeam,
    members: [
      ...excludedTeam.members,
      { id: "active-researcher", kind: "agent", name: "Active Analyst", role: "Data Analyst", subscriptionId: team.subscriptions[0]!.id },
    ],
  };
  const reused = proposal(
    {
      title: "Audit metrics",
      result: "Verified report",
      branches: [
        {
          title: "Analysis",
          reason: "Gather evidence",
          tasks: [{ title: "Review metrics", detail: "Check weekly numbers", role: "Data Analyst", skills: ["Product metrics"] }],
        },
      ],
    },
    withActive,
    "en",
  );
  expect(reused.tasks[0]!.ownerIds).toEqual(["active-researcher"]);
  expect(launchOf(reused, withActive)?.launch.agentId).toBe("active-researcher");
});

test("fold treats Russian ё and е identically across skill dedup and duplicate checks", () => {
  const deduped = collectSkillLibrary(team, [
    { id: "sk-1", label: "Учёт задач", source: "project" },
    { id: "sk-2", label: "Учет задач", source: "project" },
  ]);
  expect(deduped).toHaveLength(1);
});

test("selectedPlan and Review reassign stale draft tasks from excluded agents to first officer and skip their custom skills", () => {
  const officerTeam: Directory = {
    ...team,
    members: [
      ...team.members.map((m) => (m.id === "mira" ? { ...m, name: "Nadia" } : m)),
      {
        id: "old-agent",
        kind: "agent",
        name: "Former Analyst",
        role: "Data Analyst",
        subscriptionId: team.subscriptions[0]!.id,
        excluded: { at: 1700000000000, by: "captain" },
        customSkills: [{ id: "sk-old", label: "Archived playbook", instruction: "Legacy rules." }],
      },
    ],
  };

  // Excluded members' personal customSkills are not exposed in the project skill library.
  expect(collectSkillLibrary(officerTeam).map((s) => s.label)).not.toContain("Archived playbook");

  const staleDraft = {
    title: "Audit metrics",
    result: "Verified report",
    roles: [],
    subgoals: [{ id: "g1", title: "Analysis", reason: "Check figures" }],
    tasks: [
      {
        id: "t1",
        goalId: "g1",
        title: "Review KPI table",
        detail: "Verify weekly metrics",
        ownerIds: ["old-agent"],
        status: "pending" as const,
      },
    ],
  };
  const choices = initialChoices(staleDraft);
  const approved = selectedPlan(staleDraft, choices.tasks, choices.staff, choices.accounts, choices.skills, officerTeam);
  expect(approved.tasks[0]!.ownerIds).toEqual(["mira"]);
  expect(launchOf(approved, officerTeam)?.launch).toEqual({ taskId: "t1", agentId: "mira" });

  // Review renders the task as assigned to the first officer with fallback notice, never the excluded agent.
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Review plan={staleDraft} team={officerTeam} choices={choices} onBack={() => {}} onAccept={async () => {}} />
    </LocaleProvider>,
  );
  expect(html).not.toContain("Former Analyst");
  expect(html).toContain("Nadia");
  expect(html).toContain(mission.ru.fallback);
  expect(html).toContain(mission.ru.first);
});

test("proposal prefers an active agent with an online subscription and blocks duplicate watch roles", () => {
  const offlineSub = {
    ...team.subscriptions[0]!,
    id: "sub-offline",
    name: "Offline link",
    machineId: "offline-box",
    enabled: false,
  };
  const multiTeam: Directory = {
    ...team,
    subscriptions: [offlineSub, ...team.subscriptions],
    members: [
      ...team.members,
      {
        id: "analyst-offline",
        kind: "agent",
        name: "Offline Analyst",
        role: "Data Analyst",
        subscriptionId: "sub-offline",
      },
      {
        id: "analyst-online",
        kind: "agent",
        name: "Online Analyst",
        role: "Data Analyst",
        subscriptionId: "account-id",
      },
    ],
  };

  const built = proposal(
    {
      title: "Metrics review",
      result: "Clean report",
      branches: [
        {
          title: "Analysis",
          reason: "Verify figures",
          tasks: [{ title: "Audit funnel", detail: "Check conversion", role: "Data Analyst", skills: [] }],
        },
      ],
    },
    multiTeam,
    "en",
  );
  expect(built.tasks[0]!.ownerIds).toEqual(["analyst-online"]);

  // Model-proposed watch role titles must not create duplicate watch cards or grant ops-task-watch.
  for (const watchTitle of [
    "On-duty operations specialist",
    "Дежурный операционный специалист",
    "Especialista operacional de plantão",
    "Especialista operacional de plantao",
  ]) {
    expect(() =>
      proposal(
        {
          title: "Ops setup",
          result: "Monitoring plan",
          branches: [
            {
              title: "Watch",
              reason: "Track stalls",
              tasks: [{ title: "Monitor jobs", detail: "Check stalls", role: watchTitle, skills: [] }],
            },
          ],
        },
        team,
        "ru",
      ),
    ).toThrow();
  }
});

test("privileged mission-* IDs and localized labels are blocked while ordinary labels remain allowed", () => {
  const blocked = [
    "mission-steward",
    "mission-custom",
    "mission_custom",
    "ops-task-watch",
    "ops-schedule",
    "ops-meeting",
    "goal-discovery",
    "Goal discovery",
    "Выяснение цели",
    "Descoberta do objetivo",
    "Ambition and milestones",
    "Масштаб замысла",
    "Ambição e etapas",
    "Review supplied materials",
    "Разбор материалов",
    "Revisão de materiais",
    "Team design",
    "Подбор команды",
    "Composição da equipe",
    "Project dashboard",
    "Сводка по цели",
    "Painel do projeto",
    "Crew welfare",
    "Забота об экипаже",
    "Bem-estar da tripulação",
  ];
  for (const item of blocked) {
    expect(isReservedSkillId(item), item).toBe(true);
  }
  expect(isReservedSkillId("Mission statement")).toBe(false);

  const filtered = collectSkillLibrary(team, [
    { id: "mission-steward", label: "Crew welfare", source: "catalog" },
    { id: "mission_extra", label: "Extra helper", source: "project" },
    { id: "sk-mission-note", label: "Mission statement", source: "project" },
    { id: "sk-goal-copy", label: "Goal discovery", source: "project" },
  ]);
  expect(filtered.map((s) => s.label)).toEqual(["Mission statement"]);
});

test("role skill limits stay capped at 5 across proposal merging and selectedPlan edits", () => {
  const built = proposal(
    {
      title: "Product launch",
      result: "Shipped release",
      branches: [
        {
          title: "Prep",
          reason: "Cover all areas",
          tasks: [
            { title: "Task 1", detail: "D1", role: "Product Lead", skills: ["One", "Two", "Three"] },
            { title: "Task 2", detail: "D2", role: "Product Lead", skills: ["Four", "Five", "Six"] },
            { title: "Task 3", detail: "D3", role: "Product Lead", skills: ["Seven"] },
          ],
        },
      ],
    },
    team,
    "en",
  );
  const lead = built.roles.find((r) => r.role === "Product Lead")!;
  const watch = built.roles.find(isWatch)!;
  expect(lead.skills).toEqual(["One", "Two", "Three", "Four", "Five"]);

  const choices = initialChoices(built);
  choices.skills = new Map([
    [lead.id, ["A", "B", "C", "D", "E", "F", "G"]],
    [watch.id, ["A", "B", "C", "D", "E", "F", "G"]],
  ]);
  const approved = selectedPlan(built, choices.tasks, choices.staff, choices.accounts, choices.skills, team);
  expect(approved.roles.find((r) => r.id === lead.id)!.skills).toEqual(["A", "B", "C", "D", "E"]);
  expect(approved.roles.find((r) => r.id === watch.id)!.skills).toEqual([WATCH, "A", "B", "C", "D", "E"]);
});
