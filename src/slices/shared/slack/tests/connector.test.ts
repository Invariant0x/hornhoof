import { afterEach, beforeEach, expect, test, vi } from "vitest";

// A hook is run here without a page: one value is kept, an effect runs once, and its cleanup is remembered.
const hooks = vi.hoisted(() => {
  const kept: { held: unknown; ran: boolean; cleanup: (() => void) | undefined } = {
    held: undefined,
    ran: false,
    cleanup: undefined,
  };
  return kept;
});

vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: () => [
    hooks.held,
    (value: unknown) => {
      hooks.held = value;
    },
  ],
  useEffect: (effect: () => undefined | (() => void)) => {
    if (hooks.ran) return;
    hooks.ran = true;
    hooks.cleanup = effect();
  },
  useContext: () => ({ language: "en", setLanguage: () => {} }),
}));

import { useConnector } from "../ui/web/connector";

const working = { ready: true, status: "running", sending: true, app: { team: "Acme", botName: "Horn", url: "" }, link: { state: "none" } };

const answer = (status: number, body: unknown) => new Response(JSON.stringify(body), { status });
const settle = () => vi.advanceTimersByTimeAsync(0);
const render = () => useConnector({ open: () => {} });

beforeEach(() => {
  hooks.held = undefined;
  hooks.ran = false;
  vi.useFakeTimers();
});

afterEach(() => {
  hooks.cleanup?.();
  hooks.cleanup = undefined;
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a refusal of GET / gives no connector", async () => {
  vi.stubGlobal("fetch", async () => answer(403, { error: "forbidden", code: "forbidden" }));
  expect(render()).toBeUndefined();
  await settle();
  expect(render()).toBeUndefined();
});

test("a working answer gives the connector, and a refusal after it takes it away again", async () => {
  const replies = [answer(200, working), answer(403, { error: "forbidden", code: "forbidden" })];
  vi.stubGlobal("fetch", async () => replies.shift() ?? answer(403, {}));
  expect(render()).toBeUndefined();
  await settle();
  expect(render()?.state).toBe("ready");
  await vi.advanceTimersByTimeAsync(30_000);
  expect(render()).toBeUndefined();
});

const owner = { ...working, ready: false, status: "idle", sending: false, app: null, admin: { tokenStored: false, privateStorage: true, links: [], channels: [], stuck: { incoming: 0, outgoing: 0 }, refused: [] } };

test("the answer of the owner without an app gives the setup button, and a refusal after it takes it away", async () => {
  const replies = [answer(200, owner), answer(403, { error: "forbidden", code: "external_address" })];
  vi.stubGlobal("fetch", async () => replies.shift() ?? answer(403, {}));
  expect(render()).toBeUndefined();
  await settle();
  expect(render()?.state).toBe("setup");
  await vi.advanceTimersByTimeAsync(30_000);
  expect(render()).toBeUndefined();
});

test("a 403 for an external address gives no connector at all", async () => {
  vi.stubGlobal("fetch", async () => answer(403, { error: "forbidden", code: "external_address" }));
  expect(render()).toBeUndefined();
  await settle();
  expect(render()).toBeUndefined();
});
