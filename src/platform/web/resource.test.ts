import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, errorCode, useResource } from "./api";

// No DOM here: the hook is called as a function, its state is kept between calls and its effect is run by hand.
const hooks = vi.hoisted(() => ({ cells: [] as unknown[], at: 0, effect: (() => undefined) as () => void | (() => void) }));
const cell = (initial: unknown) => {
  const at = hooks.at++;
  if (!(at in hooks.cells)) hooks.cells[at] = initial;
  return at;
};
vi.mock("react", () => ({
  useState: (initial: unknown) => {
    const at = cell(initial);
    return [hooks.cells[at], (next: unknown) => (hooks.cells[at] = next)];
  },
  useRef: (initial: unknown) => hooks.cells[cell({ current: initial })],
  useEffect: (effect: () => void | (() => void)) => (hooks.effect = effect),
}));
beforeEach(() => (hooks.cells = []));

/** A panel over these answers of its service, in order; `now` is what it shows. */
function panel(...answers: unknown[]) {
  const signals: AbortSignal[] = [];
  const load = async (signal: AbortSignal) => {
    signals.push(signal);
    const next = answers.shift();
    if (next instanceof Error) throw next;
    return next;
  };
  const now = () => {
    hooks.at = 0;
    return useResource(load);
  };
  now();
  return { now, signals, open: () => hooks.effect() as () => void };
}
const settled = () => new Promise((resolve) => setTimeout(resolve));

it("errorCode gives the machine code of a failure and never a sentence", () => {
  expect(errorCode(new ApiError(409, "Данные обновлены", "owner_decision_required"))).toBe("owner_decision_required");
  expect(errorCode(new ApiError(502, "service_unavailable"))).toBe("service_unavailable");
  expect(errorCode(new ApiError(500, "Запрос отклонён. Проверьте доступ."))).toBe("failed");
  expect(errorCode(new Error("Something went wrong."))).toBe("failed");
  expect(errorCode("text")).toBe("failed");
  expect(errorCode(new ApiError(500, "error", "unexpected private detail"))).toBe("failed");
  expect(errorCode(new Error("expired_2"))).toBe("expired_2");
});

it("a panel reads its data; after an action it reads again and gives the answer back", async () => {
  const p = panel("first", "second");
  p.open();
  expect(p.now().data).toBeNull();
  await settled();
  expect(p.now()).toMatchObject({ data: "first", error: null, busy: false });
  const done = p.now().run(async () => "done");
  expect(p.now().busy).toBe(true);
  expect(await done).toBe("done");
  expect(p.now()).toMatchObject({ data: "second", error: null, busy: false });
});

it("a refused action is told, gives nothing back and reads what the service holds; the next one clears it", async () => {
  const refused = new ApiError(409, "Changed by another person", "revision_conflict");
  const p = panel("first", "second", new Error("offline"));
  p.open();
  await settled();
  expect(await p.now().run(() => Promise.reject(refused))).toBeNull();
  expect(p.now()).toMatchObject({ data: "second", error: refused, busy: false });
  const next = p.now().run(async () => true);
  expect(p.now().error).toBeNull();
  await next;
  // A read that failed leaves what is shown.
  expect(p.now()).toMatchObject({ data: "second", error: new Error("offline"), busy: false });
});

it("a panel that is gone hears nothing of its read or its action; one opened anew is not busy", async () => {
  const p = panel("late", "anew", "after");
  const close = p.open();
  let refuse: (error: Error) => void = () => undefined;
  const pending = p.now().run((signal) => {
    expect(signal).toBe(p.signals[0]);
    return new Promise((_, reject) => (refuse = reject));
  });
  close();
  expect(p.signals[0]?.aborted).toBe(true);
  p.open();
  expect(p.now().busy).toBe(false);
  await settled();
  refuse(new Error("aborted"));
  expect(await pending).toBeNull();
  expect(p.now()).toMatchObject({ data: "anew", error: null, busy: false });
});
