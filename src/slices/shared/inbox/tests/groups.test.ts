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

const line = (id: string, author: object, extra: object = {}) => ({ id, at: 1, body: `text ${id}`, status: "sent", ...author, ...extra });

test("the groups of the viewer by department id, with names and members", async () => {
  const seen = server([
    [200, { groups: [{ id: "eng", name: "Eng", leadId: "ada", members: ["ada", "bo"] }, { id: 7 }, { id: "ops", name: "Ops", members: [] }] }],
  ]);
  await expect(listGroups()).resolves.toEqual({ eng: { name: "Eng", members: ["ada", "bo"] }, ops: { name: "Ops", members: [] } });
  expect(seen).toEqual([{ method: "GET", url: "/api/shared/inbox/groups", body: undefined }]);
});

test("a group's lines come in the shape of the chat, a person always with the server's personId", async () => {
  const seen = server([
    [
      200,
      {
        messages: [
          line("g-0000000001", { who: "me" }),
          line("g-0000000002", { who: "agent", agentId: "ada" }, { status: "answered", replyTo: "g-0000000001" }),
          line("g-0000000003", { who: "person", personId: "eve", name: "Eve" }, { via: "telegram" }),
          line("g-0000000033", { who: "person", name: "Nobody" }),
          line("g-0000000004", { who: "robot" }),
          line("g-0000000005", { who: "agent", agentId: "bo" }, { status: "failed", body: "" }),
        ],
        more: false,
        waiting: [],
      },
    ],
  ]);
  await expect(loadGroup("eng")).resolves.toEqual([
    { who: "me", body: "text g-0000000001", id: "g-0000000001", at: 1 },
    { who: "agent", agentId: "ada", body: "text g-0000000002", id: "g-0000000002", at: 1 },
    { who: "person", personId: "eve", name: "Eve", body: "text g-0000000003", id: "g-0000000003", via: "telegram", at: 1 },
    { who: "agent", agentId: "bo", body: "The letter was taken off processing without a retry.", id: "g-0000000005", at: 1 },
  ]);
  expect(seen[0]?.url).toBe("/api/shared/inbox/groups/eng/messages");
});

test("a line from Slack keeps its via like one from Telegram, an unknown source has none", async () => {
  server([
    [
      200,
      {
        messages: [
          line("g-0000000011", { who: "person", personId: "oz", name: "Oz" }, { via: "slack" }),
          line("g-0000000012", { who: "person", personId: "eve", name: "Eve" }, { via: "telegram" }),
          line("g-0000000013", { who: "person", personId: "bo", name: "Bo" }, { via: "email" }),
        ],
        more: false,
        waiting: [],
      },
    ],
  ]);
  await expect(loadGroup("eng")).resolves.toEqual([
    { who: "person", personId: "oz", name: "Oz", body: "text g-0000000011", id: "g-0000000011", via: "slack", at: 1 },
    { who: "person", personId: "eve", name: "Eve", body: "text g-0000000012", id: "g-0000000012", via: "telegram", at: 1 },
    { who: "person", personId: "bo", name: "Bo", body: "text g-0000000013", id: "g-0000000013", at: 1 },
  ]);
});

test("sending is one POST that gives the saved line back; the answers are read later", async () => {
  const seen = server([[202, { message: line("g-0000000005", { who: "me" }), pending: ["ada", "bo"] }]]);
  await expect(sendGroup("eng", "hello", [], "c-1")).resolves.toEqual([{ who: "me", id: "g-0000000005", body: "text g-0000000005", at: 1 }]);
  expect(seen).toEqual([{ method: "POST", url: "/api/shared/inbox/groups/eng/messages", body: { text: "hello", clientId: "c-1" } }]);
});

test("the new lines are asked for after the last one, and a line that left the history gives the latest", async () => {
  const seen = server([
    [200, { messages: [line("g-0000000006", { who: "agent", agentId: "ada" })] }],
    [410, { error: "gone", code: "cursor_gone" }],
    [200, { messages: [] }],
  ]);
  await expect(loadGroup("eng", { after: "g-0000000005" })).resolves.toHaveLength(1);
  await expect(loadGroup("eng", { after: "g-0000000001" })).resolves.toEqual([]);
  expect(seen.map((s) => s.url)).toEqual([
    "/api/shared/inbox/groups/eng/messages?after=g-0000000005",
    "/api/shared/inbox/groups/eng/messages?after=g-0000000001",
    "/api/shared/inbox/groups/eng/messages",
  ]);
});

test("a refusal is an Error with the server's machine code", async () => {
  for (const [status, code] of [
    [403, "not_member"],
    [404, "not_found"],
    [423, "paused"],
    [409, "client_id_reused"],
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
    [200, { messages: [line("g-1", { who: "agent", agentId: "ada" })] }],
    [201, group],
  ]);
  expect((await listGroups())[CREW_GROUP_ID]?.name).toBe("Lounge");
  expect(await loadGroup(CREW_GROUP_ID)).toEqual([{ who: "agent", agentId: "ada", body: "text g-1", id: "g-1", at: 1 }]);
  expect(await createGroup(draft)).toEqual(group);
  expect(seen[1]?.url).toBe("/api/shared/inbox/groups/crew/messages");
  expect(seen[2]).toEqual({ method: "POST", url: "/api/shared/inbox/groups", body: draft });
});
