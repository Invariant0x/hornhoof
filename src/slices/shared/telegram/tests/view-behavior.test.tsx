import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { telegram } from "../ui/web/client";
import { words } from "../ui/web/copy";
import ConnectPanel, { TelegramNick } from "../ui/web/view";

const hooks = vi.hoisted(() => ({
  data: null as unknown,
  error: null as string | null,
  calls: 0,
  reread: vi.fn(),
  effects: [] as (() => unknown)[],
  polls: [] as ((signal: AbortSignal) => unknown)[],
}));

vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useEffect: (effect: () => unknown) => void hooks.effects.push(effect),
}));

vi.mock("#api", async (original) => {
  const actual = await original<typeof import("#api")>();
  return {
    ...actual,
    useResource: () => {
      hooks.calls += 1;
      return { data: hooks.data, error: hooks.error, busy: false, run: async () => null, reread: hooks.reread };
    },
    pollVisible: (_interval: number, read: (signal: AbortSignal) => unknown) => {
      hooks.polls.push(read);
      return () => {};
    },
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  hooks.data = null;
  hooks.error = null;
  hooks.calls = 0;
  hooks.reread = vi.fn();
  hooks.effects = [];
  hooks.polls = [];
});

const base = {
  me: "captain",
  nick: "cap_nick",
  linked: true,
  status: "running",
  bot: { username: "hornbot" },
  admin: {
    people: { eve: "eve_nick", oz: "oz_nick" },
    groups: [{ chatId: "-100", title: "Eng", topics: 2 }],
    lacking: null,
    stillInGroup: ["Eve"],
  },
};

function renderPanel(data: unknown, error: string | null = null, paused = false): string {
  hooks.data = data;
  hooks.error = error;
  hooks.effects = [];
  hooks.polls = [];
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ConnectPanel paused={paused} />
    </LocaleProvider>,
  );
}

test("OwnerPanel shows load error and stays empty while loading", () => {
  const errHtml = renderPanel(null, "storage_unavailable");
  expect(errHtml).toContain(words.en.errors.storage_unavailable);
  const idleHtml = renderPanel(null, null);
  expect(idleHtml).not.toContain(words.en.errors.storage_unavailable);
  expect(idleHtml).not.toContain(words.en.loading);
});

test("OwnerPanel hides done, and lacking when revoked, and status/stillInGroup without bot", () => {
  const revoked = renderPanel({ ...base, status: "token_revoked", admin: { ...base.admin, lacking: "not_forum" } });
  expect(revoked).toContain(words.en.errors.token_revoked);
  expect(revoked).not.toContain(words.en.open);
  expect(revoked).not.toContain(words.en.errors.not_forum);
  expect(revoked).not.toContain("https://t.me/hornbot?start=ship");

  const detached = renderPanel({ ...base, status: "telegram_unreachable", bot: null });
  expect(detached).not.toContain(words.en.errors.telegram_unreachable);
  expect(detached).not.toContain("Eve");
});

test("OwnerPanel with lacking fetches resource only once", () => {
  renderPanel({ ...base, admin: { ...base.admin, groups: [], lacking: "not_forum" } });
  expect(hooks.calls).toBe(1);
});

test("OwnerPanel polls overview while setup is open and stops when complete or paused", async () => {
  const unfinished = { ...base, linked: false, admin: { ...base.admin, groups: [], lacking: null, stillInGroup: [] } };
  renderPanel(unfinished);
  hooks.effects.forEach((effect) => effect());
  expect(hooks.polls).toHaveLength(1);
  await hooks.polls[0]!(new AbortController().signal);
  expect(hooks.reread).toHaveBeenCalledTimes(1);

  const done = { ...base, admin: { ...base.admin, stillInGroup: [] } };
  renderPanel(done);
  hooks.effects.forEach((effect) => effect());
  expect(hooks.polls).toHaveLength(0);

  renderPanel(unfinished, null, true);
  hooks.effects.forEach((effect) => effect());
  expect(hooks.polls).toHaveLength(0);
});

test("TelegramNick shows load error", () => {
  hooks.data = null;
  hooks.error = "storage_unavailable";
  const errHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <TelegramNick member="eve" />
    </LocaleProvider>,
  );
  expect(errHtml).toContain(words.en.errors.storage_unavailable);
});

test("the client passes an AbortSignal", async () => {
  const seen: Array<RequestInit | undefined> = [];
  vi.stubGlobal("fetch", async (_url: string, init?: RequestInit) => {
    seen.push(init);
    return new Response(JSON.stringify({ status: "idle", bot: null }), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  });
  await telegram.overview();
  await telegram.connect("123456:token");
  expect(seen[0]?.signal).toBeInstanceOf(AbortSignal);
  expect(seen[1]?.signal).toBeInstanceOf(AbortSignal);
});
