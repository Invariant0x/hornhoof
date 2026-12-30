import { expect, test } from "vitest";
import type { Connection, Directory, Machine, Member } from "@contract";
import { keepHidden, reachable } from "../ui/web/index";

const local: Machine = { id: "local", name: "Here", platform: "macOS", online: true, ownerId: "captain" };
const deck: Machine = { id: "deck", name: "Deck", platform: "Linux", online: true, ownerId: "captain" };
const spare: Machine = { id: "spare", name: "Spare", platform: "Linux", online: true, ownerId: "captain" };
const account = (id: string, machineId: string): Connection => ({
  id,
  name: id,
  provider: "Claude",
  ownerId: "captain",
  machineId,
  enabled: true,
  profileId: "p-" + id,
});
const agent = (id: string, subscriptionId: string, machineId: string): Member => ({
  id,
  name: id,
  role: "Engineer",
  kind: "agent",
  subscriptionId,
  machineId,
});
const far: Member = { ...agent("far", "d", "deck"), model: "claude-opus", effort: "high" };
const stored: Directory = {
  members: [{ id: "captain", name: "Owner", role: "Captain", kind: "human" }, agent("near", "l", "local"), far],
  subscriptions: [account("l", "local"), account("d", "deck")],
  machines: [local, deck],
};
const rename = (crew: Directory, id: string, name: string): Directory => ({
  ...crew,
  members: crew.members.map((m) => (m.id === id ? { ...m, name } : m)),
});
const byId = (crew: Directory, id: string) => crew.members.find((m) => m.id === id);

test.each([
  ["another machine is listed, not this one", [spare]],
  ["the list is empty", []],
])("a write keeps what is only hidden: %s", (_, remotes) => {
  const shown = reachable(stored, remotes);
  expect(shown.subscriptions.map((s) => s.id)).toEqual(["l"]);
  const written = keepHidden(stored, rename(shown, "near", "Renamed"));
  expect(byId(written, "near")?.name).toBe("Renamed");
  expect(byId(written, "far")).toEqual(far);
  expect(written.subscriptions).toContainEqual(account("d", "deck"));
  expect(written.machines).toContainEqual(deck);
});

test("a change of the unbound agent itself is kept with its binding", () => {
  const written = keepHidden(stored, rename(reachable(stored, []), "far", "Far one"));
  expect(byId(written, "far")).toEqual({ ...far, name: "Far one" });
});

test("a card that dropped the model, as it does with no provider, gets it back with the binding", () => {
  const shown = reachable(stored, []);
  const bare = {
    ...shown,
    members: shown.members.map((m) => (m.id === "far" ? { ...m, name: "Far one", model: undefined, effort: undefined } : m)),
  };
  expect(byId(keepHidden(stored, bare), "far")).toEqual({ ...far, name: "Far one" });
});

test("a subscription of a listed machine that a person removed stays removed", () => {
  const shown = reachable(stored, [deck]);
  const without = { ...shown, subscriptions: shown.subscriptions.filter((s) => s.id !== "d") };
  expect(keepHidden(stored, without)).toBe(without);
});

test("a removed agent does not come back", () => {
  const gone = { ...reachable(stored, []), members: reachable(stored, []).members.filter((m) => m.id !== "far") };
  expect(byId(keepHidden(stored, gone), "far")).toBeUndefined();
});

test("a new subscription of the agent stays the new one, the hidden one stays in the list", () => {
  const shown = reachable(stored, []);
  // A change of provider drops the model and effort, as `bindMember` does.
  const to = { subscriptionId: "l", machineId: "local", model: undefined, effort: undefined };
  const moved = { ...shown, members: shown.members.map((m) => (m.id === "far" ? { ...m, ...to } : m)) };
  const written = keepHidden(stored, moved);
  expect(byId(written, "far")?.subscriptionId).toBe("l");
  expect(byId(written, "far")?.model).toBeUndefined();
  expect(written.subscriptions.map((s) => s.id).sort()).toEqual(["d", "l"]);
});

test("nothing to put back answers the same crew, and a second call changes nothing", () => {
  const next = reachable(stored, [deck]);
  expect(keepHidden(undefined, next)).toBe(next);
  expect(keepHidden(stored, next)).toBe(next);
  const once = keepHidden(stored, reachable(stored, []));
  expect(keepHidden(stored, once)).toBe(once);
});

test("the machine listed again after a write shows the subscription, and the next write keeps it", () => {
  const written = keepHidden(stored, rename(reachable(stored, []), "near", "Renamed"));
  const back = reachable(written, [deck]);
  expect(byId(back, "far")?.subscriptionId).toBe("d");
  expect(back.subscriptions.map((s) => s.id).sort()).toEqual(["d", "l"]);
  const again = keepHidden(written, rename(back, "near", "Twice"));
  expect(byId(again, "far")).toEqual(far);
});
