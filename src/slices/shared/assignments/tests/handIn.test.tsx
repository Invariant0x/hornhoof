import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, HandIn, WorkItem } from "@contract";
import {
  HandInStatus,
  retryHelps,
  handInAgain,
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

const refused: HandIn = { outcome: "refused", reason: "storage" };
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
      "Сервер не смог сохранить изменения — не сдано, изменения в копии",
    );
    for (const words of [handInWords.en, handInWords.ru, handInWords["pt-BR"]]) {
      for (const reason of ["no_room", "busy", "storage", undefined, "something_new"]) {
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
    const retry: HandInRetry = { ask: async () => refused, apply: async () => true };
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HandInStatus item={task(refused)} retry={retry} locked={false} />
      </LocaleProvider>,
    );
    expect(html).toContain("Сервер не смог сохранить изменения");
    expect(html).toContain("Повторить сдачу");
    expect(html).not.toContain("storage");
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
        item={task(refused)}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(dir, [task(refused)])}
        draft={false}
        assignOnly={false}
        canWrite
        owner
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
        handIn={{ ask, apply: async () => true }}
      />,
    );
    expect(html).toContain("data-hand-in");
    expect(html).toContain("Retry hand-in");
    expect(html.match(/<dialog /g)).toHaveLength(1);
    const accepted = renderToStaticMarkup(
      <Panel
        item={task({ outcome: "taken", commit: "c1" })}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(dir, [task()])}
        draft={false}
        assignOnly={false}
        canWrite
        owner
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
  test("the answer is saved into the task; an ask or a save that fails is said", async () => {
    const taken: HandIn = { outcome: "taken", commit: "c2" };
    const ask = async () => taken;
    const apply = vi.fn(async () => true);
    expect(await handInAgain({ ask, apply }, task(refused))).toBeUndefined();
    expect(apply).toHaveBeenCalledWith(task(refused), taken);
    expect(await handInAgain({ ask: async () => Promise.reject(Error("offline")), apply }, task(refused))).toBe("retry");
    expect(apply).toHaveBeenCalledTimes(1);
    for (const failing of [async () => false, async () => Promise.reject(Error("offline"))])
      expect(await handInAgain({ ask, apply: failing }, task(refused))).toBe("save");
    expect(handInWords.ru.unsaved).toBe("Не удалось сохранить результат сдачи");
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
      <HandInStatus item={task(handIn)} retry={{ ask: async () => handIn, apply: async () => true }} locked={false} />,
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
