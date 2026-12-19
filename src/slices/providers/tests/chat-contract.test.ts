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
      "/api/workspace/providers",
      "main",
      "Hello",
      [{ role: "user", text: "a" }],
      { model: "sonnet", effort: "high" },
      undefined,
      "mira",
      "Hi",
      { type: "object", properties: {}, required: [], additionalProperties: false } as never,
      "mission_ca5cfae3b7db222f",
    );
    const body = JSON.parse(String(send.mock.calls[0]![1].body));
    expect(Object.keys(body).sort()).toEqual([...chatRequest.fields].sort());
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a request id longer than the contract limit is not sent", async () => {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })));
  vi.stubGlobal("fetch", send);
  try {
    await chatAt("/api/workspace/providers", "main", "Hello", [], undefined, undefined, undefined, undefined, undefined, "x".repeat(chatRequest.requestIdMax + 1));
    expect(JSON.parse(String(send.mock.calls[0]![1].body))).not.toHaveProperty("requestId");
  } finally {
    vi.unstubAllGlobals();
  }
});
