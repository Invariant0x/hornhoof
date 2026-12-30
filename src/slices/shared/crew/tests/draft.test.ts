import { expect, test } from "vitest";
import type { Member } from "@contract";
import { changedElsewhere, draftOf, edit, elsewhereLine, forget, noEdits, onProvider } from "../ui/web/draft";
import { profileCopy } from "../ui/web/profileCopy";
import { saveNotice } from "../ui/web/saveNotice";

const agent: Member = {
  id: "a1",
  name: "Ada",
  role: "Analyst",
  kind: "agent",
  subscriptionId: "main",
  prompt: "Old",
  profiles: ["software"],
};
const typed = (current: Member, fields: Partial<Member>) =>
  edit(current, noEdits, { ...draftOf(current, noEdits), ...fields });

test("a card without edits is the current agent, whatever another window changed", () => {
  const fresh = { ...agent, role: "Developer" };
  expect(draftOf(fresh, noEdits)).toEqual(fresh);
  expect(changedElsewhere(fresh, noEdits)).toEqual([]);
});

test("only what the person changed stays on top: other fields follow the project", () => {
  const edits = typed(agent, { name: "Ada L." });
  const fresh = { ...agent, role: "Developer", subscriptionId: "other" };
  expect(draftOf(fresh, edits)).toEqual({ ...fresh, name: "Ada L." });
  expect(changedElsewhere(fresh, edits)).toEqual([]);
});

test("a cleared field stays an edit, and a field typed back to its value is none", () => {
  const cleared = typed(agent, { profiles: undefined, prompt: undefined });
  expect(draftOf(agent, cleared).profiles).toBeUndefined();
  expect(draftOf(agent, cleared).prompt).toBeUndefined();
  const back = edit(agent, typed(agent, { name: "X" }), { ...agent, name: "Ada" });
  expect(back).toEqual(noEdits);
});

test("typing while a write is on its way, then a refusal, loses nothing", () => {
  const sent = typed(agent, { name: "Ada L." });
  // The host shows the sent crew at once: the current agent already holds the typed name.
  const optimistic = { ...agent, name: "Ada L." };
  let edits = edit(optimistic, sent, { ...draftOf(optimistic, sent), role: "Designer" });
  edits = edit(optimistic, edits, { ...draftOf(optimistic, edits), name: "Ada Lo" });
  edits = edit(optimistic, edits, { ...draftOf(optimistic, edits), name: "Ada L." });
  // Refused: the agent of the server comes back.
  expect(draftOf(agent, edits)).toEqual({ ...agent, name: "Ada L.", role: "Designer" });
});

test("the same field changed in another window is named with its value now, and the typed one stays", () => {
  const edits = typed(agent, { role: "Designer" });
  const fresh = { ...agent, role: "Developer" };
  expect(changedElsewhere(fresh, edits)).toEqual(["role"]);
  expect(draftOf(fresh, edits).role).toBe("Designer");
  // The other window arrived at the same value: nothing to decide.
  expect(changedElsewhere({ ...agent, role: "Designer" }, edits)).toEqual([]);
  const data = { members: [fresh], subscriptions: [], machines: [] };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const line = elsewhereLine(fresh, ["role"], data, language, profileCopy[language]);
    expect(line).toContain(profileCopy[language].role);
    expect(line).toContain("Developer");
  }
});

test("a confirmed write drops the edits it kept, one typed meanwhile stays without a false warning", () => {
  const sent = typed(agent, { name: "Ada L. ", role: "Designer" });
  const saved = { ...agent, name: "Ada L.", role: "Designer" };
  expect(forget(sent, sent, saved)).toEqual(noEdits);
  const meanwhile = edit(saved, sent, { ...draftOf(saved, sent), name: "Ada Lovelace" });
  const rest = forget(meanwhile, sent, saved);
  expect(Object.keys(rest.fields)).toEqual(["name"]);
  expect(changedElsewhere(saved, rest)).toEqual([]);
});

test("a model and effort chosen for one provider do not follow the agent to another; the rest does", () => {
  const next = { ...agent, name: "Ada L.", model: "claude-opus", effort: "high" as const };
  const claude = edit(agent, noEdits, next, "Claude");
  expect(onProvider(claude, "Claude")).toBe(claude);
  const moved = onProvider(claude, "Codex");
  const fresh = { ...agent, subscriptionId: "codex" };
  expect(draftOf(fresh, moved)).toEqual({ ...fresh, name: "Ada L." });
  expect(changedElsewhere(fresh, moved)).toEqual([]);
  // Dropped for good: moving back does not bring the choice back.
  expect(onProvider(moved, "Claude")).toBe(moved);
  expect(moved.fields).toEqual({ name: "Ada L." });
});

test("the write answers its caller only while it is still the current one", async () => {
  const texts = { saved: "Saved", refused: "Not saved" };
  const notice = saveNotice(() => undefined);
  await expect(notice.report(Promise.resolve(true), texts)).resolves.toBe(true);
  await expect(notice.report(Promise.resolve(false), texts)).resolves.toBe(false);
  await expect(notice.report(undefined, texts)).resolves.toBeUndefined();
  const late = notice.report(Promise.resolve(true), texts);
  notice.clear();
  await expect(late).resolves.toBeUndefined();
});
