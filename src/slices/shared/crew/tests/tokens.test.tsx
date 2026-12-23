import { isValidElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Directory, TokenPeriods } from "@contract";
import { TokenReport } from "../ui/web/Tokens";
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

test("with no tokens there is one quiet line, and nothing while a long history is still being read", () => {
  const empty: TokenPeriods = { available: true, today: none, week: none, month: none, all: none };
  for (const tokens of [empty, { available: false } as const]) {
    expect(render(tokens)).toContain("No usage seen yet");
    expect(render(tokens)).not.toContain("<dl");
  }
  expect(render({ available: false, counting: true } as TokenPeriods)).toBe("");
  expect(render({ ...empty, counting: true } as TokenPeriods)).toBe("");
});

// Two siblings under one key: React keeps a stale copy on the card, and its limits and reserve show twice.
test("the blocks of a subscription's card have keys of their own", () => {
  const data: Directory = {
    members: [],
    machines: [],
    subscriptions: [{ id: "a", provider: "Claude", name: "Claude", ownerId: "0", enabled: true, profileId: "p", machineId: "local" }],
  };
  const noop = () => undefined;
  let card: ReactElement<{ children: unknown[] }> | undefined;
  function Probe() {
    card = Detail({ data, item: data.subscriptions[0]!, go: noop, edit: noop, change: noop, locked: false, loadTokens: async () => ({ available: false }) }) as typeof card;
    return null;
  }
  renderToStaticMarkup(<Probe />);
  const keys = card!.props.children.flatMap((child) => (isValidElement(child) && child.key !== null ? [child.key] : []));
  expect(keys).toHaveLength(2);
  expect(new Set(keys).size).toBe(2);
});
