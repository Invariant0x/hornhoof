import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import { LIFE_ENDPOINT, useLife } from "../ui/web/useLife";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("the mounted world's page keeps saying that it looks, and a hidden one is silent", async () => {
  vi.useFakeTimers();
  let looks = 0;
  let runtimeCalls = 0;
  vi.stubGlobal("fetch", (path: string) => {
    if (path === LIFE_ENDPOINT) looks += 1;
    if (path === `${LIFE_ENDPOINT}/runtime`) runtimeCalls += 1;
    const runtime = JSON.stringify({ enabled: true, ready: true, version: "ab" });
    return Promise.resolve(path === LIFE_ENDPOINT ? new Response(null, { status: 204 }) : new Response(runtime));
  });
  const listeners = new Set<() => void>();
  const turned = () => listeners.forEach((listener) => listener());
  const page = {
    nodeType: 9,
    hidden: false,
    addEventListener: (name: string, listener: () => void) => {
      if (name === "visibilitychange") listeners.add(listener);
    },
    removeEventListener: (name: string, listener: () => void) => {
      if (name === "visibilitychange") listeners.delete(listener);
    },
  };
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", { HTMLIFrameElement: class {}, setTimeout, clearTimeout });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot({ nodeType: 1, nodeName: "DIV", tagName: "DIV", namespaceURI: "http://www.w3.org/1999/xhtml", ownerDocument: page, addEventListener() {} } as unknown as Element);
  function Bridge() {
    useLife(true, true);
    return null;
  }
  await act(async () => root.render(createElement(Bridge)));
  await act(() => vi.advanceTimersByTimeAsync(6_000));
  expect(looks).toBeGreaterThan(2);
  expect(runtimeCalls).toBeGreaterThan(1);
  page.hidden = true;
  turned();
  const seen = looks;
  const seenRuntime = runtimeCalls;
  await act(() => vi.advanceTimersByTimeAsync(6_000));
  expect(looks).toBe(seen);
  expect(runtimeCalls).toBe(seenRuntime);
  await act(async () => root.unmount());
});
