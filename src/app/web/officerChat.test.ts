import { afterEach, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { loadChatOf } from "./officerChat";

const directory: Directory = {
  members: [
    { id: "kai", kind: "agent", name: "Kai", role: "Engineer" },
    { id: "gone", kind: "agent", name: "Gone", role: "Engineer", excluded: { by: "captain", at: 1 } },
  ],
  subscriptions: [],
  machines: [],
};

afterEach(() => vi.unstubAllGlobals());

it("shows the talk as the server has it: the agent's letters, the person's with the clock until read", async () => {
  const letter = (id: string, kind: string, from: string, read: boolean) => ({ id, from: { kind, id: from, name: from }, to: "kai", text: id, at: 1, read });
  const asked: string[] = [];
  vi.stubGlobal("fetch", async (url: string) => {
    asked.push(url);
    return new Response(JSON.stringify({ letters: [letter("a", "person", "u", true), letter("b", "agent", "kai", false), letter("c", "person", "u", false)], more: false }));
  });
  expect(await loadChatOf("kai", directory, true)).toEqual([
    { who: "me", body: "a", id: "a", at: 1, receipt: "read" },
    { who: "mira", body: "b", id: "b", at: 1 },
    { who: "me", body: "c", id: "c", at: 1, receipt: "deferred" },
  ]);
  expect(asked).toEqual(["/api/shared/inbox/letters?with=kai&limit=20"]);
});

it("asks nothing for a person who is not signed in and for an agent who left", async () => {
  vi.stubGlobal("fetch", async () => {
    throw new Error("asked");
  });
  expect(await loadChatOf("kai", directory, false)).toEqual([]);
  expect(await loadChatOf("gone", directory, true)).toEqual([]);
});
