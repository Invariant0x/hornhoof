// A proposal whose route changed, whose sender or recipient is gone, or that is not whole is stale: the host closes it
// for good. A plain `unavailable` without a reason is a passing fault and stays open. The refusal words are one
// short sentence each, without colons, in every language.
import { expect, test } from "vitest";
import { isStale, type ConsentPlan, type ConsentRefusal } from "../ui/web/consentPlan";
import { consentWords } from "../ui/web/words";

test("each known refusal is stale", () => {
  for (const reason of ["route_changed", "sender_gone", "recipient_gone", "invalid"] satisfies ConsentRefusal[]) {
    expect(isStale({ kind: "unavailable", reason })).toBe(true);
  }
});

test("unavailable without a reason, and every plan that goes ahead, is not stale", () => {
  const plans: ConsentPlan[] = [
    { kind: "unavailable" },
    { kind: "schedule" },
    { kind: "direct", recipientId: "eng" },
    { kind: "meeting", ids: ["eng"], options: {} },
  ];
  for (const plan of plans) expect(isStale(plan)).toBe(false);
});

const KEYS: (keyof typeof consentWords.en)[] = ["noRoute", "routeChanged", "senderGone", "recipientGone", "consentInvalid", "noIntent", "staleTitle", "closeStale"];

test("the refusal words and the stale labels have no colon, in every language", () => {
  for (const words of [consentWords.en, consentWords.ru, consentWords["pt-BR"]]) {
    for (const key of KEYS) expect([key, words[key]?.includes(":")]).toEqual([key, false]);
  }
});

test("each of them is at most 90 characters", () => {
  for (const words of [consentWords.en, consentWords.ru, consentWords["pt-BR"]]) {
    for (const key of KEYS) expect([key, (words[key] ?? "").length > 0 && (words[key] ?? "").length <= 90]).toEqual([key, true]);
  }
});

test("the stale labels say what the contract asks", () => {
  expect([consentWords.en.staleTitle, consentWords.en.closeStale]).toEqual(["Request no longer valid", "Close"]);
  expect([consentWords.ru.staleTitle, consentWords.ru.closeStale]).toEqual(["Запрос устарел", "Закрыть"]);
  expect([consentWords["pt-BR"].staleTitle, consentWords["pt-BR"].closeStale]).toEqual(["Pedido não é mais válido", "Fechar"]);
});
