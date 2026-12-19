import { afterEach, expect, it, vi } from "vitest";
import { allowStorageWrites, apiWrite, ApiError } from "./api";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const answers = (...statuses: number[]) => {
  const calls: string[] = [];
  vi.stubGlobal("fetch", async (url: string) => {
    calls.push(url);
    const status = statuses.shift() ?? 200;
    return new Response(JSON.stringify(status === 200 ? { ok: true } : { error: "full" }), { status });
  });
  return calls;
};

it("retries a full-disk write only at the addresses the host allowed", async () => {
  vi.useFakeTimers();
  allowStorageWrites(/^\/api\/things\/[\w-]+\/state$/);
  const calls = answers(507, 200);
  const done = apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await done).toEqual({ ok: true });
  expect(calls).toHaveLength(2);
});

it("fails at once at an address the host did not allow, and when nothing is allowed", async () => {
  allowStorageWrites(/^\/api\/things\/[\w-]+\/state$/);
  const calls = answers(507);
  await expect(apiWrite("/api/other/state", { method: "PUT", body: "{}" })).rejects.toBeInstanceOf(ApiError);
  expect(calls).toHaveLength(1);
  allowStorageWrites(/^$/);
});

it("retries JSON POST/PUT writes for departments and project-tools on 507, never GET or bodyless DELETE", async () => {
  vi.useFakeTimers();
  allowStorageWrites(
    /^\/api\/(workspace\/departments(?:\/[^?#]+)?|workspace\/project-tools(?:\/[^?#]+)?)$/,
  );

  const postCalls = answers(507, 200);
  const postDone = apiWrite("/api/workspace/departments", { method: "POST", body: JSON.stringify({ expectedRevision: 0 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await postDone).toEqual({ ok: true });
  expect(postCalls).toHaveLength(2);

  const putCalls = answers(507, 200);
  const putDone = apiWrite("/api/workspace/departments/d1", { method: "PUT", body: JSON.stringify({ expectedRevision: 1 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await putDone).toEqual({ ok: true });
  expect(putCalls).toHaveLength(2);

  const toolCalls = answers(507, 200);
  const toolDone = apiWrite("/api/workspace/project-tools/t1/disable", { method: "POST", body: JSON.stringify({ expectedRevision: 2 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await toolDone).toEqual({ ok: true });
  expect(toolCalls).toHaveLength(2);

  const getCalls = answers(507);
  await expect(apiWrite("/api/workspace/departments", { method: "GET" })).rejects.toBeInstanceOf(ApiError);
  expect(getCalls).toHaveLength(1);

  const delCalls = answers(507);
  await expect(apiWrite("/api/workspace/departments/d1?expectedRevision=1", { method: "DELETE" })).rejects.toBeInstanceOf(ApiError);
  expect(delCalls).toHaveLength(1);

  allowStorageWrites(/^$/);
});
