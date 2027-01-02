import type { Connection, Directory, Member } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import type { ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { capNews, capState, capWait } from "../ui/web/cap";
import { bindMember, moveMember } from "../ui/web/directory";
import Roster from "../ui/web/Roster";
import { confirmSubscription } from "../ui/web/staffing";
import { Detail } from "../ui/web/view";

const main: Connection = {
  id: "a",
  provider: "Claude",
  name: "Claude",
  ownerId: "0",
  enabled: true,
  profileId: "p0",
  machineId: "local",
  limits: { window: 40, week: 20, used: 40 },
};
const spare: Connection = { ...main, id: "b", name: "Spare", profileId: "p1", limits: { window: 10, used: 10 } };
const agent: Member = { id: "kai", name: "Kai", role: "Engineer", kind: "agent", subscriptionId: "a", machineId: "local" };
const owner: Member = { id: "0", name: "Ivo", role: "Captain", kind: "human" };
const team = (more: Partial<Connection> = {}, others: Connection[] = [spare], members: Member[] = [agent]): Directory => ({
  members: [...members, owner],
  subscriptions: [{ ...main, ...more }, ...others],
  machines: [{ id: "local", name: "Keel", platform: "Docker", online: true }],
});
const noop = () => undefined;
const render = (node: ReactElement, language: Language = "ru") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);
const detail = (data: Directory, locked = false) =>
  render(<Detail data={data} item={data.subscriptions[0]!} go={noop} edit={noop} change={noop} locked={locked} />);
const list = (data: Directory, tab: "subscriptions" | "members" = "subscriptions") =>
  render(
    <Roster
      data={data}
      tab={tab}
      groupBy={tab === "members" ? "owner" : "all"}
      items={tab === "members" ? data.members : data.subscriptions}
      confirmed={data.subscriptions}
      departments={[]}
      go={noop}
      change={noop}
      locked={false}
    />,
  );
const sliders = (html: string) => html.match(/<input[^>]*type="range"[^>]*>/g) ?? [];

test("F45: both windows carry a labelled slider of the one threshold", () => {
  const html = detail(team({ cap: 50 }));
  const found = sliders(html);
  expect(found).toHaveLength(2);
  for (const slider of found) {
    expect(slider).toContain('min="1"');
    expect(slider).toContain('max="100"');
    expect(slider).toContain('step="1"');
    expect(slider).toContain('value="50"');
    expect(slider).toContain('aria-label="Порог проекта · ');
    expect(slider).toContain('aria-valuetext="Проекту до 50%"');
  }
  expect(html).not.toContain(">Проекту до 50%<");
  expect(html.match(/>50%<\/span>/g)).toHaveLength(2);
  expect(html).toContain("left:50%");
});

test("F45: no cap reads as no limit, and nothing is struck out", () => {
  const html = detail(team());
  expect(sliders(html)[0]).toContain('value="100"');
  expect(html).toContain('aria-valuetext="Без ограничения"');
  expect(html).not.toContain(">Без ограничения<");
  expect(html).not.toContain("left:100%");
});

test.each([{ limits: undefined }, { limits: undefined, limitsState: "loading" }, { limits: {}, limitsState: "signed-out" }] as const)(
  "F45: without figures the threshold can still be set (%o)",
  (more) => {
    const html = detail(team(more, []));
    expect(sliders(html)).toHaveLength(1);
    expect(html).not.toContain('role="meter"');
    // One empty track, not a second one from the loading line.
    expect(html.match(/aria-hidden="true"><\/span>/g)).toHaveLength(1);
  },
);

test("F45: a paused crew cannot drag", () => {
  for (const slider of sliders(detail(team(), true))) expect(slider).toContain("disabled");
});

test("F45: another computer's subscription has the same threshold and reserve", () => {
  const machineId = "f".repeat(64);
  const remote = team({ machineId, cap: 30, reserveId: "b" }, [{ ...spare, machineId }]);
  expect(sliders(detail(remote))).toHaveLength(2);
  expect(detail(remote)).toContain("Резервная подписка");
  expect(detail(remote)).toContain("Порог достигнут: агенты работают на резерве «Spare»");
  expect(list(remote)).toContain("left:30%");
});

test("F45: in Antigravity the threshold stands on the Gemini group alone", () => {
  const groups = [{ name: "Claude and GPT", week: 90 }, { name: "Gemini", window: 4, week: 47 }];
  const limits = { groups, used: 47 };
  const data = team({ provider: "Antigravity", cap: 50, limits }, []);
  expect(sliders(detail(data))).toHaveLength(2);
  expect(detail(data)).not.toContain("Порог достигнут");
  expect(capState(team({ provider: "Antigravity", cap: 47, limits }, []), {
    ...main,
    provider: "Antigravity",
    cap: 47,
    limits,
  })).toEqual({ spent: false, reserve: undefined });
});

test("F45: the list shows a still mark and no control", () => {
  const html = list(team({ cap: 20 }, []));
  expect(sliders(html)).toHaveLength(0);
  expect(html.match(/left:20%/g)).toHaveLength(4);
  expect(list(team({}, []))).not.toContain("left:");
});

test("F45: a reached threshold is said in words, with the reserve when it has room", () => {
  expect(detail(team({ cap: 41 }))).not.toContain("Порог достигнут");
  expect(detail(team({ cap: 40 }))).toContain("Порог достигнут: агенты на паузе");
  const onSpare = "Порог достигнут: агенты работают на резерве «Spare»";
  expect(detail(team({ cap: 40, reserveId: "b" }))).toContain(onSpare);
  expect(list(team({ cap: 40, reserveId: "b" }))).toContain(onSpare);
  for (const unusable of [{ cap: 10 }, { enabled: false }, { machineId: "other" }, { profileId: undefined }])
    expect(detail(team({ cap: 40, reserveId: "b" }, [{ ...spare, ...unusable }]))).toContain("агенты на паузе");
  expect(detail(team({ limits: { window: 100, used: 100 } }, []))).toContain("Подписка израсходована: агенты на паузе");
  expect(detail(team({ limits: { window: 99, used: 99 } }, []))).not.toContain("агенты на паузе");
});

test("F45: the reserve is chosen among the other enabled subscriptions of this computer", () => {
  const data = team({ reserveId: "b" });
  expect(detail(data)).toContain("Резервная подписка");
  expect(detail(data)).toMatch(/aria-label="Резервная подписка"[^]*?Spare/);
  expect(detail(team())).toMatch(/aria-label="Резервная подписка"[^]*?Нет/);
  expect(detail(team({ reserveId: "b" }, [{ ...spare, enabled: false }]))).toContain("Spare · Недоступна");
  expect(detail(team({ reserveId: "gone" }, []))).toContain("Недоступна");
});

test("F45: an agent on a reserve names its own subscription in the card and the chip", () => {
  const away = { ...agent, subscriptionId: "b", homeSubscriptionId: "a" };
  const data = team({}, [spare], [away]);
  const note = "на резерве, основная: Claude";
  expect(list(data, "members")).toContain(note);
  expect(render(<Detail data={data} item={spare} go={noop} edit={noop} change={noop} locked={false} />)).toContain(note);
  expect(list(team(), "members")).not.toContain("на резерве");
});

test("F45: moving an agent by hand ends its stay on the reserve", () => {
  const away: Member = { ...agent, subscriptionId: "b", homeSubscriptionId: "a", homeModel: "opus", homeEffort: "high" };
  const third = { ...spare, id: "c", name: "Third", profileId: "p2" };
  const data = team({}, [spare, third], [away]);
  expect(moveMember(data, "kai", "subscriptionId", "c").members[0]).not.toHaveProperty("homeSubscriptionId");
  expect(moveMember(data, "kai", "subscriptionId", "").members[0]).not.toHaveProperty("homeSubscriptionId");
  expect(bindMember(away, main)).not.toHaveProperty("homeSubscriptionId");
  for (const moved of [moveMember(data, "kai", "subscriptionId", "c").members[0]!, bindMember(away, main)]) {
    expect(moved).not.toHaveProperty("homeModel");
    expect(moved).not.toHaveProperty("homeEffort");
  }
  // The same subscription is no move; a department is not a subscription.
  expect(bindMember(away, spare)).toMatchObject({ homeSubscriptionId: "a", homeModel: "opus", homeEffort: "high" });
  expect(moveMember(data, "kai", "department", "Bridge").members[0]).toHaveProperty("homeSubscriptionId", "a");
});

test("F45: signing in again keeps the threshold and the reserve", () => {
  const data = team({ cap: 35, reserveId: "b" });
  const fresh: Connection = { id: "new", provider: "Claude", name: "Claude", ownerId: "0", enabled: true, machineId: "local" };
  const { directory } = confirmSubscription(data, fresh, "p0", "ru");
  expect(directory.subscriptions.find((s) => s.id === "a")).toMatchObject({ cap: 35, reserveId: "b" });
  const plain = confirmSubscription(team(), fresh, "p0", "ru").directory.subscriptions[0]!;
  expect(plain).not.toHaveProperty("cap");
});

test.each([
  ["en", "Sign in again"],
  ["ru", "Войти заново"],
  ["pt-BR", "Entrar novamente"],
] as const)("F45 %s: an ended sign-in can be repeated from the card, the list only says so", (language, words) => {
  const data = team({ limits: undefined, limitsState: "signed-out" }, []);
  const card = (more: { onSignIn?: () => void; locked?: boolean }, item = data.subscriptions[0]!) =>
    render(<Detail data={data} item={item} go={noop} edit={noop} change={noop} locked={false} {...more} />, language);
  expect(card({ onSignIn: noop })).toMatch(new RegExp(`<button[^>]*>${words}</button>`));
  // No host handler, a paused crew, or a key instead of a sign-in: nothing to press.
  expect(card({})).not.toContain(words);
  expect(card({ onSignIn: noop, locked: true })).not.toContain(words);
  expect(card({ onSignIn: noop }, { ...data.subscriptions[0]!, provider: "API" })).not.toContain(words);
  expect(render(<Roster data={data} tab="subscriptions" groupBy="all" items={data.subscriptions} confirmed={[]} departments={[]} go={noop} change={noop} locked={false} />, language)).not.toContain(words);
});

test.each<[Connection["provider"], Connection["limits"]]>([
  ["Claude", { window: 60, windowMinutes: 300, used: 60 }],
  ["Antigravity", { groups: [{ name: "Claude and GPT", window: 1 }, { name: "Gemini", window: 60 }], used: 60 }],
])("F45: %s figures without a reset time carry the mark and count for the threshold", (provider, limits) => {
  const data = team({ provider, cap: 50, limits }, []);
  const card = detail(data);
  expect(card).toContain('aria-valuenow="60"');
  expect(card).not.toContain("Сброс");
  expect(card).not.toContain("сброс");
  expect(card).toContain("left:50%");
  expect(card).toContain("Порог достигнут: агенты на паузе");
  expect(list(data)).toContain("Порог достигнут: агенты на паузе");
});

test("F45: an unused window without a reset time reads as zero and pauses nobody", () => {
  const html = detail(team({ cap: 50, limits: { window: 0, used: 0 } }, []));
  expect(html).toContain('aria-valuenow="0"');
  expect(html).not.toContain("агенты на паузе");
});

test("F45: the threshold is judged by the counted figure, even when no drawn window reaches it", () => {
  const html = detail(team({ cap: 50, limits: { window: 10, used: 90 } }, []));
  expect(html).toContain("Порог достигнут: агенты на паузе");
  expect(detail(team({ cap: 50, limits: { window: 90 } }, []))).not.toContain("Порог достигнут");
});

test("F45: a reserve with unknown usage is promised nothing until agents already sit on it", () => {
  const unknown = { ...spare, limits: undefined };
  const waiting = "Порог достигнут: расход резерва «Spare» пока неизвестен, агенты ждут";
  const onSpare = "агенты работают на резерве «Spare»";
  const data = team({ cap: 40, reserveId: "b" }, [unknown]);
  const grok = team({ cap: 40, reserveId: "b" }, [{ ...unknown, provider: "Grok" }]);
  const glm = team({ cap: 40, reserveId: "b" }, [{ ...unknown, provider: "GLM" }]);
  for (const html of [detail(data), list(data), detail(grok), detail(glm)]) {
    expect(html).toContain(waiting);
    expect(html).not.toContain(onSpare);
  }
  expect(detail(team({ limits: { window: 100, used: 100 }, reserveId: "b" }, [unknown]))).toContain(
    "Подписка израсходована: расход резерва «Spare» пока неизвестен",
  );
  // The server moved them while the figure was known and does not bring them back over an unknown one.
  const away = { ...agent, subscriptionId: "b", homeSubscriptionId: "a" };
  expect(detail(team({ cap: 40, reserveId: "b" }, [unknown], [away]))).toContain(onSpare);
  // Who was excluded is moved by nobody, and holds nobody back.
  const gone = { ...agent, id: "gone", excluded: { by: "owner", at: 1 } };
  expect(detail(team({ cap: 40, reserveId: "b" }, [unknown], [away, gone]))).toContain(onSpare);
  // A key tells no usage, so the server moves to it at once.
  expect(detail(team({ cap: 40, reserveId: "b" }, [{ ...unknown, provider: "API" }]))).toContain(onSpare);
});

test.each([
  ["en", "Period unknown", "Threshold reached"],
  ["ru", "Период неизвестен", "Порог достигнут"],
  ["pt-BR", "Período desconhecido", "Limite atingido"],
] as const)("F45 %s: a counted figure with no window to draw has its own scale", (language, period, reached) => {
  const data = team({ cap: 50, limits: { used: 90 } }, []);
  const item = data.subscriptions[0]!;
  const card = render(<Detail data={data} item={item} go={noop} edit={noop} change={noop} locked={false} />, language);
  const rows = render(
    <Roster data={data} tab="subscriptions" groupBy="all" items={data.subscriptions} confirmed={[]} departments={[]} go={noop} change={noop} locked={false} />,
    language,
  );
  for (const html of [card, rows]) {
    expect(html).toContain(period);
    expect(html).toContain('aria-valuenow="90"');
    expect(html).toContain("left:50%");
    expect(html).toContain(reached);
    for (const unknown of ["Usage limits unavailable", "Нет данных о лимитах", "Limites indisponíveis"]) expect(html).not.toContain(unknown);
  }
  expect(sliders(card)).toHaveLength(1);
});

test("F45: only a subscription without any figure says the limits are unknown", () => {
  const data = team({ limits: undefined }, []);
  for (const html of [detail(data), list(data)]) {
    expect(html).toContain("Нет данных о лимитах");
    expect(html).not.toContain("Период неизвестен");
  }
});

test("F45: a counted Gemini figure that no group can draw keeps the handle on one scale", () => {
  const data = team({ provider: "Antigravity", cap: 50, limits: { used: 90, groups: [{ name: "Claude and GPT", week: 5 }] } }, []);
  expect(sliders(detail(data))).toHaveLength(1);
  for (const html of [detail(data), list(data)]) {
    expect(html).toContain('aria-valuenow="90"');
    expect(html).toContain("Период неизвестен");
  }
});

const rows = (data: Directory, more: { onSignIn?: () => void; locked?: boolean } = {}, language: Language = "ru") =>
  render(
    <Roster data={data} tab="subscriptions" groupBy="all" items={data.subscriptions} confirmed={[]} departments={[]} go={noop} change={noop} locked={false} {...more} />,
    language,
  );

test.each([
  ["en", "Sign in again", "Sign-in needed", "Enabled"],
  ["ru", "Войти заново", "Нужен вход", "Включена"],
  ["pt-BR", "Entrar novamente", "Login necessário", "Ativada"],
] as const)("F45 %s: an ended sign-in is named in the list and the card and repeated from both", (language, button, status, enabled) => {
  const data = team({ limits: undefined, limitsState: "signed-out" }, []);
  const item = data.subscriptions[0]!;
  const card = render(<Detail data={data} item={item} go={noop} edit={noop} change={noop} locked={false} onSignIn={noop} />, language);
  const list = rows(data, { onSignIn: noop }, language);
  for (const html of [card, list]) {
    expect(html).toMatch(new RegExp(`<button[^>]*>${button}</button>`));
    expect(html).toContain(status);
    expect(html).not.toContain(">" + enabled + "<");
  }
  // The card still offers to switch it off, not on.
  expect(card).toMatch(/lucide-power[^]*?(Disable|Отключить|Desativar|Выключить|Desligar|Pause)/);
  for (const more of [{}, { onSignIn: noop, locked: true }]) expect(rows(data, more, language)).not.toContain(button);
  for (const other of [{ provider: "API" }, { profileId: undefined }])
    expect(rows(team({ ...other, limits: undefined, limitsState: "signed-out" }, []), { onSignIn: noop }, language)).not.toContain(button);
});

test("F45: the list and card put the percentage on the gauge without a separate caption", () => {
  const set = rows(team({ cap: 35 }, []));
  expect(set).toContain("left:35%");
  for (const html of [set, detail(team({ cap: 35 }))]) {
    expect(html).not.toContain(">Проекту до 35%<");
    expect(html.match(/>35%<\/span>/g)).toHaveLength(2);
  }
  expect(set).toContain('data-open="true"');
  expect(sliders(set)).toHaveLength(0);
  const none = rows(team({}, []));
  expect(none).not.toContain("data-open");
  expect(none).not.toContain("Без ограничения");
  // Without any figure the mark still stands on an empty track.
  expect(rows(team({ cap: 35, limits: undefined }, []))).toContain("left:35%");
  // In the card the bar is dragged, not pressed.
  expect(detail(team({ cap: 35 }))).not.toContain("data-open");
});

test.each([1, 70, 99])("F45: the badge at %i percent is tied to the actual cap with or without usage data", (cap) => {
  const data = team({ cap, limits: undefined }, []);
  for (const html of [detail(data), rows(data)]) {
    expect(html).toContain("left:" + cap + "%");
    expect(html).toContain(">" + cap + "%</span>");
  }
  expect(detail(data)).toContain('aria-valuetext="Проекту до ' + cap + '%"');
  expect(rows(data)).toContain('aria-label="Проекту до ' + cap + '%"');
});

test("a waiting letter is told why only when its agent stands at the cap", () => {
  const at = { cap: 70, limits: { used: 70 } };
  expect(capWait(team(at), "kai", "ru")).toBe("Claude дошёл до порога 70%. Kai ответит, когда порог станет выше или обновится лимит.");
  expect(capWait(team({ limits: { used: 100 } }), "kai", "ru")).toBe("Claude израсходовал лимит. Kai ответит, когда лимит обновится.");
  expect(capWait(team({ cap: 70 }), "kai", "ru")).toBeUndefined();
  expect(capWait(team({ ...at, reserveId: "b" }), "kai", "ru")).toBeUndefined();
  expect(capWait(team(at), "0", "ru")).toBeUndefined();
});

test("a department written in another case is one section under its own name", () => {
  const members = [{ ...agent, department: "учет" }, { ...agent, id: "leo", name: "Leo", department: "Учёт" }];
  const html = render(
    <Roster data={team({}, [spare], members)} tab="members" groupBy="department" items={members} confirmed={[]} departments={["Учёт"]} go={noop} change={noop} locked={false} />,
  );
  expect(html).toContain("Учёт");
  expect(html).not.toContain("учет");
});

test("a threshold reached is news; a limit used up without one, or a reserve still being read, is not", () => {
  expect(capNews(team({ limits: { used: 100 } }, []), "ru")).toBeUndefined();
  expect(capNews(team({ cap: 40 }, []), "ru")).toContain("40");
  // An agent put out of the crew keeps its subscription and holds no word.
  expect(capNews(team({ cap: 40 }, [], [{ ...agent, excluded: { at: 1 } as never }]), "ru")).toBeUndefined();
  const reading = { ...spare, limits: undefined, limitsState: "loading" as const };
  expect(capNews(team({ cap: 40, reserveId: "b" }, [reading]), "ru")).toBeUndefined();
});
