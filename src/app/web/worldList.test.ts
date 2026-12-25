import { afterEach, describe, expect, it, vi } from "vitest";
import { readWorld } from "./shell";

// Every answer of /api/features goes through the real api() helper; only fetch is replaced.
function answer(make: () => Promise<Response>) {
  vi.stubGlobal("fetch", vi.fn(make));
}
const json = (body: unknown, status = 200) =>
  Promise.resolve(new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));

afterEach(() => vi.unstubAllGlobals());

describe("whether a world is installed ends in a definite answer, never in waiting forever (P3)", () => {
  it("a list with a world slice: a world", async () => {
    answer(() => json([{ id: "shared/crew" }, { id: "directions/ship/flight" }]));
    expect(await readWorld()).toBe(true);
  });
  it("a list without one: no world", async () => {
    answer(() => json([{ id: "shared/crew" }]));
    expect(await readWorld()).toBe(false);
  });
  it("200 with an object instead of a list: no world, not unknown", async () => {
    answer(() => json({ features: [{ id: "directions/ship/flight" }] }));
    expect(await readWorld()).toBe(false);
  });
  it("200 with a body that is not JSON: no world", async () => {
    answer(() => Promise.resolve(new Response("<html>", { status: 200 })));
    expect(await readWorld()).toBe(false);
  });
  it("204 without a body: no world", async () => {
    answer(() => Promise.resolve(new Response(null, { status: 204 })));
    expect(await readWorld()).toBe(false);
  });
  it("a refusal (403, 404, 500): no world, the world is never assumed", async () => {
    for (const status of [403, 404, 500]) {
      answer(() => json({ error: "no" }, status));
      expect(await readWorld()).toBe(false);
    }
  });
  it("a network failure: no world", async () => {
    answer(() => Promise.reject(new TypeError("Failed to fetch")));
    expect(await readWorld()).toBe(false);
  });
});
