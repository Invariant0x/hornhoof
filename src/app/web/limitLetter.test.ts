import { afterEach, expect, test, vi } from "vitest";
import { createInbox } from "../../slices/shared/inbox/ui/web/delivery";
import { fakeInbox, makeDirectory } from "../../slices/shared/inbox/tests/fakeServer";
import { chatTurnAt } from "../../slices/shared/providers/ui/web";
import { endpoint } from "../../slices/shared/providers/ui/web/client";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("F45: the server's refusal at the threshold, through the real chat client, leaves the letter waiting", async () => {
  vi.useFakeTimers();
  const { boxes, handle } = fakeInbox();
  let chats = 0;
  vi.stubGlobal("fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    if (!String(input).endsWith("/chat")) return handle(input, init);
    chats += 1;
    const [status, body] =
      chats === 1
        ? [429, { error: "Порог подписки для проекта достигнут", code: "subscription_cap" }]
        : [200, { reply: "done" }];
    return new Response(JSON.stringify(body), { status });
  });
  const inbox = createInbox({
    directory: () => makeDirectory(),
    ask: async (_id, entry) => (await chatTurnAt(endpoint, "p1", entry)).text,
  });
  let answered: string | undefined;
  void inbox.deliver({ hasOverride: true, id: "l-1", recipientId: "nav", entry: "Go", history: [] }).then((text) => (answered = text));
  await vi.advanceTimersByTimeAsync(1000);
  expect(boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending");
  await vi.advanceTimersByTimeAsync(60_000);
  expect(answered).toBe("done");
  expect(chats).toBe(2);
  inbox.dispose();
});
