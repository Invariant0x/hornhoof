import view from "../ui/web/view.tsx?raw";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import TaskCopiesView from "../ui/web/view";
import { TaskCopyView } from "../ui/web/TaskCopy";
import { refusalText, stepRefusal, taskCopy } from "../ui/web/oneTask";
import { Refusal } from "../ui/web/Refusal";
import { copy } from "../ui/web/copy";
import { ENDPOINT, type TaskCopy } from "../ui/web/client";

// F07 9: the card of an integrated copy says in which state its project's checks are (the server's `checkRun`):
// none, running, expired, waits for delivery (with a button to deliver), delivered with its result, or stale;
// send is explained while the checks have not passed and been delivered. Each word is said in every language
// and no state is read as another.

afterEach(() => {
  vi.unstubAllGlobals();
});

const base: TaskCopy = {
  taskId: "t1",
  departmentId: "dept-1",
  repositoryId: "repo-1",
  url: "https://github.com/acme/shop.git",
  base: "main",
  folder: "shop",
  branch: "task-t1",
  preparedAt: 1,
  check: { head: "abc", passed: true, at: 2, items: [] },
  integrated: { commit: "1234567890abcdef", at: 3 },
};
const html = (node: React.ReactNode, locale: "en" | "ru" | "pt-BR") =>
  renderToStaticMarkup(<LocaleProvider initial={locale}>{node}</LocaleProvider>);
const card = (checkRun: string | undefined, locale: "en" | "ru" | "pt-BR", extra: Partial<TaskCopy> = {}) =>
  html(<TaskCopiesView owner initial={[{ ...base, checkRun, ...extra }]} />, locale);

const STATES = [
  ["none", "checkRunNone"],
  ["running", "checkRunRunning"],
  ["expired", "checkRunExpired"],
  ["waits", "checkRunWaits"],
  ["delivered:passed", "checkRunPassed"],
  ["delivered:failed", "checkRunFailed"],
  ["delivered:timeout", "checkRunTimeout"],
  ["delivered:error", "checkRunError"],
  ["refused:receipt_stale", "checkRunStale"],
] as const;

test("every state of the checks is said in its own words in every language, and never as another's", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const words = copy[locale] as unknown as Record<string, string>;
    const phrases = STATES.map(([, key]) => words[key]);
    expect(new Set(phrases).size).toBe(STATES.length);
    for (const [state, key] of STATES) {
      const markup = card(state, locale);
      expect(words[key], `${locale} ${key}`).toBeTruthy();
      expect(markup).toContain(words[key]);
      for (const other of phrases.filter((p) => p !== words[key])) {
        // A phrase that is part of another's (a shorter one) is not told apart by containment.
        if (!words[key]?.includes(other ?? "")) expect(markup).not.toContain(other);
      }
    }
  }
});

test("the deliver button is offered only while a receipt waits, and is a step the owner presses", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const words = copy[locale] as unknown as Record<string, string>;
    expect(words.deliver, locale).toBeTruthy();
    const waiting = card("waits", locale);
    expect(waiting).toMatch(new RegExp(`<button[^>]*>${words.deliver}</button>`));
    for (const [state] of STATES.filter(([s]) => s !== "waits")) {
      expect(card(state, locale)).not.toContain(`>${words.deliver}</button>`);
    }
    // No state, no button (a server that does not say).
    expect(card(undefined, locale)).not.toContain(`>${words.deliver}</button>`);
  }
});

test("send is explained while the checks have not passed and been delivered, and only then", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const words = copy[locale] as unknown as Record<string, string>;
    expect(words.sendClosed, locale).toBeTruthy();
    for (const state of ["none", "running", "expired", "waits", "delivered:failed", "delivered:timeout", "delivered:error", "refused:receipt_stale"]) {
      expect(card(state, locale), `${locale} ${state}`).toContain(words.sendClosed);
    }
    expect(card("delivered:passed", locale)).not.toContain(words.sendClosed);
    // A copy that was sent, removed or not yet integrated says nothing of the checks.
    const sent = { sent: { commit: "1234567890abcdef", at: 4 } };
    for (const extra of [sent, { removedAt: 5 }, { integrated: null }]) {
      const markup = card("none", locale, extra);
      expect(markup).not.toContain(words.sendClosed);
      expect(markup).not.toContain(words.checkRunNone);
    }
  }
});

test("the refusals of delivery and of send are said in the slice's own words in every language", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    for (const code of ["tests_unconfirmed", "no_receipt", "receipt_stale", "rules_changed", "review_stale"]) {
      const error = Object.assign(new ApiError(409, "server text"), { code });
      const words = copy[locale].refusals as Record<string, string>;
      expect(words[code], `${locale} ${code}`).toBeTruthy();
      expect(refusalText(error, copy[locale])).toBe(words[code]);
    }
  }
});

type Reply = { status: number; body: unknown };
function server(replies: Record<string, Reply[]>) {
  const asked: string[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const line = (init?.method ?? "GET") + " " + url;
    asked.push(line);
    const queue = replies[line] ?? [];
    const next = queue.length > 1 ? queue.shift() : queue[0];
    if (!next) throw new TypeError("offline");
    return new Response(JSON.stringify(next.body), { status: next.status });
  });
  return asked;
}
const status = { present: true, head: "abc", baseHead: "abc", ahead: 0, uncommitted: [] };
const shown = (one: TaskCopy) => ({ status: 200, body: { revision: 1, copy: one, status } });

test("deliver is one explicit POST, the copy is read again and then says it is delivered", async () => {
  const waiting = { ...base, checkRun: "waits" };
  const delivered = { ...base, checkRun: "delivered:passed" };
  const asked = server({
    ["GET " + ENDPOINT + "/t1"]: [shown(delivered)],
    ["POST " + ENDPOINT + "/t1/deliver"]: [
      { status: 200, body: { outcome: "delivered", checks: { run: "a".repeat(32), seq: 1, commit: "1234567890abcdef", round: 1, result: "passed", at: 5 } } },
    ],
  });
  const one = taskCopy("t1", copy.en, [waiting]);
  expect(one.get().copy?.checkRun).toBe("waits");
  await one.act("deliver");
  expect(asked).toEqual(["POST " + ENDPOINT + "/t1/deliver", "GET " + ENDPOINT + "/t1"]);
  expect(one.get().copy?.checkRun).toBe("delivered:passed");
  expect(one.get().error).toBeUndefined();
});

test("a refused delivery is said plainly, the copy is read again and the button stays", async () => {
  const waiting = { ...base, checkRun: "waits" };
  const asked = server({
    ["GET " + ENDPOINT + "/t1"]: [shown(waiting)],
    ["POST " + ENDPOINT + "/t1/deliver"]: [{ status: 409, body: { error: "x", code: "rules_changed" } }],
  });
  const one = taskCopy("t1", copy.ru, [waiting]);
  await one.act("deliver");
  expect(one.get().error).toBe(copy.ru.refusals.rules_changed);
  expect(one.get().copy?.checkRun).toBe("waits");
  expect(asked).toEqual(["POST " + ENDPOINT + "/t1/deliver", "GET " + ENDPOINT + "/t1"]);
});

// F07 (the machines): a merge whose agents are not all on this machine (or of whom nothing is known) waits for the
// machine: the card says so with the reason, offers neither deliver nor send, and a refused deliver or send says it in
// the slice's own words with the reason's phrase, never in the server's English.

const MACHINE_REASONS = ["no_crew", "executors_unknown", "no_agent", "unbound", "foreign", "offline", "revoked"] as const;
const LOCALES = ["en", "ru", "pt-BR"] as const;
const words = (locale: (typeof LOCALES)[number]) => copy[locale] as unknown as Record<string, unknown>;
const phrases = (locale: (typeof LOCALES)[number]) => (words(locale).machineReasons ?? {}) as Record<string, string>;
const button = (label: unknown) => new RegExp(`<button[^>]*>${String(label)}</button>`);

test("the words for the machine are there in every language: one line, seven reasons, one general phrase", () => {
  for (const locale of LOCALES) {
    const w = words(locale);
    expect(w.checkRunWaitsMachine, `${locale} line`).toBeTruthy();
    expect(w.machineReasonUnknown, `${locale} general`).toBeTruthy();
    expect(Object.keys(phrases(locale)).sort(), locale).toEqual([...MACHINE_REASONS].sort());
    const all = [...Object.values(phrases(locale)), w.machineReasonUnknown];
    expect(new Set(all).size, locale).toBe(MACHINE_REASONS.length + 1);
    expect((w.refusals as Record<string, string>).other_machine, `${locale} refusal`).toBeTruthy();
    // The line is its own: none of the other states' lines.
    for (const [, key] of STATES) expect(w.checkRunWaitsMachine, `${locale} ${key}`).not.toBe(w[key]);
  }
});

test("a merge that waits for the machine says so and why in every language, and offers neither deliver nor send", () => {
  for (const locale of LOCALES) {
    const w = words(locale);
    for (const reason of MACHINE_REASONS) {
      const markup = card(`waits_machine:${reason}`, locale);
      expect(markup, `${locale} ${reason}`).toContain(String(w.checkRunWaitsMachine));
      expect(markup, `${locale} ${reason}`).toContain(phrases(locale)[reason] ?? "no phrase");
      for (const other of MACHINE_REASONS.filter((r) => r !== reason)) expect(markup).not.toContain(phrases(locale)[other] ?? "no phrase");
      expect(markup).not.toContain(String(w.checkRunWaits));
      expect(markup).not.toMatch(button(w.deliver));
      expect(markup).not.toMatch(button(w.send));
    }
    // The buttons are there in the states that are not this one, so the absence above means something.
    expect(card("none", locale)).toMatch(button(w.send));
    expect(card("waits", locale)).toMatch(button(w.deliver));
  }
});

test("a reason the card does not know, or none, reads as the general phrase and is never empty", () => {
  for (const locale of LOCALES) {
    const w = words(locale);
    for (const state of ["waits_machine:brand_new", "waits_machine:", "waits_machine", "waits_machine:__proto__"]) {
      const markup = card(state, locale);
      expect(markup, `${locale} ${state}`).toContain(String(w.checkRunWaitsMachine));
      expect(markup, `${locale} ${state}`).toContain(String(w.machineReasonUnknown));
      for (const known of Object.values(phrases(locale))) expect(markup).not.toContain(known);
    }
  }
});

test("a refused deliver or send for the machine is said in the slice's words with the reason's phrase", async () => {
  const waiting = { ...base, checkRun: "waits_machine:foreign" };
  for (const locale of LOCALES) {
    const w = words(locale);
    for (const step of ["deliver", "send"] as const) {
      for (const reason of [...MACHINE_REASONS, "brand_new"]) {
        server({
          ["GET " + ENDPOINT + "/t1"]: [shown(waiting)],
          ["POST " + ENDPOINT + "/t1/" + step]: [{ status: 409, body: { error: "server text", code: "other_machine", reason } }],
        });
        const one = taskCopy("t1", copy[locale], [waiting]);
        await one.act(step);
        const state = one.get();
        expect(state.error, `${locale} ${step} ${reason}`).toBe((w.refusals as Record<string, string>).other_machine);
        expect(state.reason).toBe(reason);
        const markup = html(<TaskCopyView state={state} t={copy[locale]} locked={false} onStep={() => {}} />, locale);
        expect(markup).not.toContain("server text");
        expect(markup, `${locale} ${step} ${reason}`).toContain(phrases(locale)[reason] ?? String(w.machineReasonUnknown));
        // The review's general phrase is for the review's reasons, never for this.
        expect(markup).not.toContain(copy[locale].reasonUnknown);
      }
    }
  }
});

// F07 (the machines), the same words wherever a step is refused: the task card and the list of copies say a refused
// step by one function (`stepRefusal`), so the code travels with the reason and the phrase is the machine's.

const refused = (code: string, reason?: string, message = "server text") =>
  Object.assign(new ApiError(409, message), { code, ...(reason ? { reason } : {}) });

test("a refused step is the slice's words, its files, its reason and its code, from one function", () => {
  for (const locale of LOCALES) {
    const t = copy[locale];
    const got = stepRefusal(refused("other_machine", "foreign"), t);
    expect(got, locale).toEqual({ error: t.refusals.other_machine, files: undefined, reason: "foreign", code: "other_machine" });
    expect(stepRefusal(refused("tests_unconfirmed"), t).error).toBe(t.refusals.tests_unconfirmed);
    // A code the slice has no words for says the server's text; a plain error its message; anything else, "refused".
    expect(stepRefusal(refused("brand_new_code", "x"), t)).toMatchObject({ error: "server text", code: "brand_new_code", reason: "x" });
    expect(stepRefusal(new Error("boom"), t)).toMatchObject({ error: "boom", code: undefined, reason: undefined });
    expect(stepRefusal("odd", t).error).toBe(t.refused);
  }
});

test("the reason of other_machine is the machine's phrase, and without its code it would be the review's: the code travels", () => {
  for (const locale of LOCALES) {
    const t = copy[locale];
    const withCode = html(<Refusal text="x" reason="foreign" code="other_machine" t={t} />, locale);
    expect(withCode).toContain(t.machineReasons.foreign);
    expect(withCode).not.toContain(t.reasonUnknown);
    const without = html(<Refusal text="x" reason="foreign" t={t} />, locale);
    expect(without).not.toContain(t.machineReasons.foreign);
  }
});

test("the list of copies says its refusals by the same function and hands the code to the refusal", () => {
  expect(view).toContain("stepRefusal(");
  expect(view).toMatch(/<Refusal[^>]*\bcode=\{/);
  expect(view).not.toContain("String(err)");
});

test("the reason executors_unknown says what is the matter and gives no advice that does not work", () => {
  expect(copy.en.machineReasons.executors_unknown).toBe("It is not recorded who worked on this merge.");
  expect(copy.ru.machineReasons.executors_unknown).toBe("Не записано, кто работал над этим слиянием.");
  expect(copy["pt-BR"].machineReasons.executors_unknown).toBe("Não está registrado quem trabalhou nesta integração.");
});
