import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory, Member, ModelOption } from "@contract";
import { LocaleProvider } from "#locale";
import { effortFor, runsOn, saidBy } from "../ui/web/runsOn";
import { profileCopy } from "../ui/web/profileCopy";
import { bindMember, machineFor } from "../ui/web/directory";
import { mergePeople } from "../ui/web/people";
import { operational } from "../ui/web/connectionFlow";
import Profile from "../ui/web/MemberProfile";
import { editSkill } from "../ui/web/skills";
import View from "../ui/web/view";

const neon: ModelOption[] = [
  { id: "gemini-4-neon", name: "Gemini Neon", efforts: ["low", "medium", "high", "xhigh"], default: true },
  { id: "gemini-4-flash", name: "Gemini Flash", efforts: ["low", "medium"] },
];
const claude: ModelOption[] = [
  { id: "claude-opus", name: "Claude Opus", efforts: ["low", "medium", "high", "xhigh"], default: true },
];
const agent = (fields: Partial<Member> = {}): Member => ({ id: "ada", name: "Ada", role: "Analyst", kind: "agent", ...fields });

test("V1 effort rule: a person's pick stays while the model takes it, else the role fits down, else the lowest", () => {
  expect(effortFor("high", ["low", "high"], "xhigh")).toBe("high");
  expect(effortFor("xhigh", ["low", "medium", "high"], "xhigh")).toBe("high");
  expect(effortFor(undefined, ["low", "medium", "high", "xhigh"], "xhigh")).toBe("xhigh");
  expect(effortFor(undefined, ["medium", "high"], "low")).toBe("medium");
  expect(effortFor(undefined, [], "xhigh")).toBeUndefined();
  expect(effortFor(undefined, ["low"], undefined)).toBeUndefined();
});

test("the card names a concrete model and effort: the pick, else the provider's default model, the officer at xhigh", () => {
  expect(runsOn(agent({ model: "gemini-4-flash", effort: "low" }), "Antigravity", neon)).toEqual({
    model: { id: "gemini-4-flash", name: "Gemini Flash" },
    effort: "low",
    levels: ["low", "medium"],
    said: {},
  });
  const officer = runsOn(agent({ effort: "auto" }), "Antigravity", neon, undefined, true);
  expect(officer).toEqual({ model: { id: "gemini-4-neon", name: "Gemini Neon" }, effort: "xhigh", levels: neon[0]?.efforts, said: {} });
  // A stored "auto" or a level the model does not take is never shown as such.
  expect(runsOn(agent({ model: "gemini-4-flash", effort: "xhigh" }), "Antigravity", neon, undefined, true).effort).toBe("medium");
  // Claude without a pick runs its default level, as in V1.
  expect(runsOn(agent(), "Claude", claude).effort).toBe("medium");
  expect(runsOn(agent(), "Claude", claude).model?.name).toBe("Claude Opus");
  // Without the list the card still says what the crew record holds.
  expect(runsOn(agent({ model: "claude-opus", effort: "high" }), "Claude")).toEqual({
    model: { id: "claude-opus", name: "Claude Opus" }, effort: "high", levels: [], said: {},
  });
  // With nothing stored and no list, nothing is invented.
  expect(runsOn(agent(), "Claude")).toEqual({ levels: [], said: {} });
  // A model nobody lists stays named by its id; no catalog and no pick names nothing.
  expect(runsOn(agent({ model: "custom-7b" }), "Antigravity", neon).model).toEqual({ id: "custom-7b", name: "custom-7b" });
  expect(runsOn(agent(), "Kimi")).toEqual({ levels: [], said: {} });
});

test("a setting the providers slice told names the model of a profile without a catalog (API, local, GLM)", () => {
  const facts = { model: "qwen3-coder", modelSource: "setting" };
  expect(runsOn(agent(), "API", [], facts).model).toEqual({ id: "qwen3-coder", name: "qwen3-coder" });
  expect(runsOn(agent(), "API", [], {}).model).toBeUndefined();
});

test("what the CLI said is the session's, now or before, never the setting", () => {
  expect(saidBy({ model: "Gemini Neon", effort: "high", modelSource: "cli", effortSource: "cli" })).toEqual({
    model: "Gemini Neon",
    effort: "high",
    when: "now",
  });
  expect(saidBy({ model: "Gemini Neon", modelSource: "cli-cached" })).toEqual({ model: "Gemini Neon", when: "before" });
  expect(saidBy({ model: "x", modelSource: "setting", effort: "high", effortSource: "setting" })).toEqual({});
  expect(saidBy({ model: "x", effort: "high" })).toEqual({});
  expect(saidBy({ model: "Opus", modelSource: "status-line" })).toEqual({ model: "Opus", when: "now" });
  expect(saidBy({})).toEqual({});
});

const claudeCrew: Directory = {
  members: [
    { id: "captain", kind: "human", name: "Owner", role: "Captain" },
    { id: "mira", kind: "agent", name: "Rosa", role: "First officer", subscriptionId: "cl", machineId: "mac", effort: "auto" },
    { id: "kim", kind: "agent", name: "Kim", role: "Analyst", subscriptionId: "km", machineId: "mac" },
  ],
  machines: [{ id: "mac", name: "Mac", platform: "macOS", online: true }],
  subscriptions: [
    { id: "cl", name: "Claude", provider: "Claude", ownerId: "captain", machineId: "mac", enabled: true, profileId: "p-cl" },
    { id: "km", name: "Kimi", provider: "Kimi", ownerId: "captain", machineId: "mac", enabled: true, profileId: "p-km" },
  ],
};
const open = (id: string, language: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Profile data={claudeCrew} member={claudeCrew.members.find((m) => m.id === id)} locked={false} cancel={vi.fn()} save={vi.fn()} />
    </LocaleProvider>,
  );

test("a card never says Automatic, in any language", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = open("mira", language);
    expect(html).not.toMatch(/Automatic|Автоматически|Automático|По настройкам/);
  }
  const kim = open("kim");
  expect(kim).not.toContain(profileCopy.en.reasoning);
  expect(kim).not.toContain("CLI");
  expect(kim).not.toContain("Subscription:");
  expect(kim).toContain("Mac");
});

test("a new agent keeps the selected Claude subscription even when Codex comes first", () => {
  const user = { id: "captain", name: "Test", email: "test@example.test", owner: true };
  const claude = { ...claudeCrew.subscriptions[0]!, machineId: "local" };
  const codex = { ...claude, id: "cx", provider: "Codex", name: "Codex", profileId: "p-cx" };
  const person = bindMember(agent(), claude);
  const saved = { members: [person], subscriptions: [codex, claude], machines: [] };
  const session = { user, members: [user], setup: false, external: false, machineName: "Mac Lab" };
  const crew = mergePeople(saved, session);
  expect(crew.members[1]?.subscriptionId).toBe(claude.id);
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru"><Profile data={crew} member={crew.members[1]} locked={false} cancel={vi.fn()} save={vi.fn()} /></LocaleProvider>,
  );
  expect(html).not.toContain("Подписка:");
  expect(html).toContain("Mac Lab");
  expect(html).not.toMatch(/Codex|Сервер|из CLI|не выбирается|Машина для этого агента/);
  const node = { id: "a".repeat(64), name: "Linux Lab", online: true, platform: "Linux" };
  const placed = mergePeople({ ...saved, machines: [node], members: [{ ...person, machineId: node.id }] }, session);
  expect(machineFor(placed, placed.members[1]!)?.name).toBe(node.name);
  expect(operational(placed, placed.members[1])).toBe(true);
  const placedCard = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Profile data={placed} member={placed.members[1]} locked={false} cancel={vi.fn()} save={vi.fn()} onExclude={vi.fn()} />
    </LocaleProvider>,
  );
  expect(placedCard).toContain("Mac Lab");
  expect(placedCard).not.toContain("Linux Lab");
});

test("the model stays on the card; the skills live only inside the work instructions row (defect A)", () => {
  const many = Array.from({ length: 11 }, (_, i) => ({ id: "custom-" + i, label: "Skill " + i, instruction: "Do " + i }));
  const crew: Directory = {
    ...claudeCrew,
    members: claudeCrew.members.map((m) =>
      m.id === "mira" ? { ...m, model: "claude-opus", customSkills: many, skills: many.map((s) => s.id) } : m,
    ),
  };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Profile data={crew} member={crew.members[1]} locked={false} cancel={vi.fn()} save={vi.fn()} />
    </LocaleProvider>,
  );
  expect(html).toContain(profileCopy.ru.model);
  expect(html.indexOf(profileCopy.ru.model)).toBeLessThan(html.indexOf(profileCopy.ru.advanced));
  // Folded, the row shows no skill: no chips, no counter, no second base above it.
  expect(html).not.toMatch(/Skill 0|>\+\d+<|База навыков/);
});

test("a skill is edited in place when it is the agent's own, and as the agent's own copy when it is the catalog's", () => {
  const own = { id: "custom-1", label: "Review", instruction: "Read the brief." };
  const member: Member = agent({ customSkills: [own], skills: ["custom-1", "ops-work-planning"] });
  expect(editSkill(member, { id: "custom-1", label: "Review twice", instruction: "Read it twice." }, "custom-9", "own")).toEqual({
    customSkills: [{ id: "custom-1", label: "Review twice", instruction: "Read it twice." }],
    skills: ["custom-1", "ops-work-planning"],
  });
  const copy = editSkill(member, { id: "ops-work-planning", label: "Work planning", instruction: "Plan the day." }, "custom-9", "own");
  expect(copy).toEqual({
    customSkills: [own, { id: "custom-9", label: "Work planning (own)", instruction: "Plan the day." }],
    skills: ["custom-1", "custom-9"],
  });
  expect(editSkill(member, { label: "Review", instruction: "x" }, "custom-9", "own")).toBe("duplicate");
  expect(editSkill(member, { label: " ", instruction: "x" }, "custom-9", "own")).toBe("missing");
  expect(editSkill(member, { label: "New", instruction: "Do it." }, "custom-9", "own")).toEqual({
    customSkills: [own, { id: "custom-9", label: "New", instruction: "Do it." }],
    skills: ["custom-1", "ops-work-planning", "custom-9"],
  });
});

test("an open card keeps the hierarchy owner → subscription and machine → member on the left, the member marked", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={claudeCrew} initialMemberId="mira" onChange={vi.fn()} onOpenMember={vi.fn()} />
    </LocaleProvider>,
  );
  expect(html).toContain('data-list="members"');
  expect(html).toContain('data-group="owner"');
  expect(html.match(/aria-current="true"/g)).toHaveLength(1);
});

const why = (crew: Directory, language: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Profile data={crew} member={crew.members.find((m) => m.id === "kim")} locked={false} cancel={vi.fn()} save={vi.fn()} />
    </LocaleProvider>,
  );

test("an agent that cannot run says why on its card: computer offline, subscription off or removed", () => {
  const offline: Directory = { ...claudeCrew, machines: [{ ...claudeCrew.machines[0]!, online: false }] };
  const off: Directory = {
    ...claudeCrew,
    subscriptions: claudeCrew.subscriptions.map((s) => ({ ...s, enabled: s.id !== "km" })),
  };
  const gone: Directory = { ...claudeCrew, subscriptions: claudeCrew.subscriptions.filter((s) => s.id !== "km") };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const text = profileCopy[language];
    expect(why(offline, language)).toContain(text.machineOffline.replace("{name}", "Mac"));
    expect(why(off, language)).toContain(text.subscriptionOff.replace("{name}", "Kimi"));
    expect(why(gone, language)).toContain(text.subscriptionGone);
  }
});

test("no reason line for an agent that runs, or one with no subscription at all", () => {
  const bare: Directory = {
    ...claudeCrew,
    members: claudeCrew.members.map((m) => (m.id === "kim" ? { ...m, subscriptionId: undefined } : m)),
  };
  for (const html of [why(claudeCrew), why(bare)]) {
    expect(html).not.toContain(profileCopy.en.subscriptionGone);
    expect(html).not.toContain(profileCopy.en.machineOffline.split("{name}")[0]);
    expect(html).not.toContain(profileCopy.en.subscriptionOff.split("{name}")[1]);
  }
});

test("the memory reset is separate from dismissal and does not appear for a human or a departed agent", async () => {
  const {MemoryReset}=await import("../ui/web/MemoryReset");
  const render = (member: Member) => renderToStaticMarkup(<LocaleProvider initial="ru"><MemoryReset member={member} disabled={false}/></LocaleProvider>);
  expect(render(agent())).toContain("Обнулить память");
  expect(render({...agent(),kind:"human"})).toBe("");
  expect(render({...agent(),excluded:{at:1,by:"captain"}})).toBe("");
});

test("the confirmations set their words in one column: none is indented like a quoted order", async () => {
  const {ExcludeDialog}=await import("../ui/web/ExcludeDialog");
  const {dialogStyles}=await import("#controls");
  const html = renderToStaticMarkup(<LocaleProvider initial="ru"><ExcludeDialog name="Ларa" busy={false} error="" onCancel={()=>{}} onConfirm={()=>{}}/></LocaleProvider>);
  expect(html).toContain("потеряет доступ");
  expect(html).not.toContain(dialogStyles.consentText);
});
