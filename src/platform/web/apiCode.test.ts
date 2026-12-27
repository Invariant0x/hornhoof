import { expect, it, vi } from "vitest";
import { api, apiCode, ApiError } from "./api";

it("uses the structured public code even with translated messages, without keeping a raw response", async () => {
  vi.stubGlobal("fetch", async () => Response.json({
    error: "Состояние обновилось", code: "revision_conflict", detail: "private",
  }, { status: 409 }));
  try {
    const response = await api<void>("/api/check").catch((error: unknown) => error);
    expect(response).toBeInstanceOf(ApiError);
    expect(apiCode(response)).toBe("revision_conflict");
    expect(response).not.toHaveProperty("body");
    expect(response).not.toHaveProperty("detail");
  } finally {
    vi.unstubAllGlobals();
  }
  expect(apiCode({ body: { code: "denied" } })).toBe("denied");
  expect(apiCode({ body: { code: 403 } })).toBeUndefined();
  expect(apiCode(new ApiError(409, "stale"))).toBeUndefined();
});
