import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, HandIn, WorkItem } from "@contract";
import {
  HandInStatus,
  handInText,
  handInWords,
  handedIn,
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

  test("the card shows the refusal, in the task's own card, only for a refused hand-in", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HandInStatus item={task(refused)} />
      </LocaleProvider>,
    );
    expect(html).toContain("Сервер не смог сохранить изменения");
    expect(html).not.toContain("storage");
    expect(html).not.toContain("<button");
    // Taken, unchanged, no hand-in at all: nothing.
    for (const item of [task({ outcome: "taken", commit: "c1" }), task({ outcome: "unchanged" }), task()]) {
      expect(renderToStaticMarkup(<HandInStatus item={item} />)).toBe("");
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

  test("the panel of a refused task offers no acceptance", () => {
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
      />,
    );
    expect(html).toContain("data-hand-in");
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
  });
});

describe("F91: the copy's gates, said so the owner knows what to do", () => {
  const gates = {
    no_task: "Задачи больше нет на доске",
    no_copy: "У задачи нет подготовленной копии",
    removed: "Копия задачи удалена",
  };

  test.each(Object.entries(gates))("%s has its own words in each language", (reason, ru) => {
    const handIn: HandIn = { outcome: "refused", reason };
    expect(handInText(handInWords.ru, handIn)).toContain(ru);
    for (const words of [handInWords.en, handInWords.ru, handInWords["pt-BR"]]) {
      const text = handInText(words, handIn);
      expect(text).not.toBe(words.general);
      // Never the code itself (`removed` is also a plain English word, so only codes with `_` are looked for).
      expect(text).not.toMatch(/[a-z]+_[a-z]+/);
    }
  });
});
