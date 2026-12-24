import { isValidElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Directory, TokenPeriods } from "@contract";
import { readTogether, together, TokenReport, Tokens } from "../ui/web/Tokens";
import { Detail } from "../ui/web/view";

const none = { input: 0, output: 0, cacheRead: 0, cacheWrite: null };
const render = (tokens: TokenPeriods) => renderToStaticMarkup(<TokenReport tokens={tokens} />);

test("a period shows one short number, its parts as shares of a bar and the exact figures as text", () => {
  const today = { input: 2, output: 1_023, cacheRead: 21_000, cacheWrite: 255 };
  const html = render({ available: true, today, week: none, month: none, all: { ...today, output: 3_000_000_000 } });
  expect(html).toContain("<b>22.3K</b>");
  expect(html).toContain("<b>3B</b>");
  expect(html).toContain("input\u00a02 · output\u00a01,023 · cache\u00a021,255");
  expect(html).toContain('data-part="0" style="flex-grow:2"');
  expect(html).toContain('data-part="2" style="flex-grow:21255"');
});

test("a part that is zero has no piece of the bar, and a part nobody tells is not named", () => {
  const only = { input: 5, output: 0, cacheRead: null, cacheWrite: null };
  const html = render({ available: true, today: only, week: only, month: only, all: only });
  expect(html).toContain("input\u00a05 · output\u00a00<");
  expect(html.match(/flex-grow/g)).toHaveLength(4);
});

test("with no tokens there is one quiet line", () => {
  const empty: TokenPeriods = { available: true, today: none, week: none, month: none, all: none };
  for (const tokens of [empty, { available: false } as const]) {
    expect(render(tokens)).toContain("No usage seen yet");
    expect(render(tokens)).not.toContain("<dl");
  }
});

test("a subscription on two computers shows what it spent on both", () => {
  const here = { input: 5, output: 1, cacheRead: null, cacheWrite: null };
  const there = { input: 7, output: 2, cacheRead: 30, cacheWrite: null };
  const report = (all: typeof here | typeof there): TokenPeriods => ({ available: true, today: none, week: all, month: all, all });
  const both = { input: 12, output: 3, cacheRead: 30, cacheWrite: null };
  expect(together([report(here), { available: false }, report(there)])).toEqual({ available: true, today: none, week: both, month: both, all: both });
  expect(together([{ available: false }])).toEqual({ available: false });
});

test("a computer that does not answer is left out of the sum and named; with none answering there is no block", async () => {
  const five = { input: 5, output: 0, cacheRead: null, cacheWrite: null };
  const report: TokenPeriods = { available: true, today: five, week: five, month: five, all: five };
  const at = (machineId: string) => ({ ...claude, id: machineId, machineId });
  const load = async (account: { machineId?: string }) => {
    if (account.machineId === "asleep") throw new Error("offline");
    return account.machineId === "unsigned" ? undefined : report;
  };
  const signal = new AbortController().signal;
  const read = await readTogether([at("local"), at("asleep"), at("unsigned")], load, signal);
  expect(read?.tokens).toEqual(report);
  expect(read?.missing.map((a) => a.machineId)).toEqual(["asleep", "unsigned"]);
  expect(await readTogether([at("asleep")], load, signal)).toBeUndefined();
  const unread = await readTogether([at("local"), at("broken")], async (account) =>
    account.machineId === "broken" ? { available: false, unread: true } : report, signal);
  expect(unread?.tokens).toEqual(report);
  expect(unread?.missing.map((a) => a.machineId)).toEqual(["broken"]);
  const html = renderToStaticMarkup(<TokenReport tokens={report} without={["Mini", "Air"]} />);
  expect(html).toContain("<p>without Mini, Air</p>");
  expect(render(report)).not.toContain("without");
});

/** The card of the first subscription, as elements. */
function cardOf(subscriptions: Directory["subscriptions"]) {
  const data: Directory = { members: [], machines: [], subscriptions };
  const noop = () => undefined;
  let card: ReactElement<{ children: unknown[] }> | undefined;
  function Probe() {
    card = Detail({ data, item: subscriptions[0]!, go: noop, edit: noop, change: noop, locked: false, loadTokens: async () => ({ available: false }) }) as typeof card;
    return null;
  }
  renderToStaticMarkup(<Probe />);
  return card!.props.children.filter((child) => isValidElement(child));
}
const claude = { id: "a", provider: "Claude", name: "Claude", ownerId: "0", enabled: true, profileId: "p", machineId: "local" };

test("the card asks every computer of its subscription for the tokens, and no other subscription", () => {
  const list = [{ ...claude, group: "a" }, { ...claude, id: "b", machineId: "far", group: "a" }, { ...claude, id: "c" }];
  const block = cardOf(list).find((child) => child.type === Tokens) as ReactElement<{ accounts: typeof list }>;
  expect(block.props.accounts.map((s) => s.id).sort()).toEqual(["a", "b"]);
});

// Two siblings under one key: React keeps a stale copy on the card, and its limits and reserve show twice.
test("the blocks of a subscription's card have keys of their own", () => {
  const keys = cardOf([claude]).flatMap((child) => (child.key !== null ? [child.key] : []));
  expect(keys).toHaveLength(2);
  expect(new Set(keys).size).toBe(2);
});
