import {
  pollDevice,
  problem,
  PAUSED,
  endpoint,
  chatAt,
  isProviderEndpoint,
  selectedProfile,
  type Catalog,
  type Msg,
} from "../ui/web/client";
import { ApiError } from "#api";
import { describe, expect, test, vi } from "vitest";
import client from "../ui/web/client.ts?raw";
import link from "../ui/web/ProviderLink.tsx?raw";

const consult = (...args: [string, string, Msg[]?, Parameters<typeof chatAt>[4]?]) => chatAt(endpoint, ...args);

test("a long instruction survives preflight with the most recent complete history", async () => {
  const send = vi.fn(
    async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })),
  );
  vi.stubGlobal("fetch", send);
  try {
    const prompt = "я".repeat(100_000);
    const old = { role: "assistant" as const, text: "z".repeat(25_000) };
    const recent = { role: "user" as const, text: "y".repeat(10_000) };
    await consult("main", prompt, [old, recent]);
    const body = String(send.mock.calls[0]![1].body);
    expect(JSON.parse(body)).toMatchObject({ message: prompt, history: [recent] });
    await expect(consult("main", "я".repeat((1 << 20) + 1))).rejects.toThrow();
    await expect(consult("main", "🚀".repeat(1 << 20))).rejects.toThrow(/4 MB/);
    expect(send).toHaveBeenCalledTimes(1);
  } finally {
    vi.unstubAllGlobals();
  }
});

test("consult only sends the explicit profile and bounded history, without switching or retrying", async () => {
  const fetcher = vi.fn(
    async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })),
  );
  vi.stubGlobal("fetch", fetcher);
  try {
    await expect(consult("", "Тест")).rejects.toThrow();
    expect(fetcher).not.toHaveBeenCalled();
    const history = Array.from({ length: 18 }, (_, i) => ({ role: "user" as const, text: String(i) }));
    expect(await consult("main", "Тест", history)).toBe("ok");
    expect(fetcher).toHaveBeenCalledTimes(1);
    const [url, init] = fetcher.mock.calls[0]!;
    expect(url).toBe(endpoint + "/chat");
    expect(init.method).toBe("POST");
    expect(init.mode).toBe("same-origin");
    expect(JSON.parse(String(init.body))).toEqual({
      expectedProfile: "main",
      message: "Тест",
      history: history.slice(-12),
    });
    fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ reply: "Готово" })));
    await consult("main", "План", [], { model: "gpt-5", effort: "high" });
    const options = JSON.parse(String(fetcher.mock.calls.at(-1)![1]?.body));
    expect(options).toMatchObject({ expectedProfile: "main", model: "gpt-5", effort: "high" });
    fetcher.mockResolvedValueOnce(
      new Response(JSON.stringify({ error: "Сменился профиль" }), { status: 409 }),
    );
    await expect(consult("main", "Тест")).rejects.toMatchObject({ status: 409 });
    expect(fetcher).toHaveBeenCalledTimes(3);
  } finally {
    vi.unstubAllGlobals();
  }
});
test("linking verifies the active profile", () => {
  const catalog: Catalog = {
    active: "main",
    profiles: [{ id: "main", name: "Основной", kind: "plan", calls: 0, limit: 0, week: 0 }],
  };
  expect(selectedProfile(catalog, "plan", "main")).toEqual(catalog.profiles[0]);
  expect(() => selectedProfile(catalog, "api")).toThrow();
  expect(() => selectedProfile(catalog, "plan", "other")).toThrow();
});

describe("Claude subscription boundary", () => {
  test("only accepts the pinned CLI challenge without query parameters or redirects", async () => {
    const { isClaudeUrl } = await import("../ui/web/verification");
    const url = "https://claude.ai/oauth/authorize?" + "q".repeat(45);
    expect(isClaudeUrl(url)).toBe(true);
    // `setup-token` prints one character less than `auth login`.
    expect(isClaudeUrl(url.slice(0, -1))).toBe(true);
    for (const candidate of [
      url.slice(0, -2),
      url + "q",
      url + "&return=other",
      url + "#state",
      url.replace("claude.ai", "claude.ai.test"),
      url.replace("https:", "http:"),
    ]) {
      expect(isClaudeUrl(candidate)).toBe(false);
    }
  });
  test("keeps selected profile IDs and provider types separate", () => {
    const catalog: Catalog = {
      active: "p2",
      profiles: [
        { id: "p1", name: "Main", kind: "plan", calls: 1, limit: 4, week: 1 },
        { id: "p2", name: "Other", kind: "claude", calls: 2, limit: 5, week: 1 },
      ],
    };
    expect(selectedProfile(catalog, "claude", "p2").id).toBe("p2");
    expect(() => selectedProfile(catalog, "plan", "p2")).toThrow();
    expect(() => selectedProfile(catalog, "claude", "p1")).toThrow();
  });
});

test("an explicit machine is used exactly once and an invalid base never falls back to the host", async () => {
  const machine = "/api/shared/machines/" + "a3".repeat(32) + "/providers";
  const remote = vi.fn(
    async (_url: string, _init: RequestInit) => new Response(JSON.stringify({ reply: "ok" })),
  );
  vi.stubGlobal("fetch", remote);
  try {
    for (const base of [
      "",
      machine + "/",
      machine + "/../providers",
      "https://remote.example.test" + machine,
      machine + "?url=other",
      machine.replace("a3", "XY"),
    ]) {
      expect(isProviderEndpoint(base)).toBe(false);
      await expect(chatAt(base, "p89", "hello")).rejects.toThrow();
    }
    expect(remote).not.toHaveBeenCalled();
    await chatAt(machine, "p89", "hello", [], { model: "claude-opus", effort: "xhigh" });
    expect(remote).toHaveBeenCalledTimes(1);
    const [path, init] = remote.mock.calls[0]!;
    expect(path).toBe(machine + "/chat");
    expect(JSON.parse(String(init.body))).toMatchObject({
      expectedProfile: "p89",
      model: "claude-opus",
      effort: "xhigh",
    });
  } finally {
    vi.unstubAllGlobals();
  }
});

test("UI errors never expose secrets, keys, or verification URLs", async () => {
  const { problem, request } = await import("../ui/web/client");
  const { ApiError } = await import("#api");

  const rawLeak = new ApiError(502, "failed with Bearer sk-secret-999 and api_key=leak");
  const text = problem(rawLeak);
  expect(text).not.toContain("sk-secret");
  expect(text).not.toContain("Bearer");
  expect(text).not.toContain("api_key");

  const fakeFetch = vi.fn(
    async () =>
      new Response(JSON.stringify({ error: "leaked sk-secret-999 access_token=abc" }), {
        status: 401,
        headers: { "Content-Type": "application/json" },
      }),
  );
  vi.stubGlobal("fetch", fakeFetch);
  try {
    await expect(request(endpoint + "/profiles")).rejects.toSatisfy((err: unknown) => {
      const msg = err instanceof Error ? err.message : String(err);
      return !msg.includes("sk-secret") && !msg.includes("access_token");
    });
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a company pause is shown as a pause, and the sign-in check goes on after it instead of ending", async () => {
  expect(problem(new ApiError(503, PAUSED))).toMatch(/pause/i);
  expect(problem(new ApiError(503, "Other"))).not.toMatch(/pause/i);
  vi.useFakeTimers();
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  const answers = [
    () => new Response(JSON.stringify({ error: PAUSED, code: "paused" }), { status: 503 }),
    () => new Response(JSON.stringify({ status: "connected" })),
  ];
  const send = vi.fn(async () => answers.shift()!());
  vi.stubGlobal("fetch", send);
  const received: string[] = [];
  const failed = vi.fn();
  const stop = pollDevice(
    endpoint,
    (login) => void received.push(login.status),
    failed,
    { expectedProfile: "main", attempt: "owner-0123456789" },
  );
  try {
    await vi.advanceTimersByTimeAsync(2000);
    expect(failed).not.toHaveBeenCalled();
    expect(received).toEqual([]);
    await vi.advanceTimersByTimeAsync(5000);
    expect(received).toEqual(["connected"]);
    expect(failed).not.toHaveBeenCalled();
  } finally {
    stop();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});

// F45 (K7, the owner's word): a sign-in attempt does not survive a reload. The form's effects need a browser and
// this suite has none (renderToStaticMarkup runs no effect), so the text of the three files that hold a ticket is
// read: none of them reaches into browser storage, saves an attempt, or picks one up at mount. What is left is the
// ticket in the page's memory (a ref), which the page's own leaving cancels on the server.
test("a sign-in attempt lives in the page's memory only: no storage, no attempt taken back after a reload", () => {
  for (const [name, source] of [
    ["ProviderLink.tsx", link],
    ["client.ts", client],
  ] as const)
    expect(source, name).not.toMatch(/sessionStorage|localStorage|saveAttempt|takeAttempt|\.\/resume/);
});

test("a lost request or the server's trouble does not end a sign-in the person is approving, until its term", async () => {
  const lost = () => Promise.reject(new TypeError("Failed to fetch"));
  const trouble = async () => new Response("{}", { status: 502 });
  const waiting = async () => new Response(JSON.stringify({ status: "waiting" }), { status: 200 });
  const answers = [lost, trouble, waiting];
  vi.stubGlobal("fetch", vi.fn(() => (answers.shift() ?? lost)()));
  vi.useFakeTimers();
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  const seen = vi.fn(), failed = vi.fn();
  const stop = pollDevice(endpoint, seen, failed, { expectedProfile: "p1", attempt: "a".repeat(16) });
  await vi.advanceTimersByTimeAsync(20_000);
  expect(failed).not.toHaveBeenCalled();
  expect(seen).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(11 * 60_000);
  expect(failed).toHaveBeenCalledTimes(1);
  stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
