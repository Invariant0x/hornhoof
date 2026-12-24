import { afterEach, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { writeToOwnAgent } from "../ui/web/ownTalk";

afterEach(() => vi.unstubAllGlobals());

const directory = {
  members: [{ id: "nils", name: "Nils", role: "Designer", kind: "agent", subscriptionId: "s", machineId: "local" }],
  subscriptions: [{ id: "s", name: "Own", provider: "Claude", ownerId: "olga", machineId: "local", profileId: "p", enabled: true }],
  machines: [{ id: "local", name: "Ship", platform: "Linux", online: true }],
} as unknown as Directory;

it("a member's letter goes by send alone, and its answer is asked until it is there", async () => {
  const asked: string[] = [];
  const states = [{ deliveryState: "claimed" }, { deliveryState: "completed", responseText: "Done." }];
  vi.stubGlobal("fetch", vi.fn(async (input: string, init?: RequestInit) => {
    asked.push((init?.method ?? "GET") + " " + String(input).replace(/^.*\/inbox\//, ""));
    const body = init?.method === "POST" ? {} : states.shift();
    return new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });
  }));
  const marks: string[] = [];
  await expect(writeToOwnAgent(directory, "nils", "Hello", "r1", (r) => marks.push(r), 0)).resolves.toBe("Done.");
  expect(asked).toEqual(["POST nils/send", "GET nils/letters/r1", "GET nils/letters/r1"]);
  expect(marks).toEqual(["deferred", "read"]);
});

it("a taken letter is asked again after a lost network or a 502, and a refusal ends the wait", async () => {
  const answers = [
    () => Promise.reject(new TypeError("offline")),
    () => new Response("{}", { status: 502 }),
    () => new Response(JSON.stringify({ deliveryState: "completed", responseText: "Done." })),
    () => new Response("{}", { status: 403 }),
  ];
  vi.stubGlobal("fetch", vi.fn(async (_: string, init?: RequestInit) =>
    init?.method === "POST" ? new Response("{}") : answers.shift()!()));
  await expect(writeToOwnAgent(directory, "nils", "Hello", "r2", undefined, 0)).resolves.toBe("Done.");
  await expect(writeToOwnAgent(directory, "nils", "Hello", "r3", undefined, 0)).rejects.toThrow();
});

it("a letter given up is waited for no more, and a blocked one still is", async () => {
  const states = [{ deliveryState: "blocked" }, { deliveryState: "abandoned" }];
  vi.stubGlobal("fetch", vi.fn(async (_: string, init?: RequestInit) =>
    new Response(JSON.stringify(init?.method === "POST" ? {} : states.shift()))));
  await expect(writeToOwnAgent(directory, "nils", "Hello", "r4", undefined, 0)).rejects.toThrow("abandoned");
  expect(states).toEqual([]);
});
