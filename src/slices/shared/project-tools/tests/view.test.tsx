import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import type { Display, Tool } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Screen } from "../ui/web/Display";
import ProjectTools from "../ui/web/view";
import { ToolCard } from "../ui/web/ToolCard";

const shown: Display = {
  name: "HUD",
  summary: "Coins",
  rows: [
    { label: "ETH", value: "3 100", change: 0.4 },
    { label: "BTC", value: "67 000", change: -1.5, points: [1, 3, 2] },
    { label: "A coin with a very long name indeed", value: "0.1234" },
  ],
  checkedAt: Date.UTC(2027, 0, 1, 14, 32),
  stale: false,
};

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
  loaded.data = undefined;
});

const render = (node: React.ReactNode, language: Language = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

describe("the bridge display", () => {
  test("shows the module instead of the goal, and the goal without one", () => {
    const with_ = render(<Screen display={shown} onOpen={() => {}}><p>the goal</p></Screen>);
    expect(with_).not.toContain("the goal");
    expect(with_).toContain("<polyline");
    expect(render(<Screen display={null}><p>the goal</p></Screen>)).toBe("<p>the goal</p>");
  });

  test("draws the first row with points large, and rise and fall with a sign", () => {
    const html = render(<Screen display={shown} />);
    expect(html.indexOf("BTC")).toBeGreaterThan(-1);
    expect(html).toMatch(/data-lead="true"[^>]*title="BTC · 67 000 · ▼-1\.5%"/);
    expect(html).toContain("▲+0.4%");
    expect(html).toContain('data-trend="down"');
    // The whole of a value cut short is on hover.
    expect(html).toContain('title="A coin with a very long name indeed · 0.1234"');
  });

  test("keeps old values with their time and says they are old", () => {
    const html = render(<Screen display={{ ...shown, stale: true }} />, "ru");
    expect(html).toContain("67 000");
    expect(html).toContain('data-stale="true"');
    expect(html).toContain(copy.ru.old);
    expect(render(<Screen display={shown} />, "ru")).not.toContain(copy.ru.old);
  });

  test("shows the summary when there are no rows", () => {
    expect(render(<Screen display={{ ...shown, rows: [] }} />)).toContain(">Coins<");
  });
});

const tool: Tool = {
  id: "hud",
  name: "HUD",
  activeVersion: 2,
  versions: [
    { version: 1, createdAt: 1 },
    { version: 2, createdAt: 2 },
  ],
  lastRunError: "Error: the exchange is down",
};

test("the captain sees the module, turns it off or an earlier version on, and nothing else", () => {
  const html = render(<ToolCard tool={tool} owner paused={false} busy={false} run={async () => null} />);
  const buttons = [...html.matchAll(/<button[^>]*>(?:<[^>]+>)*([^<]*)/g)].map((found) => found[1]);
  expect(buttons).toEqual([copy.en.off, copy.en.code, copy.en.on, copy.en.code]);
  expect(html).toContain("the exchange is down");
  const read = render(<ToolCard tool={tool} owner={false} paused={false} busy={false} run={async () => null} />);
  expect(read).not.toContain(`>${copy.en.off}<`);
});

test("an empty project says so in three languages", () => {
  for (const language of ["en", "ru", "pt-BR"] as const)
    expect(render(<ProjectTools owner />, language)).toContain(copy[language].empty);
});

test("the pause the ship tells now wins over the one the list was read with", () => {
  loaded.data = { paused: true, tools: [tool] };
  const on = (paused?: boolean) =>
    render(<ProjectTools owner paused={paused} />).match(new RegExp(`<button[^>]*>(?:<[^>]+>)*${copy.en.on}<`))?.[0];
  expect(on(false)).not.toContain("disabled");
  expect(on(true)).toContain("disabled");
  expect(on()).toContain("disabled");
});
