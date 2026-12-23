import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint } from "../ui/web/client";
import { words } from "../ui/web/wording";

// A repeat of a letter whose turn was given to a machine and never answered: 409 `outcome_unknown`. It is not
// "another request is in progress": waiting does not help, and the screen says what does.

afterEach(() => {
  vi.unstubAllGlobals();
});

async function refused(language: string, body: unknown) {
  const send = vi.fn(async () => new Response(JSON.stringify(body), { status: 409, headers: { "Content-Type": "application/json" } }));
  vi.stubGlobal("fetch", send);
  vi.stubGlobal("document", { documentElement: { lang: language } });
  const error = await chatAt(endpoint, "main", "hello", [], undefined, undefined, "mira", undefined, undefined, "letter-1").then(
    () => undefined,
    (caught: unknown) => caught,
  );
  if (!(error instanceof ApiError)) throw Error("the turn did not fail with the server's answer");
  return { error, requests: send.mock.calls.length };
}

const server = words.ru.outcomeUnknown;

test.each(["en", "ru", "pt-BR"] as const)("409 outcome_unknown is said in the words of %s, asked once", async (language) => {
  const { error, requests } = await refused(language, { error: server, code: "outcome_unknown" });
  expect(error.message).toBe(words[language].outcomeUnknown);
  expect(error.message).not.toBe(words[language].busy);
  expect(error.code).toBe("outcome_unknown");
  expect(requests).toBe(1);
});

test("the words name what to do, and a 409 with no code stays busy", async () => {
  expect(words.ru.outcomeUnknown).toBe(
    "Прошлый запрос мог быть выполнен и оплачен. Чтобы получить ответ, снимите письмо из очереди и отправьте заново — это может стоить ещё раз.",
  );
  const { error } = await refused("ru", { error: "Операция уже выполняется, повторите позже" });
  expect(error.message).toBe(words.ru.busy);
});
