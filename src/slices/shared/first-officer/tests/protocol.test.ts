import { expect, test, vi } from "vitest";
import { discuss } from "../ui/web/mission";
import type { Line } from "../ui/web/protocol";

test("the profile goes to the model as it is", async () => {
  const profile = "Identity: Nova.\nAnswer warmly.";
  const send = vi.fn(async (_prompt: string, _history: readonly Line[], _display: string) => "Расскажите подробнее.");
  const chat = await discuss({ kind: "main" }, "Привет", send, profile, "ru");
  expect(chat.message).toBe("Расскажите подробнее.");
  expect(send.mock.calls[0]![0]).toContain(profile);
});
