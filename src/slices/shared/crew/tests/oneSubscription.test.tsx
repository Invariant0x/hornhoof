import type { Connection, Directory, Member } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import type { ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { useCrewCopy } from "../ui/web/crewCopy";
import { AddComputer } from "../ui/web/AddComputer";
import { withItsOthers, entries, freshest, joinedByAccount, shownRows, standsFor } from "../ui/web/entries";
import { withoutSubscriptions } from "../ui/web/directory";
import { takeOff } from "../ui/web/RemoveSubscription";
import { confirmSubscription } from "../ui/web/staffing";
import Roster, { ConnectionRow, MachineRow } from "../ui/web/Roster";
import View from "../ui/web/view";
import { useTransfers } from "../ui/web/Transfers";

const record = (id: string, machineId: string, more: Partial<Connection> = {}): Connection => ({
  id, provider: "Claude", name: "Claude", ownerId: "0", enabled: true, profileId: "p-" + id, machineId, group: "g", ...more,
});
const agent = (id: string, subscriptionId: string, more: Partial<Member> = {}): Member =>
  ({ id, name: id, role: "Engineer", kind: "agent", subscriptionId, ...more });
const team = (subscriptions: Connection[], members: Member[] = []): Directory => ({
  members: [{ id: "0", name: "Ivo", role: "Captain", kind: "human" }, ...members],
  subscriptions,
  machines: [
    { id: "a", name: "Pro", platform: "macOS", online: true },
    { id: "b", name: "Tablet", platform: "Linux", online: false },
  ],
});

const noop = () => undefined;
const render = (node: ReactElement, language: Language = "ru") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);
const list = (data: Directory) =>
  render(<Roster data={data} tab="subscriptions" groupBy="all" items={data.subscriptions} confirmed={data.subscriptions}
    departments={[]} go={noop} change={noop} locked={false} />);
/** The row as a press on its badge leaves it. */
function Opened({ data }: { data: Directory }) {
  const moves = useTransfers({ field: "subscriptionId", data, change: noop, locked: false, source: () => "", targets: [] });
  return <ConnectionRow data={data} entry={entries(data, data.subscriptions)[0]!} go={noop} moves={moves} locked={false}
    opened toggle={noop} />;
}
const rows = (html: string) => html.match(/<article/g)?.length ?? 0;
const text = (html: string) => html.replace(/<[^>]*>/g, " ").replace(/\s+/g, " ");

test("F100: the records of one group are one row with its computers and one badge of all their agents", () => {
  const data = team(
    [record("s1", "a"), record("s2", "b")],
    [agent("Kai", "s1"), agent("Lara", "s2"), agent("Mira", "s2", { homeSubscriptionId: "s1" })],
  );
  const closed = list(data);
  expect(rows(closed)).toBe(1);
  expect(text(closed)).toMatch(/Pro 1 .*Tablet 2 .*3 агента/);
  expect(closed).toContain('aria-expanded="false"');
  // Closed: no agent stands in the row.
  expect(closed).not.toContain("Kai");
  const opened = render(<Opened data={data} />);
  expect(opened).toContain('aria-expanded="true"');
  for (const name of ["Kai", "Lara", "Mira"]) expect(opened).toContain(name);
  expect(opened).toContain("на резерве");
});

test("F100: records without a group stay apart, and a row with nobody shows no badge", () => {
  const html = list(team([record("s1", "a", { group: undefined }), record("s2", "b", { group: undefined })]));
  expect(rows(html)).toBe(2);
  expect(html).not.toContain("aria-expanded");
  expect(html).toContain("Нет назначений");
});

test("F100: the figures of a row are the freshest of its records", () => {
  const week = (used: number) => ({ week: used, used, weekReset: "3 days" });
  const of = (a: Connection, b: Connection) => freshest(entries(team([a, b]), [a, b])[0]!).id;
  expect(of(record("s1", "a", { limits: week(40) }), record("s2", "b", { limits: week(45) }))).toBe("s2");
  // A computer that could not be asked says nothing.
  expect(of(record("s1", "a", { limits: week(90), limitsState: "error" }), record("s2", "b", { limits: week(1) }))).toBe("s2");
});

test("F100: the column names the seven days when they are the only window of every row", () => {
  const week = { week: 10, used: 10, weekMinutes: 10080 };
  const one = list(team([record("s1", "a", { limits: week })]));
  expect(one).toContain(">Использовано за 7 дней</span>");
  const two = list(team([record("s1", "a", { limits: { ...week, window: 5, windowMinutes: 300 } })]));
  expect(two).toContain(">Использовано<svg");
});

test.each([
  ["en", ["1 agent", "3 agents", "13 agents"]],
  ["ru", ["1 агент", "3 агента", "13 агентов"]],
  ["pt-BR", ["1 agente", "3 agentes", "13 agentes"]],
] as const)("F100 %s: the badge counts in the reader's words", (language, expected) => {
  const Count = () => {
    const { agentsWord } = useCrewCopy();
    return <>{[1, 3, 13].map((n) => `${n} ${agentsWord(n)}`).join("|")}</>;
  };
  expect(render(<Count />, language)).toBe(expected.join("|"));
});

test("F100: a computer counts the agents of all its subscriptions in one badge and opens them by subscription", () => {
  const data = team(
    [record("s1", "a"), record("s2", "a", { provider: "Codex", name: "Codex" })],
    [agent("Kai", "s1"), agent("Lara", "s2")],
  );
  const row = (opened: boolean) => render(<MachineRow data={data} item={data.machines[0]!} go={noop} moving={{}}
    opened={opened} toggle={noop} />);
  expect(text(row(false))).toMatch(/Claude 1 .*Codex 1 .*2 агента/);
  expect(row(false)).not.toContain("Kai");
  expect(row(true)).toContain("Kai");
  expect(row(true)).toContain("Lara");
});

test("F98: the agents under a computer can be carried only where a move is offered", () => {
  const data = team([record("s1", "a")], [agent("Kai", "s1")]);
  const Row = ({ offered }: { offered: boolean }) => {
    const moves = useTransfers({ field: "subscriptionId", data, change: noop, locked: false, source: () => "", targets: [] });
    return <MachineRow data={data} item={data.machines[0]!} go={noop} moving={{}} moves={offered ? moves : undefined}
      opened toggle={noop} />;
  };
  expect(render(<Row offered />)).toContain('draggable="true"');
  expect(render(<Row offered />)).toContain('aria-haspopup="dialog"');
  expect(render(<Row offered={false} />)).toContain("Kai");
  expect(render(<Row offered={false} />)).not.toMatch(/draggable="true"|aria-haspopup="dialog"/);
});

const plus = (data: Directory) =>
  render(<AddComputer data={data} entry={entries(data, data.subscriptions)[0]!} item={data.subscriptions[0]!} add={noop} />);

test("F100: the plus waits for a computer the subscription is not on", () => {
  const data = team([record("s1", "a")]);
  data.machines[1]!.online = true;
  expect(plus(data)).toContain('aria-label="Подключить ещё один компьютер"');
  expect(plus(data)).not.toContain("disabled");
  // Offline, or already there: nothing to add.
  data.machines[1]!.online = false;
  expect(plus(data)).toContain("disabled");
  // Nothing signed in to take the sign-in from.
  data.machines[1]!.online = true;
  data.subscriptions[0]!.limitsState = "signed-out";
  expect(plus(data)).toContain("disabled");
  // Another person's subscription has none.
  data.members.push({ id: "captain", name: "Cap", role: "Captain", kind: "human" });
  expect(plus(data)).toBe("");
});

test("the plus offers the person's own computers only", () => {
  const data = team([record("s1", "a", { ownerId: "captain" })]);
  data.members = [
    { id: "captain", name: "Cap", role: "Captain", kind: "human" },
    { id: "vasya", name: "Vasya", role: "Member", kind: "human" },
  ];
  Object.assign(data.machines[1]!, { online: true, ownerId: "vasya" });
  expect(plus(data)).toContain("disabled");
  data.machines[1]!.ownerId = "captain";
  expect(plus(data)).not.toContain("disabled");
});

test("F100: a sign-in asked for as one more computer makes one subscription of both records", () => {
  const data = team([record("s1", "a", { group: undefined, cap: 80 })]);
  const asked = record("s2", "b", { group: "s1", profileId: undefined });
  const { subscriptions } = confirmSubscription(data, asked, "p2", "ru").directory;
  expect(subscriptions.map((s) => [s.id, s.group])).toEqual([["s1", "s1"], ["s2", "s1"]]);
  expect(entries(data, subscriptions)).toHaveLength(1);
  // Signing in again keeps the group.
  const again = confirmSubscription({ ...data, subscriptions }, record("s3", "b", { group: undefined }), "p2", "ru");
  expect(again.directory.subscriptions.map((s) => s.group)).toEqual(["s1", "s1"]);
});

test("F100: a hire waiting on a record goes with its fresh sign-in", () => {
  const data = team([record("s1", "a"), record("s2", "b")]);
  const waits = (id: string) => ({ id, person: agent(id, id), profileId: "p1" });
  const fresh = confirmSubscription({ ...data, hiring: [waits("s1"), waits("s2")] }, data.subscriptions[0]!, "p2", "ru");
  expect(fresh.directory.hiring!.map((hire) => hire.profileId)).toEqual(["p2", "p1"]);
});

test("F100: deleting takes every sign-in off its computer and leaves its agents with none", async () => {
  const data = team(
    [record("s1", "a"), record("s2", "b"), record("s3", "a", { group: undefined, reserveId: "s1" })],
    [agent("Kai", "s1", { machineId: "a" }), agent("Mira", "s3", { homeSubscriptionId: "s2" })],
  );
  const remove = vi.fn(async () => undefined);
  const all = data.subscriptions.slice(0, 2);
  expect(await takeOff(data, all, remove)).toEqual({ gone: ["s1", "s2"] });
  expect(remove.mock.calls).toEqual(all.map((s) => [s]));
  const next = withoutSubscriptions(data, ["s1", "s2"]);
  expect(next.subscriptions).toEqual([expect.not.objectContaining({ reserveId: expect.anything() })]);
  expect(next.members[1]!.subscriptionId).toBeUndefined();
  expect(next.members[1]!.machineId).toBeUndefined();
  expect(next.members[2]).toMatchObject({ subscriptionId: "s3" });
  expect(next.members[2]).not.toHaveProperty("homeSubscriptionId");
  // Nobody will choose a model for who waited on it: the server counts such a hire as failed.
  const hires = ["s1", "s3"].map((id) => ({ id: "h" + id, person: agent("New " + id, id), profileId: "p" }));
  expect(withoutSubscriptions({ ...data, hiring: hires }, ["s1"]).hiring!.map((h) => h.unfit)).toEqual([true, undefined]);
  // A turn of the second is running: the first is gone, the second stays in the list.
  const busy = new Error("busy");
  remove.mockReset().mockResolvedValueOnce(undefined).mockRejectedValueOnce(busy);
  expect(await takeOff(data, all, remove)).toEqual({ gone: ["s1"], failure: busy });
});

test("F100: the open record of a subscription is taken off last, so that a refusal has a card to be read on", async () => {
  const data = team([record("s1", "a"), record("s2", "b"), record("s3", "a", { group: undefined })]);
  const order = withItsOthers(data.subscriptions, data.subscriptions[0]!);
  expect(order.map((s) => s.id)).toEqual(["s2", "s1"]);
  const remove = vi.fn().mockRejectedValue(new Error("offline"));
  expect((await takeOff(data, order, remove)).gone).toEqual([]);
});

test("F100: a sign-in lost on the second computer: both lists say so and open that computer's record", () => {
  const data = team([record("s1", "a"), record("s2", "b", { limitsState: "signed-out" })]);
  const row = entries(data, data.subscriptions)[0]!;
  expect(standsFor(row).id).toBe("s2");
  expect(list(data)).toContain("Нужен вход");
  // Beside the card of another subscription the press on this row leads there too.
  data.subscriptions.push(record("s3", "a", { group: undefined, provider: "Codex", name: "Codex" }));
  const narrow = render(<View directory={data} tab="subscriptions" initialCardId="s3" />);
  expect(narrow.slice(0, narrow.indexOf("<h3"))).toContain("Нужен вход");
  expect(shownRows(data, [data.subscriptions[0]!]).map((r) => r.records.length)).toEqual([2]);
});

test("F100: beside an open card a subscription is one row, and the card leads to its other computers", () => {
  const data = team([record("s1", "a"), record("s2", "b")], [agent("Kai", "s1"), agent("Lara", "s2")]);
  const html = render(<View directory={data} tab="subscriptions" initialCardId="s2" />);
  const narrow = html.slice(0, html.indexOf("<h3"));
  // One row, selected by its second record, with both computers in its line.
  expect(narrow.match(/aria-current="true"/g)).toHaveLength(1);
  expect(narrow.match(/<strong>Claude<\/strong>/g)).toHaveLength(1);
  expect(text(narrow)).toContain("Pro, Tablet");
  // The card: its own computer stands in the tile, the block names only the other one.
  const card = html.slice(html.indexOf("<h3"));
  const others = card.slice(card.indexOf("Другие компьютеры"), card.indexOf("</section>"));
  expect(text(others)).toContain("Pro");
  expect(others).not.toContain("Tablet");
  expect(text(card.slice(0, card.indexOf("Сотрудники"))).match(/Tablet/g)).toHaveLength(1);
  const alone = render(<View directory={team([record("s1", "a")])} tab="subscriptions" initialCardId="s1" />);
  expect(alone).not.toContain("Другие компьютеры");
});

test("F100: records already there that are of one account join as whole groups, once", () => {
  const lone = (id: string, machineId: string, more: Partial<Connection> = {}) => record(id, machineId, { group: undefined, ...more });
  const accountOf = (s: Connection) => (s.id === "far" ? undefined : "one");
  // `far` is the third record of `b`'s group, on a computer that does not answer.
  const list = [
    lone("a", "a", { enabled: false, cap: 80 }), record("b", "b", { enabled: false, cap: 30 }),
    record("far", "c"), lone("o", "d", { ownerId: "1" }),
  ];
  const next = joinedByAccount(list, accountOf)!;
  expect(next.map((s) => [s.group, s.cap, s.enabled])).toEqual([
    ["a", 30, true], ["a", 30, true], ["a", 30, true], [undefined, undefined, true],
  ]);
  expect(joinedByAccount(next, accountOf)).toBeUndefined();
  // Each has its own reserve: of two subscriptions they stay apart, of one they join.
  const spare = (id: string, group?: string) => record(id, "a", { group, provider: "Codex" });
  const two = [lone("a", "a", { reserveId: "r" }), lone("b", "b", { reserveId: "q" })];
  const own = (s: Connection) => (s.provider === "Claude" ? "one" : undefined);
  expect(joinedByAccount([...two, spare("r"), spare("q")], own)).toBeUndefined();
  expect(joinedByAccount([...two, spare("r", "s"), spare("q", "s")], own)![1]!.group).toBe("a");
});

test("F100: a group that holds a sign-in of another known account is not moved", () => {
  const lone = record("a", "a", { group: undefined });
  const list = [lone, record("b", "b"), record("other", "c")];
  expect(joinedByAccount(list, (s) => (s.id === "other" ? "two" : "one"))).toBeUndefined();
});

test("F100: a reserve among the joined records is none, and the reserve outside them is the one of all", () => {
  const lone = (id: string, machineId: string, reserveId: string) => record(id, machineId, { group: undefined, reserveId });
  const spare = record("q", "b", { group: undefined, provider: "Codex" });
  const accountOf = (s: Connection) => (s.provider === "Claude" ? "one" : undefined);
  const next = joinedByAccount([lone("a", "a", "b"), lone("b", "b", "q"), spare], accountOf)!;
  expect(next.map((s) => [s.group, s.reserveId])).toEqual([["a", "q"], ["a", "q"], [undefined, undefined]]);
  const own = joinedByAccount([lone("a", "a", "b"), record("b", "b", { group: undefined })], accountOf)!;
  expect(own.map((s) => [s.group, s.reserveId])).toEqual([["a", undefined], ["a", undefined]]);
});
