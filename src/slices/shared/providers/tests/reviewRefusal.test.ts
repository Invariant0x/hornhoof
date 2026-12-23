import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint } from "../ui/web/client";
import { REVIEW_REFUSALS } from "../ui/web/reviewRefusal";
import * as publicUi from "../ui/web";

// The captain: a reviewer's turn without its packet does not reach the model. The server answers
// 409 {error, code: "review_refused", reason} or 503 {code: "review_unavailable", reason}; the error goes on as it
// is, with its reason (never turned into "busy"), after one request, never again; reviewRefusal reads the reason
// and every reason has its phrase.

afterEach(() => {
  vi.unstubAllGlobals();
});

const reasons = [
  "too_large",
  "non_text",
  "binary_files",
  "submodule_changes",
  "sensitive_files",
  "no_access",
  "no_packet",
  "copies_unavailable",
  "packet_facts_unavailable",
  "request_mismatch",
  "not_on_machine",
] as const;
const languages = ["en", "ru", "pt-BR"] as const;

/** A reviewer's turn through the real chatAt, against a server that answers once with this. */
async function refusedTurn(status: number, body: object) {
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal("fetch", send);
  vi.stubGlobal("document", { documentElement: { lang: "ru" } });
  const error = await chatAt(endpoint, "main", "Review", [], undefined, undefined, "mira", undefined, undefined, "req-1", "t-1", "review").then(
    () => undefined,
    (caught: unknown) => caught,
  );
  return { error, requests: send.mock.calls.length };
}

test("every reason of a refused review has a phrase of its own in en, ru and pt-BR; an unknown code has none", () => {
  expect([...REVIEW_REFUSALS].sort()).toEqual([...reasons].sort());
  for (const language of languages) {
    const seen = new Set<string>();
    for (const reason of reasons) {
      const phrase = publicUi.reviewRefusalPhrase(reason, language);
      expect(phrase, language + " " + reason).toBeTruthy();
      expect(phrase, language + " " + reason).not.toContain(reason);
      seen.add(phrase ?? "");
    }
    expect(seen.size, language).toBe(reasons.length);
  }
  expect(publicUi.reviewRefusalPhrase("not_on_machine", "ru")).toBe(
    "Рецензия на машинах пока не работает. Назначьте рецензента на сервере или проверьте задачу сами.",
  );
  for (const unknown of ["carried", "busy", "", "toString", "__proto__", undefined, 7])
    expect(publicUi.reviewRefusalPhrase(unknown, "en"), String(unknown)).toBeNull();
});

test("409 review_refused no_packet through the real chatAt: the error goes on with its reason, exactly one request", async () => {
  const { error, requests } = await refusedTurn(409, { error: "Нет изменений для проверки.", code: "review_refused", reason: "no_packet" });
  expect(requests).toBe(1);
  expect(error).toBeInstanceOf(ApiError);
  expect(publicUi.reviewRefusal(error)).toBe("no_packet");
  if (!(error instanceof ApiError)) return;
  expect(error.status).toBe(409);
  expect(error.message).toBe("Нет изменений для проверки.");
});

test("503 review_unavailable and every other reason are read the same way; one request each", async () => {
  const unavailable = await refusedTurn(503, { error: "x", code: "review_unavailable", reason: "packet_facts_unavailable" });
  expect(unavailable.requests).toBe(1);
  expect(publicUi.reviewRefusal(unavailable.error)).toBe("packet_facts_unavailable");
  for (const reason of reasons) {
    const { error, requests } = await refusedTurn(409, { error: "x", code: "review_refused", reason });
    expect(requests, reason).toBe(1);
    expect(publicUi.reviewRefusal(error), reason).toBe(reason);
  }
});

test("reviewRefusal: only an ApiError of a review code with a known reason; anything else is no review refusal", async () => {
  const busy = await refusedTurn(409, { error: "busy", code: "busy" });
  expect(busy.requests).toBe(1);
  expect(publicUi.reviewRefusal(busy.error)).toBeUndefined();
  const odd = await refusedTurn(409, { error: "x", code: "review_refused", reason: "carried" });
  expect(publicUi.reviewRefusal(odd.error)).toBeUndefined();
  const other = await refusedTurn(409, { error: "x", code: "copy_has_work", reason: "no_packet" });
  expect(publicUi.reviewRefusal(other.error)).toBeUndefined();
  const withReason = (code: unknown, reason: unknown) => Object.assign(new ApiError(409, "x"), { code, reason });
  expect(publicUi.reviewRefusal(withReason("review_refused", "no_access"))).toBe("no_access");
  expect(publicUi.reviewRefusal(withReason("review_refused", "toString"))).toBeUndefined();
  expect(publicUi.reviewRefusal(withReason("review_refused", 1))).toBeUndefined();
  expect(publicUi.reviewRefusal(Object.assign(new Error("x"), { code: "review_refused", reason: "no_packet" }))).toBeUndefined();
  expect(publicUi.reviewRefusal(undefined)).toBeUndefined();
});
