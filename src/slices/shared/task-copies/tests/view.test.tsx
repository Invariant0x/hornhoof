import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import TaskCopiesView from "../ui/web/view";
import { copy } from "../ui/web/copy";
import type { TaskCopy } from "../ui/web/client";

const base: TaskCopy = {
  taskId: "t1",
  departmentId: "dept-1",
  repositoryId: "repo-1",
  url: "https://github.com/acme/shop.git",
  base: "main",
  folder: "shop",
  branch: "task-t1",
  preparedAt: 1,
};

test("TaskCopiesView shows each copy with its branch and lets integration follow only a passed check", () => {
  const failed: TaskCopy = {
    ...base,
    taskId: "t2",
    branch: "task-t2",
    check: { head: "abc", passed: false, at: 2, items: [{ name: "merges", ok: false, detail: "README.md" }] },
  };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <TaskCopiesView owner initial={[base, failed]} />
    </LocaleProvider>,
  );
  expect(html).toContain("task-t1");
  expect(html).toContain("task-t2");
  expect(html).toContain("https://github.com/acme/shop.git");
  expect(html).toContain(copy.en.notChecked);
  expect(html).toContain("merges: README.md");
  expect(html).toMatch(/<button[^>]*disabled[^>]*>Integrate<\/button>/);
  expect(html).toMatch(/<button[^>]*disabled[^>]*>Send<\/button>/);
});

test("TaskCopiesView marks integrated, sent and removed copies in every language", () => {
  const sent: TaskCopy = {
    ...base,
    check: { head: "abc", passed: true, at: 2, items: [] },
    integrated: { commit: "1234567890abcdef", at: 3 },
    sent: { commit: "1234567890abcdef", at: 4 },
  };
  const removed: TaskCopy = { ...base, taskId: "t3", branch: "task-t3", removedAt: 5 };
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <TaskCopiesView owner initial={[sent, removed]} />
      </LocaleProvider>,
    );
    expect(html).toContain(copy[locale].title);
    expect(html).toContain(`${copy[locale].sent} · 12345678`);
    expect(html).toContain(copy[locale].removed);
    // A removed copy offers no steps.
    expect(html.split(copy[locale].remove).length).toBe(2);
  }
});

test("TaskCopiesView shows nothing but a note to someone who is not the owner", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <TaskCopiesView owner={false} initial={[base]} />
    </LocaleProvider>,
  );
  expect(html).toContain(copy.ru.ownerOnly);
  expect(html).not.toContain("task-t1");
  expect(html).not.toContain(copy.ru.prepare);
});

test("TaskCopiesView says a copy removed to free up space was, in every language, and that it can be prepared again", () => {
  const forSpace: TaskCopy = { ...base, removedAt: 5, removedWhy: "space" };
  const words = {
    en: "Removed to free up space. You can prepare it again",
    ru: "Убрана: не хватало места. Её можно создать снова",
    "pt-BR": "Removida para liberar espaço. Você pode prepará-la novamente",
  };
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const card = (c: TaskCopy) =>
      renderToStaticMarkup(
        <LocaleProvider initial={locale}>
          <TaskCopiesView owner initial={[c]} />
        </LocaleProvider>,
      );
    expect(card(forSpace)).toContain(words[locale]);
    const byHand = card({ ...base, removedAt: 5 });
    expect(byHand).not.toContain(words[locale]);
    expect(byHand).toContain(`>${copy[locale].removed}</span>`);
  }
});
