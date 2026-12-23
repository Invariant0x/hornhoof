import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError, errorCode } from "#api";
import { LocaleProvider } from "#locale";
import { client, parseCode, parseOverview } from "../ui/web/client";
import { connectorFor } from "../ui/web/connector";
import { errorText, words } from "../ui/web/copy";
import { Logo } from "../ui/web/logo";
import { CREATE_APP } from "../ui/web/owner";
import View, { SlackLink } from "../ui/web/view";

afterEach(() => vi.unstubAllGlobals());

const open = () => {};
const none = { state: "none" } as const;
const working = { ready: true, status: "running", sending: true, app: { team: "Acme", botName: "Horn", url: "" }, link: none };

test("there is no connector until the integration works", () => {
  expect(connectorFor(undefined, open)).toBeUndefined();
  expect(connectorFor({ ...working, app: null }, open)).toBeUndefined();
  expect(connectorFor({ ...working, ready: false }, open)).toBeUndefined();
  expect(connectorFor({ ...working, sending: false }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "token_revoked" }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "idle" }, open)).toBeUndefined();
});

test("the connector state follows the viewer and the logo is decorative", () => {
  expect(connectorFor(working, open)?.state).toBe("ready");
  const linked = { ...working, link: { state: "linked", slackId: "U1", linkedAt: 1, threads: 0 } } as const;
  expect(connectorFor(linked, open)?.state).toBe("linked");
  expect(connectorFor({ ...working, status: "slack_unreachable" }, open)?.state).toBe("error");
  for (const language of ["en", "ru", "pt-BR"] as const) expect(words[language].connector).toBe("Slack");
  const svg = renderToStaticMarkup(<Logo />);
  expect(svg).toContain("<svg");
  expect(svg).toContain('aria-hidden="true"');
});

test("a refusal shows the words for its code and an unknown code is not shown", () => {
  const refused = new ApiError(409, "Запрос отклонён.", "service_refused");
  expect(errorCode(refused)).toBe("service_refused");
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const t = words[language];
    expect(errorText(t, errorCode(refused))).toBe(t.errors.service_refused);
    expect(errorText(t, "something_new")).toBe(t.errors.failed);
  }
  expect(errorCode(new Error("Запрос отклонён. Проверьте доступ."))).toBe("failed");
});

test("every code has words in three languages", () => {
  const keys = Object.keys(words.en.errors).sort();
  expect(keys).toContain("service_refused");
  for (const language of ["ru", "pt-BR"] as const) expect(Object.keys(words[language].errors).sort()).toEqual(keys);
});

test("the answers are checked before anything is shown", () => {
  const view = parseOverview({ ...working, link: { state: "pending", slackId: "U1", slackName: "Eve", expiresAt: 1 } });
  expect(view.link.state).toBe("pending");
  expect(parseOverview(working).admin).toBeUndefined();
  expect(() => parseOverview({ ready: "yes", status: "idle", link: none })).toThrow();
  expect(() => parseOverview({ ...working, link: { state: "linked" } })).toThrow();
  expect(parseCode({ code: "abc", expiresAt: 1, instruction: "link abc" }).instruction).toBe("link abc");
  expect(() => parseCode({ code: "abc" })).toThrow();
});

test("the panel shows the owner setup and no token", () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View endpoint="/api/shared/slack" />
    </LocaleProvider>,
  );
  expect(html).toContain("Slack");
  expect(html).not.toContain("Загрузка");
  const compact = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <SlackLink paused />
    </LocaleProvider>,
  );
  expect(compact).toContain("Loading");
  expect(html).not.toContain("xoxb-");
});

test("the link opens the creation of an app that has the rights and takes private messages", () => {
  const url = new URL(CREATE_APP);
  expect(url.origin + url.pathname).toBe("https://api.slack.com/apps");
  expect(url.searchParams.get("new_app")).toBe("1");
  const manifest = JSON.parse(url.searchParams.get("manifest_json") ?? "");
  expect(manifest.features.app_home.messages_tab_enabled).toBe(true);
  expect(manifest.oauth_config.scopes.bot).toContain("groups:write.invites");
  expect(manifest.oauth_config.scopes.bot).toContain("im:write");
});

test("a linked account is named without its id", () => {
  expect(words.ru.linked).toBe("Аккаунт Slack привязан");
});

test("the confirming button says the id once", () => {
  expect(words.ru.confirm("U1")).toBe("Подтвердить Slack id U1");
});

test("the press that moves the centre tells the bot the language of the screen", async () => {
  const sent = vi.fn(async (_path: string, _init?: RequestInit) => new Response("{}"));
  vi.stubGlobal("fetch", sent);
  await client("/api/shared/slack").repeat("ru");
  expect(sent.mock.calls[0]![1]!.body).toBe(JSON.stringify({ language: "ru" }));
});
