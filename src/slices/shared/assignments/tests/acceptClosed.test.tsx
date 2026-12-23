import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Directory, WorkItem } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import { Panel } from "../ui/web/view";
import { directoryIndex } from "../ui/web/model";

// F07 (97, 103, 104): a task with a repository is not accepted while nothing confirms the project's checks
// (tests are not run by the executor) and never by hand past the review; the card says so in its words and
// offers no way round. A task without a repository is accepted as before.
const team: Directory = {
  members: [
    { id: "cap", name: "Captain", kind: "human", role: "Owner" },
    { id: "dev", name: "Dev", kind: "agent", role: "Engineer" },
  ],
  subscriptions: [],
  machines: [],
};
const dev: WorkItem = {
  id: "t-dev",
  title: "Fix the footer",
  detail: "",
  ownerIds: ["dev"],
  status: "active",
  repository: { departmentId: "web", repositoryId: "site" },
  output: { text: "Patch", agentId: "dev", at: 1000 },
};
const plain: WorkItem = { ...dev, id: "t-plain", repository: undefined };

function card(item: WorkItem, language: Language) {
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Panel
        item={item}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(team, [item])}
        directory={team}
        draft={false}
        assignOnly={false}
        canWrite
        owner
        guided={false}
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
      />
    </LocaleProvider>,
  );
}

const words: [Language, RegExp, RegExp][] = [
  [
    "ru",
    /тесты проекта не запускались/,
    /<button[^>]*disabled=""[^>]*>.*Принять и завершить/,
  ],
  [
    "en",
    /project tests were not run/,
    /<button[^>]*disabled=""[^>]*>.*Accept and complete/,
  ],
  [
    "pt-BR",
    /os testes do projeto não foram executados/,
    /<button[^>]*disabled=""[^>]*>.*Aceitar e concluir/,
  ],
];

test.each(words)(
  "the card of a task with a repository says why it is not accepted (%s) and offers no way round",
  (language, note, button) => {
    const html = card(dev, language);
    expect(html).toMatch(note);
    expect(html).toMatch(button);
    expect(html).not.toContain("<textarea");
    expect(html).not.toMatch(/принять без ревью|accept without review|aceitar sem revisão/i);
    // The card does not tell what it does not know: it points to the copy's card for merge and send.
    expect(html).toMatch(/в карточке копии|copy.s card|cartão da cópia/);
  },
);

test("a task with a repository whose review is approved is closed likewise", () => {
  const approved: WorkItem = {
    ...dev,
    review: {
      reviewerId: "dev",
      status: "approved",
      at: 2000,
      version: { resultHash: "h", at: 1000, commit: "c1" },
    },
  };
  expect(card(approved, "ru")).toMatch(/тесты проекта не запускались/);
});

test("a task without a repository is accepted as before: no note, the button works", () => {
  const html = card(plain, "ru");
  expect(html).not.toMatch(/тесты проекта не запускались/);
  expect(html).not.toMatch(
    /<button[^>]*disabled=""[^>]*>.*Принять и завершить/,
  );
  expect(html).toContain("Принять и завершить");
  expect(html).not.toContain("Статус слияния");
});
