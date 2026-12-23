import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint, problem } from "../ui/web/client";

// What the client itself refuses, and a reply with nothing in it, are answers, not a missing connection: they are an
// ApiError with a status and the client's own words, so that a screen which reads "no answer came" from a plain Error
// does not say so of them. Only the network gone stays a plain Error.

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A turn through the real chatAt, in Russian, with this prompt, against this server. */
async function refused(prompt: string, answer: () => Promise<Response>) {
  const send = vi.fn(async (_url: string, _init: RequestInit) => answer());
  vi.stubGlobal("fetch", send);
  vi.stubGlobal("document", { documentElement: { lang: "ru" } });
  const error = await chatAt(endpoint, "main", prompt, [], undefined, undefined, "mira").then(
    () => undefined,
    (caught: unknown) => caught,
  );
  if (!(error instanceof Error)) throw Error("the turn did not fail");
  return { error, requests: send.mock.calls.length };
}

const reply = (text: string) => async () => new Response(JSON.stringify({ reply: text }), { status: 200 });

test("a message too long, a request too big and an empty reply are ApiErrors with their own words", async () => {
  for (const [prompt, answer, status, words, requests] of [
    ["я".repeat(24_001), reply("OK"), 400, "Введите сообщение до 24 000 символов.", 0],
    [
      "😀".repeat(20_000),
      reply("OK"),
      413,
      "Запрос превышает 65 536 байт. Сократите инструкции или приложенный контекст.",
      0,
    ],
    ["Привет", reply("   "), 502, "Провайдер вернул пустой ответ.", 1],
  ] as const) {
    const failed = await refused(prompt, answer);
    expect(failed.error, words).toBeInstanceOf(ApiError);
    expect({ status: (failed.error as ApiError).status, message: failed.error.message, requests: failed.requests }).toEqual({
      status,
      message: words,
      requests,
    });
    // What a screen shows of it is the same words, not the general ones of its status.
    expect(problem(failed.error)).toBe(words);
  }
});

test("the network gone is no answer: a plain Error", async () => {
  const failed = await refused("Привет", async () => {
    throw new TypeError("fetch failed");
  });
  expect(failed.error).not.toBeInstanceOf(ApiError);
  expect(failed.error.message).toBe("Нет связи с локальным сервером.");
});
