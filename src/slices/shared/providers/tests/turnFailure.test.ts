import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint } from "../ui/web/client";

// A turn that failed for the owner to act on says why: 502 {error, reason: "limit" | "sign_in"}. The screen says
// it in its own words. A 502 without a reason is the provider unavailable, as before; any other reason, and any
// other status, goes on as it was.

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A turn through the real chatAt, in Russian, against a server that answers once with this. */
async function failedTurn(status: number, body: object) {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal("fetch", send);
  vi.stubGlobal("document", { documentElement: { lang: "ru" } });
  const error = await chatAt(endpoint, "main", "Hello", [], undefined, undefined, "mira").then(
    () => undefined,
    (caught: unknown) => caught,
  );
  if (!(error instanceof ApiError)) throw Error("the turn did not fail with an ApiError");
  return { message: error.message, status: error.status, reason: error.reason, requests: send.mock.calls.length };
}

test("a limit and a refused sign-in of a failed turn are said in their own words", async () => {
  for (const [reason, said] of [
    ["limit", "Лимит запросов исчерпан. Попробуйте позже."],
    ["sign_in", "Вход больше не действует. Подключите профиль заново."],
  ] as const) {
    const failed = await failedTurn(502, { error: "OpenCode unavailable", reason });
    expect(failed).toEqual({ message: said, status: 502, reason, requests: 1 });
  }
});

test("a 502 with no reason is the provider unavailable; another reason or status goes on as it was", async () => {
  const plain = await failedTurn(502, { error: "OpenCode unavailable" });
  expect(plain.message).toBe("Провайдер недоступен. Проверьте клиент на выбранной машине и подключение.");
  for (const [status, reason] of [
    [502, "other"],
    [409, "no_copy"],
    [409, "limit"],
  ] as const) {
    const failed = await failedTurn(status, { error: "Слова сервера", reason });
    expect(failed, `${status} ${reason}`).toEqual({ message: "Слова сервера", status, reason, requests: 1 });
  }
});
