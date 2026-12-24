import { expect, test, vi } from "vitest";
import { runTask } from "../ui/web";

test("«Запустить» only asks the server for the task's letter, with the remark when the result is returned", async () => {
  const fetchMock = vi.fn(async () => new Response(null, { status: 204 }));
  vi.stubGlobal("fetch", fetchMock);
  await runTask("t 1", "dev", "Add the dates");
  const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
  expect(url).toBe("/api/shared/task-turns/t%201/run");
  expect([init.method, init.body]).toEqual(["POST", JSON.stringify({ agentId: "dev", remark: "Add the dates" })]);
  vi.unstubAllGlobals();
});
