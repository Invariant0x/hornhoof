import type { Connection } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import Roster, { Limits } from "../ui/web/Roster";
import { Detail } from "../ui/web/view";

const account: Connection = {
  id: "a",
  provider: "Antigravity",
  name: "Antigravity",
  ownerId: "0",
  enabled: true,
  profileId: "p0",
};
const figures = { window: 40 };
const grouped = { groups: [{ name: "Gemini", window: 40 }, { name: "Claude", week: 5 }] };
const show = (language: Language, more: Partial<Connection>) =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Limits subscription={{ ...account, ...more }} />
    </LocaleProvider>,
  );
const meters = (html: string) => html.match(/role="meter"/g)?.length ?? 0;
const statuses = (html: string) => html.match(/role="status"/g)?.length ?? 0;

const WORDS = [
  ["en", "Loading limits…", "Updating…", "Couldn&#x27;t load limits", "Usage limits unavailable"],
  ["ru", "Загружаем лимиты…", "Обновляем…", "Не удалось загрузить лимиты", "Нет данных о лимитах"],
  ["pt-BR", "Carregando limites…", "Atualizando…", "Não foi possível carregar os limites", "Limites indisponíveis"],
] as const;

test.each(WORDS)("F45 %s: loading, updating, a failure and no data are told apart", (language, first, again, failed, none) => {
  const loading = show(language, { limitsState: "loading" });
  expect(loading).toContain(first);
  expect(loading).not.toContain(none);
  expect(loading).toMatch(/<span[^>]*role="status"[^>]*><span[^>]*aria-hidden="true"/);
  expect([statuses(loading), meters(loading)]).toEqual([1, 0]);

  const updating = show(language, { limitsState: "loading", limits: figures });
  expect(updating).toContain(again);
  expect(updating).not.toContain(first);
  expect(updating).not.toContain('aria-hidden="true"');
  expect([statuses(updating), meters(updating)]).toEqual([1, 1]);

  const error = show(language, { limitsState: "error" });
  expect(error).toContain(failed);
  expect(error).not.toContain(none);
  expect(error).not.toContain("<svg");
  expect(statuses(error)).toBe(1);

  const stale = show(language, { limitsState: "error", limits: figures });
  expect(stale).not.toContain(failed);
  expect(statuses(stale)).toBe(0);
  expect(meters(stale)).toBe(1);

  const empty = show(language, {});
  expect(empty).toContain(none);
  expect(statuses(empty)).toBe(0);
});

test("F45: a subscription with groups of limits says its state once", () => {
  const updating = show("en", { limitsState: "loading", limits: grouped });
  expect([meters(updating), statuses(updating)]).toEqual([2, 1]);
  expect(updating).toContain("Updating…");
});

test("F45: the list shows Gemini only, Configure shows every Antigravity group", () => {
  const gemini = { name: "Gemini Models", window: 4, week: 47 };
  const other = { name: "Claude and GPT models", week: 58 };
  const item = { ...account, limits: { week: 58, groups: [other, gemini] } };
  const data = { members: [], subscriptions: [item], machines: [] };
  const noop = () => undefined;
  const props = { data, go: noop, change: noop, locked: false };
  const list = renderToStaticMarkup(
    <Roster {...props} tab="subscriptions" groupBy="all" items={[item]} confirmed={[item]} departments={[]} />,
  );
  expect(list).toContain(gemini.name);
  expect(list).not.toContain(other.name);
  expect(list).toContain('aria-valuenow="47"');
  expect(list).not.toContain('aria-valuenow="58"');
  expect(meters(list)).toBe(2);

  const missing = { ...account, limits: { week: 58, groups: [other] } };
  const summary = renderToStaticMarkup(<Limits subscription={missing} summary />);
  expect(summary).not.toContain(other.name);
  expect(meters(summary)).toBe(0);

  const details = renderToStaticMarkup(<Detail {...props} item={item} edit={noop} />);
  expect(details).toContain(gemini.name);
  expect(details).toContain(other.name);
  expect(meters(details)).toBe(3);
});

test.each([
  ["en", "Sign in to this subscription again"],
  ["ru", "Войдите в подписку заново"],
  ["pt-BR", "Entre novamente nesta assinatura"],
] as const)("F45 %s: an ended sign-in says what to do", (language, words) => {
  const ended = show(language, { limitsState: "signed-out" });
  expect(ended).toContain(words);
  expect([statuses(ended), meters(ended)]).toEqual([1, 0]);
});

test.each([
  ["en", "Limits appear after an agent&#x27;s first answer"],
  ["ru", "Лимиты появятся после первого ответа агента"],
  ["pt-BR", "Os limites aparecem após a primeira resposta de um agente"],
] as const)("F45 %s: a token without usage access says when the limits will come", (language, words) => {
  const html = show(language, { limitsState: "waiting" });
  expect(html).toContain(words);
  expect([statuses(html), meters(html)]).toEqual([1, 0]);
  const item = { ...account, machineId: "local", limitsState: "waiting" as const };
  const noop = () => undefined;
  const props = { data: { members: [], subscriptions: [item], machines: [] }, go: noop, change: noop, locked: false };
  const card = renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Detail {...props} item={item} edit={noop} />
    </LocaleProvider>,
  );
  expect(card).toContain(words);
  expect(card).toContain('type="range"');
});
