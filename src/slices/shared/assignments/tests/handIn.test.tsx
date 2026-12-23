import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, HandIn, WorkItem } from "@contract";
import {
  HandInStatus,
  retryHelps,
  handInRetrier,
  handInText,
  handInWords,
  handedIn,
  withHandIn,
  type HandInRetry,
} from "../ui/web/handIn";
import { Panel } from "../ui/web/view";
import { canAcceptTask, directoryIndex } from "../ui/web/model";

const dir: Directory = {
  members: [
    { id: "cap", name: "Captain", kind: "human", role: "Owner" },
    { id: "dev", name: "Dev", kind: "agent", role: "Engineer", subscriptionId: "sub1" },
  ],
  subscriptions: [
    { id: "sub1", name: "Main", ownerId: "cap", provider: "Local", profileId: "p1", machineId: "m1", enabled: true },
  ],
  machines: [{ id: "m1", name: "Host", platform: "linux", online: true }],
};

const refused: HandIn = { outcome: "refused", reason: "boundary_unavailable" };
const result: WorkItem["output"] = { text: "Patched the footer", agentId: "dev", at: 1000 };
const task = (handIn?: HandIn): WorkItem => ({
  id: "t1",
  title: "Fix the footer",
  detail: "",
  ownerIds: ["dev"],
  status: "active",
  output: result,
  ...(handIn && { handIn }),
});

describe("F91: the hand-in of the executor's turn", () => {

  test("a refused hand-in is said in words of each language, never as its code", () => {
    expect(handInText(handInWords.ru, refused)).toBe(
      "Изоляция агента недоступна — не сдано, изменения в копии",
    );
    for (const words of [handInWords.en, handInWords.ru, handInWords["pt-BR"]]) {
      for (const reason of ["boundary_unavailable", "no_room", "busy", "storage", undefined, "something_new"]) {
        const text = handInText(words, { outcome: "refused", ...(reason && { reason }) });
        expect(text.length).toBeGreaterThan(10);
        expect(text).not.toMatch(/[a-z]+_[a-z]+/);
      }
      // An unknown code gets the general words.
      expect(handInText(words, { outcome: "refused", reason: "something_new" })).toBe(words.general);
    }
    expect(handInWords.ru.general).toBe("Работа не сдана.");
  });

  test("the card shows the refusal and the retry, in the task's own card, only for a refused hand-in", () => {
    const retry: HandInRetry = { ask: async () => refused, apply: () => true };
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HandInStatus item={task(refused)} retry={retry} locked={false} />
      </LocaleProvider>,
    );
    expect(html).toContain("Изоляция агента недоступна");
    expect(html).toContain("Повторить сдачу");
    expect(html).not.toContain("boundary_unavailable");
    expect(html).not.toMatch(/<button[^>]*disabled/);
    // Locked (paused, running, no right to write): the retry waits.
    const locked = renderToStaticMarkup(<HandInStatus item={task(refused)} retry={retry} locked />);
    expect(locked).toMatch(/<button[^>]*disabled/);
    // Without the host's port: the refusal, no retry.
    const bare = renderToStaticMarkup(<HandInStatus item={task(refused)} locked={false} />);
    expect(bare).toContain("data-hand-in");
    expect(bare).not.toContain("<button");
    // Taken, unchanged, no hand-in at all: nothing.
    for (const item of [task({ outcome: "taken", commit: "c1" }), task({ outcome: "unchanged" }), task()]) {
      expect(renderToStaticMarkup(<HandInStatus item={item} retry={retry} locked={false} />)).toBe("");
    }
  });

  test("a hand-in that brought no new commit is said on the card, whatever the agent's words", () => {
    const development = { ...task({ outcome: "unchanged", commit: "c1" }), repository: { departmentId: "d1", repositoryId: "r1" } };
    const card = (item: WorkItem) =>
      renderToStaticMarkup(
        <LocaleProvider initial="ru">
          <HandInStatus item={item} locked={false} />
        </LocaleProvider>,
      );
    expect(card(development)).toContain("Новых коммитов нет");
    expect(card({ ...development, handIn: { outcome: "taken", commit: "c2" } })).toBe("");
  });

  test("work not handed in is not ready to accept", () => {
    const flags = { owner: true, canWrite: true };
    expect(canAcceptTask(task(refused), flags)).toBe(false);
    expect(canAcceptTask(task({ outcome: "taken", commit: "c1" }), flags)).toBe(true);
    expect(canAcceptTask(task({ outcome: "unchanged", commit: "c1" }), flags)).toBe(true);
    expect(canAcceptTask(task(), flags)).toBe(true);
    expect(handedIn(task(refused))).toBe(false);
    expect(handedIn(task())).toBe(false);
    expect(handedIn(task({ outcome: "unchanged" }))).toBe(true);
  });

  test("the panel of a refused task offers no acceptance, and its retry asks the host for that task", () => {
    const ask = vi.fn<HandInRetry["ask"]>(async () => refused);
    const html = renderToStaticMarkup(
      <Panel
        directory={dir}
        item={task(refused)}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(dir, [task(refused)])}
        draft={false}
        assignOnly={false}
        canWrite
        owner
        guided={false}
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
        handIn={{ ask, apply: () => true }}
      />,
    );
    expect(html).toContain("data-hand-in");
    expect(html).toContain("Retry hand-in");
    expect(html.match(/role="dialog"/g)).toHaveLength(1);
    const accepted = renderToStaticMarkup(
      <Panel
        directory={dir}
        item={task({ outcome: "taken", commit: "c1" })}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(dir, [task()])}
        draft={false}
        assignOnly={false}
        canWrite
        owner
        guided={false}
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
      />,
    );
    // Acceptance is offered once the work is handed in, not while the hand-in is refused.
    expect(html).not.toContain("Accept and complete");
    expect(accepted).toContain("Accept and complete");
    expect(accepted).not.toContain("data-hand-in");
    expect(ask).not.toHaveBeenCalled();
  });
});

describe("F91: retrying a hand-in", () => {
  test("one retry at a time: a second press while it runs asks nothing", async () => {
    const retrier = handInRetrier();
    let answer: (h: HandIn) => void = () => undefined;
    const ask = vi.fn(() => new Promise<HandIn>((resolve) => (answer = resolve)));
    const apply = vi.fn(async () => true);
    const first = retrier.retry(ask, apply);
    expect(await retrier.retry(ask, apply)).toBe("busy");
    answer({ outcome: "taken", commit: "c2" });
    expect(await first).toBe("done");
    expect(ask).toHaveBeenCalledTimes(1);
    expect(apply).toHaveBeenCalledWith({ outcome: "taken", commit: "c2" });
  });

  test("a closed card applies no late answer; a failed retry leaves the retry free", async () => {
    const retrier = handInRetrier();
    let answer: (h: HandIn) => void = () => undefined;
    const apply = vi.fn(async () => true);
    const late = retrier.retry(() => new Promise<HandIn>((resolve) => (answer = resolve)), apply);
    retrier.cancel();
    answer({ outcome: "taken", commit: "c2" });
    expect(await late).toBe("cancelled");
    expect(apply).not.toHaveBeenCalled();

    const again = handInRetrier();
    expect(await again.retry(async () => Promise.reject(Error("offline")), apply)).toBe("failed");
    expect(await again.retry(async () => ({ outcome: "unchanged", commit: "c1" }), apply)).toBe("done");
    expect(apply).toHaveBeenCalledTimes(1);
  });

  test("the answer goes only onto the same result; the prepared work is not touched", () => {
    const first = task(refused);
    const items = [first, { ...task(), id: "t2" }];
    const next = withHandIn(items, first, { outcome: "taken", commit: "c2" });
    expect(next?.[0]).toEqual({ ...task(), handIn: { outcome: "taken", commit: "c2" } });
    expect(next?.[0]?.output).toEqual(result);
    expect(next?.[1]).toBe(items[1]);
    // The result changed meanwhile (a new turn): the answer is about other work, nothing is written.
    const moved = [{ ...task(refused), output: { ...result, text: "Another patch", at: 2000 } }];
    expect(withHandIn(moved, first, { outcome: "taken" })).toBeUndefined();
    expect(withHandIn([], first, { outcome: "taken" })).toBeUndefined();
  });
});

describe("F91: the copy's gates, said so the owner knows what to do", () => {
  const gates = {
    no_task: { ru: "Задачи больше нет на доске", retry: false },
    no_criteria: { ru: "У задачи нет критерия готовности", retry: true },
    no_manager: { ru: "У исполнителя нет руководителя", retry: true },
    manager_unknown: { ru: "Руководителя исполнителя больше нет в экипаже", retry: true },
    manager_excluded: { ru: "Руководитель исполнителя исключён", retry: true },
    no_copy: { ru: "У задачи нет подготовленной копии", retry: false },
    removed: { ru: "Копия задачи удалена", retry: false },
  };

  test.each(Object.entries(gates))("%s has its own words in each language and says whether a retry helps", (reason, want) => {
    const handIn: HandIn = { outcome: "refused", reason };
    expect(handInText(handInWords.ru, handIn)).toContain(want.ru);
    for (const words of [handInWords.en, handInWords.ru, handInWords["pt-BR"]]) {
      const text = handInText(words, handIn);
      expect(text).not.toBe(words.general);
      // Never the code itself (`removed` is also a plain English word, so only codes with `_` are looked for).
      expect(text).not.toMatch(/[a-z]+_[a-z]+/);
    }
    expect(retryHelps(handIn)).toBe(want.retry);
    const html = renderToStaticMarkup(
      <HandInStatus item={task(handIn)} retry={{ ask: async () => handIn, apply: () => true }} locked={false} />,
    );
    // A retry is offered only where it can mend the refusal; otherwise the words say to run the turn.
    expect(html.includes("Retry hand-in")).toBe(want.retry);
  });

  test("an unknown reason keeps the general words and still offers the retry", () => {
    const handIn: HandIn = { outcome: "refused", reason: "something_new" };
    expect(handInText(handInWords.en, handIn)).toBe(handInWords.en.general);
    expect(retryHelps(handIn)).toBe(true);
  });
});

describe("F91: the retried hand-in waits for its save", () => {
  test("a save that refuses or fails is said, leaves the task as it was and the retry free", async () => {
    for (const apply of [async () => false, async () => Promise.reject(Error("offline"))]) {
      const retrier = handInRetrier();
      expect(await retrier.retry(async () => ({ outcome: "taken", commit: "c2" }), apply)).toBe("unsaved");
      // Free again: the next press asks anew.
      const ask = vi.fn(async (): Promise<HandIn> => ({ outcome: "taken", commit: "c2" }));
      expect(await retrier.retry(ask, async () => true)).toBe("done");
      expect(ask).toHaveBeenCalledTimes(1);
    }
    expect(handInWords.ru.unsaved).toBe("Не удалось сохранить результат сдачи");
  });

  test("while the save runs a second press asks nothing; a closed card neither applies a late answer", async () => {
    const retrier = handInRetrier();
    let saved: (ok: boolean) => void = () => undefined;
    const apply = vi.fn(() => new Promise<boolean>((resolve) => (saved = resolve)));
    const ask = vi.fn(async (): Promise<HandIn> => ({ outcome: "taken", commit: "c2" }));
    const first = retrier.retry(ask, apply);
    await vi.waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(await retrier.retry(ask, apply)).toBe("busy");
    saved(true);
    expect(await first).toBe("done");

    const closed = handInRetrier();
    let answer: (h: HandIn) => void = () => undefined;
    const late = vi.fn(async () => true);
    const pending = closed.retry(() => new Promise<HandIn>((resolve) => (answer = resolve)), late);
    closed.cancel();
    answer({ outcome: "taken", commit: "c3" });
    expect(await pending).toBe("cancelled");
    expect(late).not.toHaveBeenCalled();
  });
});
