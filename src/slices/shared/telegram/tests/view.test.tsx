import { messengerError } from "#controls";
import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { errorCode } from "#api";
import { words } from "../ui/web/copy";
import View, { TelegramNick } from "../ui/web/view";

// The screen with its answer already there: it is drawn without a DOM.
const loaded = vi.hoisted(() => ({ data: undefined as unknown }));
vi.mock("#api", async (original) => {
  const actual = await original<typeof import("#api")>();
  return {
    ...actual,
    useResource: (...args: Parameters<typeof actual.useResource>) =>
      loaded.data ? { data: loaded.data, error: null, busy: false, run: async () => null } : actual.useResource(...args),
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  loaded.data = undefined;
});

const owner = {
  me: "captain",
  nick: "mira",
  linked: false,
  status: "running",
  bot: { username: "hornbot" },
  admin: {
    people: { eve: "eve_a" },
    groups: [{ chatId: "-100", title: "Eng", topics: 2 }],
    lacking: null,
    stillInGroup: ["Eve"],
  },
};

test("machine codes become words in every language and unknown text is not shown", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const t = words[language];
    expect(Object.keys(t.errors).sort()).toEqual(Object.keys(words.en.errors).sort());
    expect(messengerError(t.errors, "not_forum")).toBe(t.errors.not_forum);
    expect(messengerError(t.errors, "something_new")).toBe(t.errors.failed);
  }
  expect(errorCode(new Error("not_forum"))).toBe("not_forum");
  expect(errorCode(new Error("Запрос отклонён. Проверьте доступ."))).toBe("failed");
});

test("the panel and the field render before the answer comes", () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View />
    </LocaleProvider>,
  );
  expect(html).toContain("Telegram");
  expect(html).not.toContain("Загрузка");
  const own = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <TelegramNick paused />
    </LocaleProvider>,
  );
  expect(own).toContain("Loading");
});

test("a revoked token offers the token form in place of disconnecting", () => {
  loaded.data = { ...owner, status: "token_revoked" };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View />
    </LocaleProvider>,
  );
  expect(html).toContain(words.ru.errors.token_revoked);
  expect(html).toContain(words.ru.token);
  expect(html).not.toContain(words.ru.disconnect);
});

test("without a common group a connected bot is done, and until the captain pressed Start the card holds the nick and the way to it", () => {
  const draw = (linked: boolean) => {
    loaded.data = { ...owner, linked, admin: { ...owner.admin, groups: [], stillInGroup: [] } };
    return renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View />
      </LocaleProvider>,
    );
  };
  const before = draw(false);
  expect(before).toContain('value="@mira"');
  expect(before).toContain("https://t.me/hornbot?start=ship");
  expect(before).not.toContain(words.en.open);
  const done = draw(true);
  expect(done).toContain(words.en.open);
  expect(done).not.toContain('value="@mira"');
  expect(done).not.toContain("startgroup");
});
