import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider, type Language } from "#locale";
import type { Directory, WorkItem } from "@contract";
import { expect, test } from "vitest";
import { AcceptControls, AcceptedSummary } from "../ui/web/AcceptancePanel";
import Goals from "../ui/web/Goals";
import View from "../ui/web/view";
import {
  acceptItem,
  canAcceptTask,
  clean,
  directoryIndex,
  equalContributions,
  replaceItem,
  TaskError,
  validateContributions,
  visibleRows,
} from "../ui/web/model";

const team: Directory = {
  members: [
    { id: "a", name: "Анна", kind: "human", role: "Редактор" },
    { id: "b", name: "Марс", kind: "agent", role: "Аналитик", subscriptionId: "s" },
  ],
  subscriptions: [{ id: "s", name: "Смена", ownerId: "b", provider: "Local", enabled: true }],
  machines: [],
};

const baseTask: WorkItem = {
  id: "work",
  title: "Проверка отчёта",
  detail: "Глава два",
  status: "active",
  ownerIds: ["a", "b"],
};

const renderLang = (language: Language, node: ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

test("difficulty 1-10 and readiness criteria validate, preserve across edits, and render in three languages", () => {
  const rated: WorkItem = {
    ...baseTask,
    id: "rated",
    difficulty: 7,
    acceptanceCriteria: "Verify exact checksum",
    goalId: "g1",
  };
  expect(replaceItem([], rated, false)[0]?.difficulty).toBe(7);
  expect(replaceItem([], { ...rated, difficulty: 1 }, false)[0]?.difficulty).toBe(1);
  expect(replaceItem([], { ...rated, difficulty: 10 }, false)[0]?.difficulty).toBe(10);
  for (const bad of [0, 11, 3.5, -1, "5" as unknown as number]) {
    expect(() => replaceItem([], { ...rated, difficulty: bad }, false)).toThrow(TaskError);
  }
  const reopened = replaceItem([rated], { ...rated, status: "pending", goalId: "g2" }, false)[0]!;
  expect(reopened.difficulty).toBe(7);
  expect(reopened.acceptanceCriteria).toBe("Verify exact checksum");
  expect(reopened.goalId).toBe("g2");
  expect(
    visibleRows([rated], directoryIndex(team, [rated]), { ...clean, query: "checksum" }),
  ).toHaveLength(1);

  const withOut: WorkItem = { ...rated, output: { text: "ok", agentId: "b", at: 10 } };
  const plainDone = replaceItem([withOut], { ...withOut, status: "done" }, false)[0]!;
  expect(plainDone.status).toBe("done");
  expect(plainDone.acceptance).toBeUndefined();

  for (const [language, label] of [
    ["en", "Difficulty: 7/10"],
    ["ru", "Сложность: 7/10"],
    ["pt-BR", "Complexidade: 7/10"],
  ] as const) {
    const boardHtml = renderLang(language, <View items={[rated]} directory={team} onSave={async () => true} />);
    expect(boardHtml).toContain("7/10");
    expect(boardHtml).toContain(label);
    const goalsHtml = renderLang(
      language,
      <Goals
        subgoals={[{ id: "g1", title: "Nav", reason: "Why" }]}
        rows={visibleRows([rated], directoryIndex(team, [rated]), clean)}
        open={() => {}}
      />,
    );
    expect(goalsHtml).toContain("7/10");
  }
});

test("acceptance fails closed unless owner is explicitly true, defaults to equal split, and validates shares", () => {
  const ready: WorkItem = {
    ...baseTask,
    difficulty: 6,
    output: { text: "Report ready", agentId: "b", at: 55 },
  };
  expect(canAcceptTask(ready, { canWrite: true })).toBe(false);
  expect(canAcceptTask(ready, { owner: false, canWrite: true })).toBe(false);
  expect(canAcceptTask(ready, { owner: true, canWrite: true })).toBe(true);
  // Done by the first officer's word, the captain may still accept it.
  expect(canAcceptTask({ ...ready, status: "done" }, { owner: true, canWrite: true })).toBe(true);
  expect(canAcceptTask(ready, { owner: true, canWrite: false })).toBe(false);
  expect(canAcceptTask({ ...ready, output: undefined }, { owner: true, canWrite: true })).toBe(false);

  const eq = equalContributions(["a", "b", "c"], "b");
  expect(eq).toEqual([
    { memberId: "b", share: 34 },
    { memberId: "a", share: 33 },
    { memberId: "c", share: 33 },
  ]);
  expect(validateContributions(eq, ["b", "a", "c"])).toBe(true);
  expect(validateContributions([{ memberId: "a", share: 90 }], ["a"])).toBe(false);
  expect(validateContributions([{ memberId: "x", share: 100 }], ["a"])).toBe(false);

  const [accepted] = acceptItem([ready], ready);
  expect(accepted?.status).toBe("done");
  expect(accepted?.acceptance?.contributions).toEqual([
    { memberId: "b", share: 50 },
    { memberId: "a", share: 50 },
  ]);
  expect(canAcceptTask(accepted!, { owner: true, canWrite: true })).toBe(false);

  const edited = replaceItem([accepted!], { ...accepted!, status: "active", difficulty: 2 }, false)[0]!;
  expect(edited.acceptance).toEqual(accepted?.acceptance);

  const idx = directoryIndex(team, [accepted!]);
  const controlsHtml = renderLang(
    "ru",
    <AcceptControls item={ready} index={idx} disabled={false} onAccept={() => {}} onError={() => {}} />,
  );
  expect(controlsHtml).toContain("Принять и завершить");
  expect(controlsHtml).toContain("Изменить доли");
  expect(controlsHtml).toContain("Марс 50%");

  const summaryHtml = renderLang(
    "ru",
    <AcceptedSummary acceptance={{ ...accepted!.acceptance!, acceptedAt: 100 }} index={idx} />,
  );
  expect(summaryHtml).toContain("Результат принят");
  expect(summaryHtml).toContain("Принятая сложность");
  expect(summaryHtml).toContain("6/10");

  const cardHtml = renderLang("ru", <View items={[accepted!]} directory={team} owner={false} onSave={async () => true} />);
  expect(cardHtml).toContain('aria-label="Результат принят"');
});
