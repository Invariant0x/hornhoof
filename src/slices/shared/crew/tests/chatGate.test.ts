import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { chatGate } from "../ui/web/chatGate";

const directory = {
  machines: [{ id: "local", name: "L", platform: "p", online: true }],
  subscriptions: [{ id: "s", name: "S", provider: "Codex", ownerId: "c", machineId: "local", profileId: "p", enabled: true }],
  members: [
    { id: "a", name: "a", role: "r", kind: "agent", subscriptionId: "s", machineId: "local" },
    { id: "b", name: "b", role: "r", kind: "agent" },
    { id: "h", name: "h", role: "r", kind: "human" },
  ] as Member[],
} as unknown as Directory;
const free = { paused: false, canLink: true };

test("a connected agent can be chatted with", () => {
  const gate = chatGate(directory, "a", free);
  expect(gate.ok && gate.actor.id).toBe("a");
});

test("a letter may go to an agent whose computer is off: it waits on the server", () => {
  const off = { ...directory, machines: directory.machines.map((m) => ({ ...m, online: false })) };
  expect(chatGate(off, "a", free).ok).toBe(true);
});

test("pause and access come first, then the agent's connection", () => {
  expect(chatGate(directory, "a", { paused: true, canLink: false })).toEqual({ ok: false, reason: "paused" });
  expect(chatGate(directory, "a", { paused: false, canLink: false })).toEqual({ ok: false, reason: "noAccess" });
  expect(chatGate(directory, "b", free)).toEqual({ ok: false, reason: "noSubscription" });
  for (const id of ["h", "nobody"]) expect(chatGate(directory, id, free)).toEqual({ ok: false, reason: "unavailable" });
});
