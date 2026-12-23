import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { taskCopyTools } from "./TaskCopyTools";
import { taskHead } from "./taskCopies";
import previewSrc from "./preview.tsx?raw";

// F91: what the host learns of a task copy, over the existing owner routes; never an exception, since a
// missing copy, an older build or the network must not fail its caller.
const answer = (status: number, body: unknown) =>
  vi.fn(async (_url: string, _init?: RequestInit) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));

afterEach(() => vi.unstubAllGlobals());

describe("F91 host: the task copy", () => {
  it("the head is the copy's status.head, asked by the task id", async () => {
    const fetch = answer(200, { revision: 3, copy: {}, status: { head: "a1b2c3" } });
    vi.stubGlobal("fetch", fetch);
    expect(await taskHead("t 1/x")).toBe("a1b2c3");
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(fetch).toHaveBeenCalledWith("/api/shared/task-copies/t%201%2Fx", expect.anything());
  });

  it("no head, no copy, no route or no network: undefined, never a throw", async () => {
    vi.stubGlobal("fetch", answer(200, { revision: 1, copy: {}, status: { head: "" } }));
    expect(await taskHead("t1")).toBeUndefined();
    vi.stubGlobal("fetch", answer(404, { error: "no copy", code: "not_found" }));
    expect(await taskHead("t1")).toBeUndefined();
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
    expect(await taskHead("t1")).toBeUndefined();
  });

});

it("the local task has one closed control, keyed by its own id, with no dialog or id entry", () => {
  const task = { id: "t1", title: "Card", detail: "", status: "active" as const, ownerIds: ["lee"] };
  const tool = taskCopyTools(task, true);
  expect(tool.key).toBe("t1");
  expect(tool.props).toEqual({ taskId: "t1", locked: true });
  const html = renderToStaticMarkup(createElement(LocaleProvider, { initial: "ru", children: tool }));
  expect(html).toContain("Рабочая копия");
  expect(html).toContain('aria-expanded="false"');
  expect(html).not.toMatch(/<(?:dialog|input|form)\b/);
  expect(previewSrc).toContain("copyTools={canLink ? taskCopyTools : undefined}");
});
