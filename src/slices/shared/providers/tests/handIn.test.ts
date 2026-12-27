import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import type { WorkItem } from "@contract";
import { retryHandIn } from "../ui/web/index";

// The owner takes a task's work in again (by the chosen task, no letter): POST /hand-in-again with {taskId, agentId},
// the agent whose turn gave the result (task.output.agentId, as assignments and fork-f07 say; not ownerIds[0]).
// The answer {handIn} is checked strictly; no assignee is refused before any request; the server's refusal stays an
// ApiError; an aborted request ends with the abort.

afterEach(() => {
  vi.unstubAllGlobals();
});

const task: WorkItem = {
  id: "task-7",
  title: "Fix",
  detail: "",
  ownerIds: ["ivan", "lara"],
  status: "active",
  output: { text: "done", agentId: "lara", at: 1 },
  handIn: { outcome: "refused", reason: "copy_has_work" },
};
const URL = "/api/shared/providers/hand-in-again";

function server(status: number, body: unknown) {
  const asked: { url: string; init: RequestInit | undefined }[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    asked.push({ url, init });
    return new Response(JSON.stringify(body), { status });
  });
  return asked;
}

test("the request: POST /hand-in-again with the task and its assignee, nothing else; the answer is handIn", async () => {
  const asked = server(200, { handIn: { outcome: "taken", commit: "abc1234" } });
  expect(await retryHandIn(task)).toEqual({ outcome: "taken", commit: "abc1234" });
  expect(asked).toHaveLength(1);
  expect(asked[0]?.url).toBe(URL);
  expect(asked[0]?.init?.method).toBe("POST");
  expect(JSON.parse(String(asked[0]?.init?.body))).toEqual({ taskId: "task-7", agentId: "lara" });
});

test("the answer is checked strictly: one of three outcomes, reason and commit strings; anything else fails", async () => {
  server(200, { handIn: { outcome: "refused", reason: "no_change", extra: 1 } });
  expect(await retryHandIn(task)).toEqual({ outcome: "refused", reason: "no_change" });
  server(200, { handIn: { outcome: "unchanged" } });
  expect(await retryHandIn(task)).toEqual({ outcome: "unchanged" });
  for (const bad of [
    { handIn: { outcome: "done" } },
    { handIn: { outcome: "taken", commit: 7 } },
    { handIn: { outcome: "refused", reason: null } },
    { handIn: "taken" },
    { outcome: "taken" },
    null,
  ]) {
    server(200, bad);
    await expect(retryHandIn(task), JSON.stringify(bad)).rejects.toThrow();
  }
});

test("no assignee: a refused promise with plain words and no request", async () => {
  const asked = server(200, { handIn: { outcome: "taken" } });
  const { output: _none, ...noOutput } = task;
  await expect(retryHandIn(noOutput)).rejects.toThrow(/assignee|исполнител|responsável/i);
  await expect(retryHandIn({ ...task, output: { text: "", agentId: " ", at: 1 } })).rejects.toThrow();
  expect(asked).toHaveLength(0);
});

test("a server refusal stays an ApiError with its status", async () => {
  server(409, { error: "Задача уже сдана" });
  const failure = await retryHandIn(task).catch((error: unknown) => error);
  expect(failure).toBeInstanceOf(ApiError);
  expect(failure instanceof ApiError && failure.status).toBe(409);
});

test("an aborted request ends with the abort, and the request carried the signal", async () => {
  const asked: AbortSignal[] = [];
  vi.stubGlobal("fetch", (_url: string, init?: RequestInit) => {
    const signal = init?.signal;
    if (signal) asked.push(signal);
    return new Promise<Response>((_resolve, reject) => {
      signal?.addEventListener("abort", () => reject(signal.reason), { once: true });
    });
  });
  const controller = new AbortController();
  const pending = retryHandIn(task, controller.signal);
  await Promise.resolve();
  controller.abort();
  await expect(pending).rejects.toThrow();
  expect(asked).toHaveLength(1);
  expect(asked[0]?.aborted).toBe(true);
});
