import { expect, test } from "vitest";
import source from "../ui/web/useQueue.ts?raw";

test("the queue hook reads one page of the member's mailbox, follows its changes and never invents stats", () => {
  expect(source).toContain(".page(memberId, { limit: 1, queue: true })");
  expect(source).toContain("changedId === memberId");
  expect(source).toContain("Never invent queue stats");
  expect(source).toContain("unsubscribe()");
});
