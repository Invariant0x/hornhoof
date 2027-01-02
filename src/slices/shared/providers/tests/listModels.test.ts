import { afterEach, expect, test, vi } from "vitest";
import { listModels, providerBackend } from "../ui/web/route";

afterEach(() => vi.unstubAllGlobals());

test("a disabled or profile-less connection offers no models and calls nothing", async () => {
  const fetchMock = vi.fn();
  vi.stubGlobal("fetch", fetchMock);
  const signal = new AbortController().signal;
  expect(await listModels("/x", { enabled: false, profileId: "p" }, signal)).toEqual([]);
  expect(await listModels("/x", { enabled: true }, signal)).toEqual([]);
  expect(fetchMock).not.toHaveBeenCalled();
});

test("models are read from the installation's API with the profile header", async () => {
  const fetchMock = vi.fn(async () => Response.json({ models: [{ id: "m" }] }));
  vi.stubGlobal("fetch", fetchMock);
  const models = await listModels("/api/base", { enabled: true, profileId: "p" }, new AbortController().signal);
  expect(models).toEqual([{ id: "m" }]);
  const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
  expect(url).toBe("/api/base/models");
  expect(new Headers(init.headers).get("X-Hornhoof-Profile")).toBe("p");
});

test("an odd reply is no models", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ models: "x" })));
  expect(await listModels("/api/b", { enabled: true, profileId: "p" }, new AbortController().signal)).toEqual([]);
});

test("the backend takes the machines address from the caller", () => {
  const backend = providerBackend("/api/m");
  const id = "a".repeat(64);
  expect(backend(id)).toBe(`/api/m/${id}/providers`);
  expect(() => backend("nope")).toThrow("Unknown installation");
  expect(backend("local")).toContain("providers");
});
