import { afterEach, expect, test, vi } from "vitest";
import { createGroup, listGroups, loadGroup, sendGroup } from "../ui/web/index";
import { CREW_GROUP_ID } from "../ui/web/groups";

afterEach(() => vi.unstubAllGlobals());

type Seen = { method: string; url: string; body: unknown };

/** A stand-in server: answers in order and remembers what was asked. */
function server(answers: Array<[number, unknown]>): Seen[] {
  const seen: Seen[] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit = {}) => {
    seen.push({ method: init.method ?? "GET", url, body: typeof init.body === "string" ? JSON.parse(init.body) : undefined });
    const [status, body] = answers.shift() ?? [500, { error: "no more answers", code: "test" }];
    return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
  });
  return seen;
}

const line = (id: string, kind: string, from: string, extra: object = {}) =>
  ({ id, from: { kind, id: from, name: from.toUpperCase() }, to: ["group:eng"], text: `text ${id}`, at: 1, read: true, ...extra });

test("the groups of the viewer by department id, with names and members", async () => {
  const seen = server([
    [200, { groups: [{ id: "eng", name: "Eng", leadId: "ada", members: ["ada", "bo"] }, { id: 7 }, { id: "ops", name: "Ops", members: [] }] }],
  ]);
  await expect(listGroups()).resolves.toEqual({ eng: { name: "Eng", members: ["ada", "bo"] }, ops: { name: "Ops", members: [] } });
  expect(seen).toEqual([{ method: "GET", url: "/api/shared/inbox/groups", body: undefined }]);
});

test("a group's letters come in the shape of the chat: mine, an agent's, another person's with their source", async () => {
  const seen = server([
    [200, { letters: [line("g-1", "person", "u"), line("g-2", "agent", "ada"), line("g-3", "person", "eve", { via: "telegram" }), line("g-4", "person", "oz", { via: "app" }), line("g-5", "person", "u", { to: ["group:eng", "ada"] })], more: false }],
  ]);
  await expect(loadGroup("eng", "u")).resolves.toEqual([
    { who: "me", body: "text g-1", id: "g-1", at: 1, toAll: true },
    { who: "agent", agentId: "ada", body: "text g-2", id: "g-2", at: 1 },
    { who: "person", personId: "eve", name: "EVE", body: "text g-3", id: "g-3", via: "telegram", at: 1 },
    { who: "person", personId: "oz", name: "OZ", body: "text g-4", id: "g-4", at: 1 },
    { who: "me", body: "text g-5", id: "g-5", at: 1 },
  ]);
  expect(seen[0]?.url).toBe("/api/shared/inbox/letters?with=group%3Aeng&limit=20");
});

test("sending is one POST to the group that gives the saved letter back; the answers are read later", async () => {
  const seen = server([[200, { letter: line("g-5", "person", "u") }]]);
  await expect(sendGroup("eng", "hello", [], "c-1")).resolves.toEqual({ id: "g-5", at: 1, toAll: true });
  expect(seen).toEqual([{ method: "POST", url: "/api/shared/inbox/send", body: { id: "c-1", to: ["group:eng"], text: "hello" } }]);
});

test("a refusal is an Error with the server's machine code", async () => {
  for (const [status, code] of [
    [403, "not_member"],
    [404, "not_found"],
    [423, "paused"],
    [409, "used_id"],
  ] satisfies Array<[number, string]>) {
    server([[status, { error: "text for a person", code }]]);
    await expect(sendGroup("eng", "hi", [], "c-4")).rejects.toMatchObject({ message: code, code });
    server([[status, { error: "text for a person", code }]]);
    await expect(loadGroup("eng")).rejects.toMatchObject({ message: code, code });
  }
});

test("the lounge is a regular conversation and a selection creates a group without a department", async () => {
  const draft = { name: "Flight", members: ["ada"], departmentIds: ["dept-1"] };
  const group = { id: "room-a", name: draft.name, members: ["ada", "mira"] };
  const seen = server([
    [200, { groups: [{ id: "crew", name: "Курилка", members: ["ada", "mira"] }] }],
    [200, { letters: [line("g-1", "agent", "ada")], more: false }],
    [201, group],
  ]);
  expect((await listGroups())[CREW_GROUP_ID]?.name).toBe("Lounge");
  expect(await loadGroup(CREW_GROUP_ID)).toEqual([{ who: "agent", agentId: "ada", body: "text g-1", id: "g-1", at: 1 }]);
  expect(await createGroup(draft)).toEqual(group);
  expect(seen[1]?.url).toBe("/api/shared/inbox/letters?with=group%3Acrew&limit=20");
  expect(seen[2]).toEqual({ method: "POST", url: "/api/shared/inbox/groups", body: draft });
});
