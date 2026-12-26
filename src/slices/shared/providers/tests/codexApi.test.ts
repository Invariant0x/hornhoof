import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint, matchesKind, problem, type Kind } from "../ui/web/client";
import { words } from "../ui/web/wording";

// Codex API (contract v2 §0): a profile of its own, chosen by the owner. It matches no other kind. A request a
// profile is not made for is refused by the server (409 profile_not_supported) with words of its own.

afterEach(() => {
  vi.unstubAllGlobals();
});

const KINDS: readonly Kind[] = ["plan", "api", "claude", "kimi", "antigravity", "custom_api", "glm", "local_model", "codex_api"];

test("codex_api matches only itself, both ways", () => {
  for (const other of KINDS) {
    expect(matchesKind("codex_api", other), other).toBe(other === "codex_api");
    expect(matchesKind(other, "codex_api"), other).toBe(other === "codex_api");
  }
});

const SERVER =
  "Профиль не для этой работы: задачи Codex идут через профиль Codex API, у него нет чата и терминала, а подписка ChatGPT работает без задач";

test("a chat on a profile not made for it is 409 profile_not_supported with its own words, never 'the profile changed'", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(JSON.stringify({ error: SERVER, reason: "profile_not_supported" }), { status: 409 })),
  );
  for (const language of ["en", "ru", "pt-BR"] as const) {
    vi.stubGlobal("document", { documentElement: { lang: language } });
    const t = words[language];
    const refused = await chatAt(endpoint, "codex-1", "Привет").then(
      () => undefined,
      (error: unknown) => error,
    );
    expect(refused).toBeInstanceOf(ApiError);
    expect(refused).toMatchObject({ status: 409, reason: "profile_not_supported", message: t.notSupported });
    expect(t.notSupported).not.toBe(t.changed);
    expect(t.notSupported).not.toContain(":");
    const shown = problem(new ApiError(409, SERVER, undefined, undefined, "profile_not_supported"), t);
    expect(shown).toBe(t.notSupported);
  }
  // Another 409 about the profile is still "the profile changed".
  expect(problem(new ApiError(409, "Сменился профиль"), words.ru)).toBe(words.ru.changed);
});
