import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { client, parseOverview } from "../ui/web/client";
import { words } from "../ui/web/copy";
import ConnectPanel, { TelegramNick } from "../ui/web/view";

const hooks = vi.hoisted(() => ({
  data: null as unknown,
  error: null as string | null,
  calls: 0,
}));

vi.mock("#api", async (original) => {
  const actual = await original<typeof import("#api")>();
  return {
    ...actual,
    useResource: () => {
      hooks.calls += 1;
      return { data: hooks.data, error: hooks.error, busy: false, run: async () => null };
    },
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  hooks.data = null;
  hooks.error = null;
  hooks.calls = 0;
});

const base = {
  me: "captain",
  nick: "cap_nick",
  linked: true,
  status: "running",
  bot: { username: "hornbot" },
  admin: {
    people: { eve: "eve_nick", oz: "oz_nick" },
    groups: [{ chatId: "-100", title: "Eng", topics: 2, blocked: "topic_gone" }],
    lacking: null,
    stillInGroup: ["Eve"],
    stuck: { incoming: 0, outgoing: 0 },
  },
};

function renderPanel(data: unknown, error: string | null = null): string {
  hooks.data = data;
  hooks.error = error;
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ConnectPanel endpoint="/api/shared/telegram" />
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

test("OwnerPanel hides done, lacking and blocked groups when revoked, and status/stillInGroup without bot", () => {
  const revoked = renderPanel(parseOverview({ ...base, status: "token_revoked", admin: { ...base.admin, lacking: "no_supergroup" } }));
  expect(revoked).toContain(words.en.errors.token_revoked);
  expect(revoked).not.toContain(words.en.open);
  expect(revoked).not.toContain(words.en.errors.no_supergroup);
  expect(revoked).not.toContain(words.en.errors.topic_gone);
  expect(revoked).not.toContain("https://t.me/hornbot?start=ship");

  const detached = renderPanel(parseOverview({ ...base, status: "telegram_unreachable", bot: null }));
  expect(detached).not.toContain(words.en.errors.telegram_unreachable);
  expect(detached).not.toContain("Eve");
});

test("OwnerPanel with lacking fetches resource only once", () => {
  renderPanel(parseOverview({ ...base, admin: { ...base.admin, groups: [], lacking: "no_supergroup" } }));
  expect(hooks.calls).toBe(1);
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
  const api = client("/api/shared/telegram");
  await api.overview();
  await api.connect("123456:token");
  expect(seen[0]?.signal).toBeInstanceOf(AbortSignal);
  expect(seen[1]?.signal).toBeInstanceOf(AbortSignal);
});
