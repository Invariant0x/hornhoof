import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import { Refusal, reasonPhrase, refusalReason } from "../ui/web/Refusal";
import { TaskCopyView } from "../ui/web/TaskCopy";
import { copy } from "../ui/web/copy";

// integrate's review_required refusal carries `reason` (d74628d3; 7442f502 adds non_text; integrate-refusal.json):
// one code, the review_state's sub-reason when it has one, else its outcome. The card says under the refusal, in plain words of
// every language, what happened and what the owner can do; a code it does not know reads as one general phrase;
// without a reason the refusal is as before.

const CODES = [
  "none", "not_approved", "stale", "model_unconfirmed", "model_facts_unavailable", "not_development", "no_task",
  "unavailable", "review_unverified", "no_packet_turn", "other_commit", "packet_changed", "packet_facts_unavailable",
  "no_packet", "too_large", "sensitive_files", "submodule_changes", "binary_files", "non_text",
  "no_access",
] as const;
const html = (node: React.ReactNode, locale: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={locale}>{node}</LocaleProvider>);

test("every code has its own phrase in every language, none of them the general one", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const t = copy[locale];
    const phrases = CODES.map((code) => reasonPhrase(code, t));
    for (const [i, phrase] of phrases.entries()) {
      expect(phrase, `${locale} ${CODES[i]}`).toBeTruthy();
      expect(phrase, `${locale} ${CODES[i]}`).not.toBe(t.reasonUnknown);
    }
    expect(new Set(phrases).size, locale).toBe(CODES.length);
    if (locale !== "ru") for (const phrase of phrases) expect(phrase, locale).not.toMatch(/[а-яё]/i);
  }
  expect(reasonPhrase("binary_files", copy.ru)).toBe("В изменениях есть двоичные файлы — ревьюер их не видит; проверьте сами.");
});

test("an unknown code, or anything not a code, reads as the general phrase", () => {
  for (const reason of ["brand_new_reason", "toString", "__proto__", "Not A Code", "x".repeat(65)])
    expect(reasonPhrase(reason, copy.en), reason).toBe(copy.en.reasonUnknown);
});

test("the reason is read only from the ApiError's own reason, and only as a string", () => {
  expect(refusalReason(Object.assign(new ApiError(409, "review"), { code: "review_required", reason: "binary_files" }))).toBe("binary_files");
  expect(refusalReason(Object.assign(new ApiError(409, "review"), { reason: 7 }))).toBeUndefined();
  expect(refusalReason(Object.assign(new Error("review"), { reason: "binary_files" }))).toBeUndefined();
  expect(refusalReason(new ApiError(409, "review"))).toBeUndefined();
});

test("the phrase stands under the refusal's text; without a reason the refusal is as before", () => {
  const ru = copy.ru;
  const shown = html(<Refusal text="Нужно ревью" reason="binary_files" t={ru} />, "ru");
  expect(shown).toContain("Нужно ревью");
  expect(shown).toContain(ru.reasons.binary_files);
  expect(shown.indexOf("Нужно ревью")).toBeLessThan(shown.indexOf(ru.reasons.binary_files));
  expect(html(<Refusal text="Нужно ревью" reason="brand_new" t={ru} />, "ru")).toContain(ru.reasonUnknown);
  const plain = html(<Refusal text="Нужно ревью" t={ru} />, "ru");
  expect(plain).not.toContain(ru.reasonUnknown);
  for (const code of CODES) expect(plain).not.toContain(ru.reasons[code]);
  // The task mode shows the reason of its state.
  const task = html(<TaskCopyView state={{ loaded: true, error: "Нужно ревью", reason: "no_packet" }} t={ru} locked={false} onStep={() => {}} />, "ru");
  expect(task).toContain(ru.reasons.no_packet);
});
