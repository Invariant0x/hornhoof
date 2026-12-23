import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { errorCode } from "#api";
import { parseCode, parseOverview } from "../ui/web/client";
import { errorText, words } from "../ui/web/copy";
import View, { TelegramLink } from "../ui/web/view";

afterEach(() => vi.unstubAllGlobals());

const owner = {
  ready: true,
  status: "running",
  bot: { username: "hornbot" },
  link: { state: "pending", telegramId: 501, telegramName: "Eve", expiresAt: 1 },
  admin: {
    tokenStored: true,
    links: [{ memberId: "eve", name: "Eve", telegramId: 501, linkedAt: 1 }],
    groups: [{ chatId: "-100", title: "Eng", topics: 2, blocked: "topic_gone" }],
    moved: false,
    lacking: null,
    stuck: { incoming: 1, outgoing: 2 },
  },
};

test("the overview is checked before anything is shown", () => {
  const view = parseOverview(owner);
  expect(view.link).toEqual({ state: "pending", telegramId: 501, telegramName: "Eve", telegramUsername: "", expiresAt: 1 });
  expect(words.ru.confirmNamed("Мира", "mira")).toBe("Подтвердить Telegram Мира, @mira");
  expect(view.admin?.groups[0]?.blocked).toBe("topic_gone");
  expect(parseOverview({ ready: false, status: "idle", bot: null, link: { state: "none" } }).admin).toBeUndefined();
  expect(() => parseOverview({ ready: "yes", status: "idle", link: { state: "none" } })).toThrow();
  expect(() => parseOverview({ ready: true, status: "idle", link: { state: "linked" } })).toThrow();
});

test("a deep link only leads to t.me over https", () => {
  expect(parseCode({ code: "abc", expiresAt: 1, deepLink: "https://t.me/hornbot?start=abc" }).deepLink).toBe(
    "https://t.me/hornbot?start=abc",
  );
  expect(() => parseCode({ code: "abc", expiresAt: 1, deepLink: "https://evil.example/?start=abc" })).toThrow();
  expect(() => parseCode({ code: "abc", expiresAt: 1, deepLink: "http://t.me/x" })).toThrow();
});

test("machine codes become words in every language and unknown text is not shown", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const t = words[language];
    expect(Object.keys(t.errors).sort()).toEqual(Object.keys(words.en.errors).sort());
    expect(errorText(t, "topic_gone")).toBe(t.errors.topic_gone);
    expect(errorText(t, "something_new")).toBe(t.errors.failed);
  }
  expect(errorCode(new Error("not_forum"))).toBe("not_forum");
  expect(errorCode(new Error("Запрос отклонён. Проверьте доступ."))).toBe("failed");
});

test("the panel renders the link button and the owner setup without the token", () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View endpoint="/api/shared/telegram" />
    </LocaleProvider>,
  );
  expect(html).toContain("Telegram");
  expect(html).not.toContain("Загрузка");
  const compact = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <TelegramLink paused />
    </LocaleProvider>,
  );
  expect(compact).toContain("Loading");
});

test("a linked account is called by its name, never by its id", () => {
  const view = parseOverview({ ready: true, status: "idle", link: { state: "linked", telegramId: 501, telegramName: "Eve Adams", linkedAt: 1 } });
  expect(view.link).toMatchObject({ telegramName: "Eve Adams" });
  expect(words.ru.linked("Eve Adams")).toBe("Привязан Telegram: Eve Adams");
  expect(words.ru.linked("")).toBe("Аккаунт Telegram привязан");
});
