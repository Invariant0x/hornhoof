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
