import { expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { endpoint, request } from "../ui/web/client";
import { wording } from "../ui/web/wording";

// F46 read-busy: a 409 the server marks `code: "busy"` (a sign-in or profile change under way) reaches the card
// with its code; the text is still the localised one.
function answer(status: number, body: unknown) {
  return vi.fn(async () => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));
}

test("409 busy keeps its machine code through request", async () => {
  try {
    vi.stubGlobal(
      "fetch",
      answer(409, { error: "Операция уже выполняется, повторите позже", code: "busy" }),
    );
    const error = await request(endpoint + "/models").then(
      () => undefined,
      (e: unknown) => e,
    );
    expect(error).toBeInstanceOf(ApiError);
    const refused = error as ApiError;
    expect([refused.status, refused.code]).toEqual([409, "busy"]);
    expect(refused.message).toBe(wording().busy);
  } finally {
    vi.unstubAllGlobals();
  }
});
