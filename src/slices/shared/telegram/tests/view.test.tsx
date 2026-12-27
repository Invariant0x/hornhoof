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
    groups: [{ chatId: "-100", title: "Eng", topics: 2, blocked: "topic_gone" }],
    lacking: null,
    stillInGroup: ["Eve"],
    stuck: { incoming: 1, outgoing: 2 },
  },
};

test("machine codes become words in every language and unknown text is not shown", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const t = words[language];
    expect(Object.keys(t.errors).sort()).toEqual(Object.keys(words.en.errors).sort());
    expect(messengerError(t.errors, "topic_gone")).toBe(t.errors.topic_gone);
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

test("what stops a group is said only with a bot connected", () => {
  const panel = (data: unknown) => {
    loaded.data = data;
    return renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View />
      </LocaleProvider>,
    );
  };
  expect(panel(owner)).toContain(words.ru.errors.topic_gone);
  expect(panel({ ...owner, status: "idle", bot: null })).not.toContain(words.ru.errors.topic_gone);
});

test("while there is no group the captain's page holds the nick and the way to press Start, nothing about adding the bot", () => {
  loaded.data = { ...owner, linked: true, admin: { ...owner.admin, groups: [], lacking: "no_supergroup" } };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View />
    </LocaleProvider>,
  );
  expect(html).toContain('value="@mira"');
  expect(html).toContain("https://t.me/hornbot?start=ship");
  expect(html).not.toContain("startgroup");
  expect(html).toContain(words.en.errors.no_supergroup);
});
