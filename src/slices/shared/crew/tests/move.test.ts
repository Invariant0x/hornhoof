import pickerSource from "../ui/web/PlanPicker.tsx?raw";
import type { Connection, Directory, Member } from "@contract";
import { expect, test } from "vitest";
import { moveMember, resetSettings } from "../ui/web/directory";

const sub = (id: string, provider: string, machineId: string): Connection => ({
  id,
  name: id,
  provider,
  ownerId: "cap",
  machineId,
  profileId: "p-" + id,
  enabled: true,
});
const ann: Member = {
  id: "ann",
  kind: "agent",
  name: "Ann",
  role: "Analyst",
  subscriptionId: "claude-a",
  machineId: "home",
  model: "claude-opus",
  effort: "high",
  skills: ["Data"],
  skillsetVersion: 2,
  prompt: "Be brief",
  customSkills: [{ id: "custom-1", label: "Mine", instruction: "Do it" }],
  photo: "data:image/jpeg;base64,YQ==",
  avatar: 7,
  department: "Research",
  managerId: "mira",
};
const directory: Directory = {
  members: [{ id: "cap", kind: "human", name: "Captain", role: "Captain" }, ann],
  machines: ["home", "deck"].map((id) => ({ id, name: id, online: true, platform: "Linux", ownerId: "cap" })),
  subscriptions: [
    sub("claude-a", "Claude", "home"),
    sub("claude-b", "Claude", "deck"),
    sub("codex", "Codex", "deck"),
    sub("kimi", "Kimi", "deck"),
  ],
};
const after = (to: string, from: Directory = directory) =>
  moveMember(from, "ann", "subscriptionId", to).members.find((m) => m.id === "ann")!;

test("a move to another subscription keeps the person whole and follows the new machine", () => {
  for (const to of ["claude-b", "codex", "kimi"]) {
    const moved = after(to);
    const { subscriptionId, machineId, model: _model, effort: _effort, ...rest } = moved;
    const { subscriptionId: _s, machineId: _m, model: _mo, effort: _ef, ...was } = ann;
    expect(rest, to).toEqual(was);
    expect(subscriptionId).toBe(to);
    expect(machineId).toBe("deck");
  }
});

test("model and effort stay with the same provider and are cleared, in the open, when the provider changes", () => {
  const same = after("claude-b");
  expect([same.model, same.effort]).toEqual(["claude-opus", "high"]);
  expect(resetSettings(ann, same)).toBe(false);
  for (const to of ["codex", "kimi"]) {
    const moved = after(to);
    expect([moved.model, moved.effort], to).toEqual([undefined, undefined]);
    expect(resetSettings(ann, moved), to).toBe(true);
  }
  // And back: a setting of the new provider is never inherited from the old one.
  const onCodex = { ...after("codex"), model: "gpt-5", effort: "medium" as const };
  const away = { ...directory, members: [directory.members[0]!, onCodex] };
  const back = after("claude-a", { ...away, members: away.members.map((m) => (m.id === "ann" ? { ...m, subscriptionId: "codex" } : m)) });
  expect([back.model, back.effort]).toEqual([undefined, undefined]);
});

test("moving to a department changes only the department and never touches the model", () => {
  const moved = moveMember(directory, "ann", "department", "Ops").members.find((m) => m.id === "ann")!;
  expect(moved).toEqual({ ...ann, department: "Ops" });
});

test("moveMember refuses to move an excluded agent to another department or subscription", () => {
  const departed: Member = { ...ann, id: "ghost", department: "Archive", excluded: { at: 1700000000000, by: "cap" } };
  const withDeparted: Directory = { ...directory, members: [...directory.members, departed] };
  expect(moveMember(withDeparted, "ghost", "department", "Ops")).toBe(withDeparted);
  expect(moveMember(withDeparted, "ghost", "subscriptionId", "codex")).toBe(withDeparted);
});

test("F46-a: a card dropped on an unavailable subscription says why instead of doing nothing", async () => {
  const { refusedDrop } = await import("../ui/web/Transfers");
  const targets = [
    { id: "on", title: "On" },
    { id: "off", title: "Off", disabled: true },
  ];
  const words = { dropRefused: "Subscription unavailable" };
  expect(refusedDrop(targets, "off", "Ann", words)).toBe("Ann · Off · Subscription unavailable");
  // The word says "unavailable" in every language, not "no connection" (that is the status of a link, not of a choice).
  const { crewCopyFor } = await import("../ui/web/crewCopy");
  for (const [lang, word] of [["en", "Subscription unavailable"], ["ru", "Подписка недоступна"], ["pt-BR", "Assinatura indisponível"]] as const)
    expect(crewCopyFor(lang).dropRefused, lang).toBe(word);
  expect(refusedDrop(targets, "off", "Ann", words, "{name} is offline")).toBe("Off is offline");
  expect(refusedDrop(targets, "on", "Ann", words)).toBeUndefined();
  expect(refusedDrop(targets, "gone", "Ann", words)).toBeUndefined();
});

test("F45-a: the provider of a local model is shown in the language of the interface, the stored name stays", async () => {
  const { providerSubtitle } = await import("../ui/web/directory");
  const { displayProvider } = await import("../ui/web/catalog");
  const { crewCopyFor } = await import("../ui/web/crewCopy");
  const local = { ...sub("lm", "Local model", "home"), name: "Studio" };
  for (const [lang, label] of [["en", "Local model"], ["ru", "Локальная модель"], ["pt-BR", "Modelo local"]] as const) {
    const words = crewCopyFor(lang);
    expect(words.localModel, lang).toBe(label);
    expect(providerSubtitle(local, words.localModel), lang).toBe(label);
    expect(displayProvider("Local model", words.localModel), lang).toBe(label);
  }
  // F98: a copy is named after its provider and computer; the provider is not said a second time.
  expect(providerSubtitle({ ...sub("c", "Claude", "home"), name: "Claude · Tablet" })).toBeUndefined();
  expect(providerSubtitle({ ...sub("c", "Claude", "home"), name: "Claudette" })).toBe("Claude");
  // Other providers are untouched, and a name the user typed is never replaced.
  expect(displayProvider("Claude", "Локальная модель")).toBe("Claude");
  expect(local.provider).toBe("Local model");
});

test("F45-a: the provider choice of the add form and the lists never show the English local-model name in ru and pt-BR", async () => {
  const { renderToStaticMarkup } = await import("react-dom/server");
  const { createElement } = await import("react");
  const { LocaleProvider } = await import("#locale");
  const { PlanPicker } = await import("../ui/web/PlanPicker");
  for (const [lang, word] of [["en", "Local model"], ["ru", "Локальная модель"], ["pt-BR", "Modelo local"]] as const) {
    const html = renderToStaticMarkup(
      createElement(
        LocaleProvider,
        { initial: lang, children: createElement(PlanPicker, { data: directory, machines: directory.machines, onPick: () => undefined, onBack: () => undefined, locked: false }) },
      ),
    );
    expect(html, lang).toContain(`aria-label="${word}"`);
    expect(html, lang).toContain(`<b>${word}</b>`);
    if (lang !== "en") expect(html, lang).not.toContain("Local model");
  }
  // PROVIDER_NAMES is a key map: only the data paths (record to save, the mark) may use it directly.
  const lines = pickerSource.split("\n").filter((l: string) => l.includes("PROVIDER_NAMES[") && !l.includes("import"));
  expect(lines.map((l: string) => l.trim())).toEqual([
    "<ProviderMark provider={PROVIDER_NAMES[p]} />",
  ]);
});
