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
      { type: "object", properties: {}, required: [], additionalProperties: false } as never,
      "mission_ca5cfae3b7db222f",
      "task-1",
      "review",
    );
    const body = JSON.parse(String(send.mock.calls[0]![1].body));
    expect(Object.keys(body).sort()).toEqual([...chatRequest.fields].sort());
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
      chatAt("/api/shared/providers", "main", "Hello", [], undefined, undefined, undefined, undefined, undefined, requestId);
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

test("a task is named only with the agent who takes the turn, and only as a short plain id", async () => {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })));
  vi.stubGlobal("fetch", send);
  try {
    const turn = (agent: string | undefined, task: string) =>
      chatAt("/api/shared/providers", "main", "Hello", [], undefined, undefined, agent, undefined, undefined, undefined, task);
    await expect(turn(undefined, "t-1")).rejects.toThrow();
    await expect(turn("mira", "")).rejects.toThrow();
    await expect(turn("mira", "x".repeat(101))).rejects.toThrow();
    await expect(turn("mira", "t\u00071")).rejects.toThrow();
    expect(send).not.toHaveBeenCalled();
    await turn("mira", "t-1");
    expect(JSON.parse(String(send.mock.calls.at(0)?.[1].body)).taskId).toBe("t-1");
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a turn on a task says whether it is the work or the review, and only with its task", async () => {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })));
  vi.stubGlobal("fetch", send);
  try {
    const turn = (task: string | undefined, kind: "work" | "review") =>
      chatAt("/api/shared/providers", "main", "Hello", [], undefined, undefined, "rita", undefined, undefined, undefined, task, kind);
    await expect(turn(undefined, "review")).rejects.toThrow();
    expect(send).not.toHaveBeenCalled();
    await turn("t-1", "review");
    expect(JSON.parse(String(send.mock.calls.at(0)?.[1].body)).taskTurn).toBe("review");
    await turn("t-1", "work");
    expect(JSON.parse(String(send.mock.calls.at(1)?.[1].body)).taskTurn).toBe("work");
  } finally {
    vi.unstubAllGlobals();
  }
});
