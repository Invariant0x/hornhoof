import { expect, it } from "vitest";
import deliverySrc from "../ui/web/hostInbox.ts?raw";

it("keeps the meeting dedupe id stable and the display message clean user/task text", () => {
  expect(deliverySrc).toContain("id: `meeting_${message.id}`");
  expect(deliverySrc).toContain(
    "current.execution.call(sub, actor, override.prompt, history, entry, signal, override.responseSchema, letter?.requestId)",
  );
  expect(deliverySrc).toContain("entry: params.visible");
});
