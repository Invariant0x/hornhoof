import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { dismissedIds, firstAgentId, goneIds, keeperOf, OFFICER_ID, officerOf, reachable, rosterOf } from "../ui/web/aboard";

const member = (id: string, patch: Partial<Member> = {}) => ({ id, name: id, role: "r", kind: "agent", ...patch }) as Member;
const directory = {
  machines: [
    { id: "local", name: "L", platform: "p", online: true },
    { id: "far", name: "F", platform: "p", online: true },
  ],
  subscriptions: [
    { id: "s1", machineId: "local" },
    { id: "s2", machineId: "far" },
  ],
  members: [
    member("captain", { kind: "human" }),
    member("mira", { subscriptionId: "s1", machineId: "local" }),
    member("b", { subscriptionId: "s2", machineId: "far" }),
  ],
} as unknown as Directory;

test("before the machine list arrives, stored remote machines are shown offline", () => {
  const seen = reachable(directory, undefined);
  expect(seen.machines.map((m) => [m.id, m.online])).toEqual([["local", true], ["far", false]]);
  expect(seen.machines[1]!.ownerId).toBe("captain");
});

test("a subscription on a machine that is not listed is dropped with its bindings", () => {
  const seen = reachable(directory, []);
  expect(seen.machines.map((m) => m.id)).toEqual(["local"]);
  expect(seen.subscriptions.map((s) => s.id)).toEqual(["s1"]);
  const b = seen.members.find((m) => m.id === "b")!;
  expect(b.subscriptionId).toBeUndefined();
  expect(b.machineId).toBeUndefined();
  expect(seen.members.find((m) => m.id === "mira")!.subscriptionId).toBe("s1");
});

test("the first agent opens first, the officer is the fallback", () => {
  expect(firstAgentId(directory)).toBe("mira");
  expect(firstAgentId({ ...directory, members: [] } as unknown as Directory)).toBe(OFFICER_ID);
  expect(officerOf(directory)?.id).toBe("mira");
  expect(officerOf({ ...directory, members: [member("mira", { kind: "human" })] } as unknown as Directory)).toBeUndefined();
});

test("who is gone: dismissed here or excluded on the server, once each", () => {
  const withExcluded = { ...directory, members: [member("a", { excluded: { at: 1, by: "captain" } }), member("b"), member("c", { excluded: { at: 1, by: "captain" } })] } as unknown as Directory;
  expect(firstAgentId(withExcluded)).toBe("b");
  expect(goneIds(withExcluded, ["c", "x"])).toEqual(["c", "x", "a"]);
  expect([...rosterOf(withExcluded, ["a"])]).toEqual(["b"]);
});

test("only agents occupy the deck, even when a human is the owner", () => {
  expect([...rosterOf(directory, [])]).toEqual(["mira", "b"]);
  expect(rosterOf(directory, ["mira", "b"]).size).toBe(0);
  expect(directory.members[0]?.id).toBe("captain");
});

test("only string ids are kept from the stored dismissals", () => {
  expect(dismissedIds(["a", 1, null, "b"])).toEqual(["a", "b"]);
  expect(dismissedIds("x")).toEqual([]);
  expect(dismissedIds(undefined)).toEqual([]);
});

test("captain, names and connected agent are found in the directory", async () => {
  const { captainOf, connectedAgent, namesById } = await import("../ui/web/aboard");
  expect(captainOf(directory)?.id).toBe("captain");
  expect(namesById(directory)).toEqual({ captain: "captain", mira: "mira", b: "b" });
  expect(connectedAgent(directory, "mira")).toBeUndefined(); // the stand-in directory has no profile-bearing subscription
  const connected = {
    ...directory,
    subscriptions: [{ id: "s1", name: "S", provider: "Codex", ownerId: "c", machineId: "local", profileId: "p", enabled: true }],
  } as unknown as Directory;
  expect(connectedAgent(connected, "mira")?.id).toBe("mira");
  expect(connectedAgent(connected, "captain")).toBeUndefined();
});

test("renaming the captain changes only the captain", async () => {
  const { renameCaptain } = await import("../ui/web/aboard");
  const renamed = renameCaptain(directory, "Ann");
  expect(renamed.members.map((m) => m.name)).toEqual(["Ann", "mira", "b"]);
  expect(directory.members[0]!.name).toBe("captain");
});

test("the starting crew is the project's when hosted, the gallery's on art pages, else the saved one", async () => {
  const { startingCrew } = await import("../ui/web/aboard");
  const from = { project: () => ({ id: "p" }) as never, gallery: () => ({ id: "g" }) as never, saved: () => ({ id: "s" }) as never };
  expect(startingCrew(true, true, from)).toEqual({ id: "p" });
  expect(startingCrew(false, true, from)).toEqual({ id: "g" });
  expect(startingCrew(false, false, from)).toEqual({ id: "s" });
});

test("the first officer is whom the server names; a crew it has not stored yet is the default one", () => {
  const team = { ...directory, members: [...directory.members, member("kai", { role: "Координатор" })] };
  expect(officerOf({ ...team, firstOfficer: "kai" })?.id).toBe("kai");
  expect(officerOf({ ...team, firstOfficer: "mira" })?.id).toBe("mira");
  expect(officerOf({ ...team, firstOfficer: null })).toBeUndefined();
  expect(officerOf(team)?.id).toBe("mira");
});

test("a result is accepted by the task manager, else the officer, and never by one of its owners", () => {
  const member = (id: string, skills: string[] = []): Member => ({ id, name: id, role: "r", kind: "agent", subscriptionId: "s", skills });
  const crew = { members: [member("off"), member("tm", ["ops-task-manager"]), member("dev")], subscriptions: [], machines: [], firstOfficer: "off" } as Directory;
  expect(keeperOf(crew, ["dev"])?.id).toBe("tm");
  // The task manager did the task: the officer takes it, so the officer's threshold is what it waits for.
  expect(keeperOf(crew, ["tm"])?.id).toBe("off");
  // The officer did it and keeps the board: no agent is asked, the captain accepts.
  const alone = { ...crew, members: [member("off"), member("dev")] };
  expect(keeperOf(alone, ["off"])).toBeUndefined();
  expect(keeperOf(crew, ["tm", "off"])).toBeUndefined();
});
