import { expect, test, vi } from "vitest";
import { chatAt } from "../ui/web/client";
import chatRequest from "../contract/chat-request.json";

// The same file the lender's validation (machines/logic/delegation.rs) reads: the client sends exactly these fields.
test("a chat body with every option carries exactly the fields of the shared contract", async () => {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })));
  vi.stubGlobal("fetch", send);
  vi.stubGlobal("document", { documentElement: { lang: "en" } });
  try {
    await chatAt(
      "/api/shared/providers",
      "main",
      "Hello",
      [{ role: "user", text: "a" }],
      { model: "sonnet", effort: "high" },
      undefined,
      "mira",
      "Hi",
      "mission_ca5cfae3b7db222f",
    );
    const body = JSON.parse(String(send.mock.calls[0]![1].body));
    // The server still takes a reply grammar; no screen asks for one.
    // The server alone names `line`, for a letter that is not a person's, and a task with its turn.
    const sent = chatRequest.fields.filter((field) => !["responseSchema", "line", "taskId", "taskTurn"].includes(field));
    expect(Object.keys(body).sort()).toEqual(sent.sort());
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a request id that is not valid fails before any request; a valid one goes in the body exactly", async () => {
  // A paid turn without its id has no guard against being asked twice: never sent silently without it.
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })));
  vi.stubGlobal("fetch", send);
  try {
    const turn = (requestId: string) =>
      chatAt("/api/shared/providers", "main", "Hello", [], undefined, undefined, undefined, undefined, requestId);
    for (const bad of ["x".repeat(chatRequest.requestIdMax + 1), "mission\u0007", "mission\u007f", ""])
      await expect(turn(bad), JSON.stringify(bad)).rejects.toThrow();
    expect(send).not.toHaveBeenCalled();
    const longest = "m".repeat(chatRequest.requestIdMax);
    await turn(longest);
    expect(send).toHaveBeenCalledTimes(1);
    expect(JSON.parse(String(send.mock.calls[0]![1].body)).requestId).toBe(longest);
  } finally {
    vi.unstubAllGlobals();
  }
});
