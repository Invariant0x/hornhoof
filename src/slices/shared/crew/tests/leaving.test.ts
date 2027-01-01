import type { Connection, Directory, Member } from "@contract";
import { expect, test, vi } from "vitest";
import { cardActions } from "../ui/web/profile";
import { leaving, removePerson, withoutPerson, withoutSignIns } from "../ui/web/leaving";
import { mergePeople } from "../ui/web/people";

const laptop = "a".repeat(64);
const other = "b".repeat(64);
const sub = (id: string, ownerId: string, machineId: string): Connection => ({
  id, provider: "Claude", name: "Claude", ownerId, enabled: true, profileId: "p-" + id, machineId,
});
const agent = (id: string, subscriptionId?: string, machineId?: string): Member =>
  ({ id, name: id, role: "Engineer", kind: "agent", subscriptionId, machineId });
const data: Directory = {
  members: [
    { id: "captain", name: "Ivo", role: "Captain", kind: "human" },
    { id: "leo", name: "Leo", role: "Member", kind: "human" },
    agent("mira", "own", "local"), agent("lev", "guest", laptop), agent("ada", "kept", laptop),
  ],
  machines: [
    { id: "local", name: "Ship", platform: "Docker", online: true, ownerId: "captain" },
    { id: laptop, name: "Laptop", platform: "Docker", online: false, ownerId: "leo" },
    { id: other, name: "Mini", platform: "Docker", online: true, ownerId: "captain" },
  ],
  subscriptions: [sub("own", "leo", "local"), sub("guest", "captain", laptop), sub("kept", "captain", "local")],
};

test("a person goes with their computers and subscriptions; the agents stay with none", () => {
  expect(leaving(data, "leo")).toEqual({ computers: [laptop], subscriptions: data.subscriptions.slice(0, 2) });
  const next = withoutPerson(data, "leo");
  expect(next.machines.map((m) => m.id)).toEqual(["local", other]);
  expect(next.subscriptions.map((s) => s.id)).toEqual(["kept"]);
  expect(next.members.map((m) => m.id)).toEqual(["captain", "mira", "lev", "ada"]);
  const agents = next.members.filter((m) => m.kind === "agent");
  expect(agents.map((m) => [m.subscriptionId, m.machineId])).toEqual([
    [undefined, undefined], [undefined, undefined], ["kept", undefined],
  ]);
});

test("a computer put out loses its sign-ins only; its agents stay on it with none", () => {
  const next = withoutSignIns(data, laptop);
  expect(next.machines).toEqual(data.machines);
  expect(next.subscriptions.map((s) => s.id)).toEqual(["own", "kept"]);
  const agents = next.members.filter((m) => m.kind === "agent");
  expect(agents.map((m) => [m.subscriptionId, m.machineId])).toEqual([["own", "local"], [undefined, laptop], ["kept", laptop]]);
});

const ports = (refused: string[] = [], stored = data) => {
  const done: string[] = [];
  const written: Directory[] = [];
  return {
    done,
    written,
    signOut: vi.fn(async (account: Connection) => {
      if (refused.includes(account.id)) throw new Error("busy");
      done.push("out " + account.id);
    }),
    disconnect: async (id: string) => void done.push("off " + id.slice(0, 1)),
    save: async (change: (crew: Directory) => Directory) => {
      done.push("save");
      written.push(change(stored));
    },
    remove: async (id: string) => void done.push("remove " + id),
  };
};

test("the account first, then the sign-ins; a computer that goes is not waited for", async () => {
  const p = ports(["guest"]);
  await removePerson(data, "leo", p, "not saved");
  expect(p.done).toEqual(["remove leo", "out own", "off a", "save"]);
});

test("a sign-in that stays on the ship is to be pressed again, and their computers go all the same", async () => {
  const p = ports(["own"]);
  await expect(removePerson(data, "leo", p, "not saved")).rejects.toThrow("busy");
  expect(p.done).toEqual(["remove leo", "out guest", "off a"]);
});

test("the crew stored by then loses the person: a newer agent stays, and a computer goes though the record names no owner", async () => {
  const newer = agent("new", "guest", laptop);
  const machines = data.machines.map((m) => (m.id === laptop ? { ...m, ownerId: undefined } : m));
  const p = ports([], { ...data, machines, members: [...data.members, newer] });
  await removePerson(data, "leo", p, "not saved");
  const [crew] = p.written;
  expect(crew!.machines.map((m) => m.id)).toEqual(["local", other]);
  expect(crew!.subscriptions.map((s) => s.id)).toEqual(["kept"]);
  expect(crew!.members.find((m) => m.id === "new")).toMatchObject({ subscriptionId: undefined, machineId: undefined });
});

test("the button is on a person's card, not on the captain's", () => {
  const card = (id: string) => cardActions({ member: data.members.find((m) => m.id === id), terminal: true, chat: true, exclude: true });
  expect(card("leo")).toMatchObject({ exclude: true, terminal: false });
  expect(card("captain").exclude).toBe(false);
});

test("without an account a person stays in the list only while something is theirs", () => {
  const session = { user: { id: "captain", name: "Ivo", email: "ivo@example.test", owner: true }, members: [{ id: "captain", name: "Ivo", email: "ivo@example.test", owner: true }] };
  const people = (team: Directory) => mergePeople(team, session as never).members.filter((m) => m.kind === "human").map((m) => m.id);
  expect(people(data)).toEqual(["captain", "leo"]);
  expect(people(withoutPerson(data, "leo"))).toEqual(["captain"]);
});
