import { expect, it } from "vitest";
import executionSrc from "../ui/web/useExecution.ts?raw";

it("shows the task title, not the full instruction, as the display message of a task run", () => {
  expect(executionSrc).toContain("call(account, actor, message, [], task.title)");
});
