import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider, type Language } from "#locale";
import type { Directory, Member, WorkItem } from "@contract";
import { expect, test } from "vitest";
import { AcceptControls } from "../ui/web/AcceptancePanel";
import ReviewPanel from "../ui/web/ReviewPanel";
import { acceptItem, directoryIndex } from "../ui/web/model";
import { first } from "./support";

const agent = (id: string, name: string, subscriptionId: string, model: string): Member => ({
  id,
  name,
  role: "",
  kind: "agent",
  subscriptionId,
  model,
});
const team: Directory = {
  members: [agent("a", "Ада", "s1", "opus"), agent("r", "Рой", "s2", "gpt"), agent("same", "Сэм", "s1", "opus")],
  subscriptions: [
    { id: "s1", name: "Claude", provider: "Claude", ownerId: "captain", enabled: true },
    { id: "s2", name: "Codex", provider: "Codex", ownerId: "captain", enabled: true },
  ],
  machines: [],
};

const dev: WorkItem = {
  id: "t1",
  title: "Build",
  detail: "",
  status: "active",
  ownerIds: ["a"],
  repository: { departmentId: "d1", repositoryId: "r1" },
  output: { text: "Patch v1", agentId: "a", at: 1000 },
};
const index = directoryIndex(team, [dev]);
const ru = (node: ReactNode, language: Language = "ru") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

test("an acceptance without a valid review carries the owner's reason, a blank one carries nothing", () => {
  const marked = first(acceptItem([dev], dev, undefined, "  Hotfix, checked by hand "), "the accepted task");
  expect(marked.acceptance?.acceptedWithoutReview).toEqual({ reason: "Hotfix, checked by hand" });
  const plain = first(acceptItem([dev], dev, undefined, "   "), "the accepted task");
  expect(plain.acceptance).not.toHaveProperty("acceptedWithoutReview");
});

test("accepting a development task without a valid review asks for the reason and says what it means", () => {
  const html = ru(<AcceptControls item={dev} index={index} disabled={false} needsMark onAccept={() => {}} onError={() => {}} />);
  expect(html).toContain("Нет действительного независимого ревью");
  expect(html).toContain("влить работу нельзя");
  expect(html).toContain("<textarea");
  expect(html).toContain("Принять без ревью");
  expect(html).toMatch(/<button[^>]*disabled=""[^>]*>.*Принять без ревью/);
  const plain = ru(<AcceptControls item={dev} index={index} disabled={false} onAccept={() => {}} onError={() => {}} />);
  expect(plain).not.toContain("<textarea");
  expect(plain).not.toContain("без ревью");
});

test("the review card offers only eligible reviewers and shows where the review stands", () => {
  const offer = ru(<ReviewPanel item={dev} index={index} directory={team} onAssign={() => {}} />);
  expect(offer).toContain("Независимое ревью");
  expect(offer).toContain("Ревью ещё не было.");
  // Who is eligible is review.test's matter; the closed list shows that nobody is chosen yet.
  expect(offer).toContain("Выберите ревьюера");
  expect(offer).toContain("На проверку");
  const readOnly = ru(<ReviewPanel item={dev} index={index} directory={team} />);
  expect(readOnly).not.toContain('aria-haspopup="listbox"');
  const returned: WorkItem = {
    ...dev,
    review: { reviewerId: "r", status: "changes", version: { resultHash: "h", at: 1000 }, notes: "Добавьте тест" },
  };
  const shown = ru(<ReviewPanel item={returned} index={index} directory={team} />);
  expect(shown).toContain("Рой");
  expect(shown).toContain("нужны правки");
  expect(shown).toContain("Добавьте тест");
  const failed: WorkItem = { ...dev, review: { reviewerId: "r", status: "assigned", code: "limit" } };
  expect(ru(<ReviewPanel item={failed} index={index} directory={team} />, "en")).toContain("usage limit");
  // Nobody eligible: it says why instead of an empty choice.
  const lonely: Directory = { ...team, members: team.members.filter((m) => m.id !== "r") };
  expect(ru(<ReviewPanel item={dev} index={index} directory={lonely} onAssign={() => {}} />)).toContain(
    "Нет подходящего ревьюера",
  );
});

test("with one agent aboard the card says there is nobody to check the work", () => {
  const alone: Directory = { ...team, members: team.members.filter((m) => m.id === "a") };
  expect(ru(<ReviewPanel item={dev} index={index} directory={alone} />)).toContain("Нет второго агента");
  expect(ru(<ReviewPanel item={dev} index={index} directory={team} />)).not.toContain("Нет второго агента");
});

test("the architecture reviewer is proposed when eligible, and only until a reviewer is put on the task", () => {
  const architect = { ...agent("arch", "Вера", "s2", "gpt"), skills: ["eng-architecture-check"] };
  const withArchitect = { ...team, members: [...team.members, architect] };
  const card = (item: WorkItem) => ru(<ReviewPanel item={item} index={directoryIndex(withArchitect, [item])} directory={withArchitect} onAssign={() => {}} />);
  expect(card(dev)).toContain(">Вера</span>");
  expect(card({ ...dev, review: { reviewerId: "r", status: "assigned" } })).not.toContain(">Вера</span>");
  const custom = { ...architect, skills: [], customSkills: [{ id: "eng-architecture-check", label: "A", instruction: "Check" }] };
  const withCustom = { ...team, members: [...team.members, custom] };
  expect(ru(<ReviewPanel item={dev} index={directoryIndex(withCustom, [dev])} directory={withCustom} onAssign={() => {}} />)).toContain(
    ">Вера</span>",
  );
  const sameModel = { ...team, members: [...team.members, { ...architect, subscriptionId: "s1", model: "opus" }] };
  expect(ru(<ReviewPanel item={dev} index={index} directory={sameModel} onAssign={() => {}} />)).not.toContain("Вера");
});
