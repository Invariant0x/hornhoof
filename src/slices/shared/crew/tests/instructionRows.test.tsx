import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import type { Member } from "@contract";
import skillCatalog from "../contract/skill-catalog.json";
import { Persona } from "../ui/web/Persona";
import { profileCopy } from "../ui/web/profileCopy";
import { heldFirst } from "../ui/web/instructions";
import { profileOf } from "../ui/web/profiles";

// The owner's refinement of the work instructions: profiles are the area of work, the extra skills are specific rules,
// each section named with a short example; native checkboxes inside their labels; the specific rules fold in their own
// row, folded by default; what the agent holds comes first; the search answers as one types. The checkbox states
// (rest, hover, focus-visible, checked, disabled, forced colors) are drawn in profile.module.css, checked live.
const languages = ["en", "ru", "pt-BR"] as const;
const lara: Member = { id: "lara", name: "Lara", role: "Developer", kind: "agent", subscriptionId: "link", skills: ["eng-testing"], profiles: ["security"] };
const label = (id: string, language: Language = "en") => skillCatalog.find((row) => row.id === id)?.[language][0] ?? id;
const name = (id: string, language: Language = "en") => profileOf(id)?.[language][0] ?? id;
const open = (member: Member, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Persona officerId="mira" member={member} patch={vi.fn()} readOnly={false} initiallyOpen />
    </LocaleProvider>,
  );

test("each section says what it is, with a short example, in every language", () => {
  const expected = {
    en: ["Area of work", "Specific rules"],
    ru: ["Область работы", "Точечные правила"],
    "pt-BR": ["Área de trabalho", "Regras pontuais"],
  };
  for (const language of languages) {
    const text = profileCopy[language];
    expect([text.profiles, text.rules], language).toEqual(expected[language]);
    const html = open(lara, language);
    expect(html, language).toContain(text.profilesExample);
    expect(html, language).toContain(text.rulesExample);
    expect(text.profilesExample, language).toContain(name("software", language));
    expect(text.rulesExample, language).toContain(label("eng-code-review", language));
  }
});

test("every checkbox is a native input inside its label, so a click on the name or Space toggles it", () => {
  const html = open(lara);
  const boxes = html.match(/<input type="checkbox"[^>]*\/>/g) ?? [];
  expect(boxes.length).toBeGreaterThan(0);
  const labelled = html.match(/<label[^>]*><i[^>]*><input type="checkbox"[^>]*\/><b[^>]*><\/b><\/i><span>[^<]+<\/span><\/label>/g) ?? [];
  expect(labelled).toHaveLength(boxes.length);
});

test("«Show» is its own button beside the label: it opens the explanation and never toggles the choice", () => {
  const html = open(lara);
  const show = new RegExp(`<button type="button"[^>]*aria-expanded="false"[^>]*aria-label="${profileCopy.en.view} · ${name("security")}"`);
  expect(html).toMatch(show);
  // No button sits inside a label.
  expect(html).not.toMatch(/<label[^>]*>(?:(?!<\/label>).)*<button/);
});

test("the specific rules fold in their own row, folded by default; the area of work shows what the agent holds first", () => {
  const html = open(lara);
  const fold = new RegExp(`<button type="button"[^>]*aria-expanded="false"[^>]*>(?:(?!</button>).)*${profileCopy.en.rules}`);
  expect(html).toMatch(fold);
  expect(html).not.toContain(">" + label("eng-testing") + "<");
  const first = html.indexOf(">" + name("security") + "<");
  expect(first).toBeGreaterThan(0);
  expect(first).toBeLessThan(html.indexOf(">" + name("software") + "<"));
});

test("the search has no button: it answers as one types", () => {
  const html = open(lara);
  expect(html.match(/type="search"/g)).toHaveLength(1);
  expect(html).not.toMatch(/type="submit"/);
});

test("in both lists what the agent holds comes first, the rest keeps its order", () => {
  expect(heldFirst(["a", "b", "c", "d"], (x) => x === "c" || x === "d")).toEqual(["c", "d", "a", "b"]);
});
