import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Member } from "@contract";
import profileCatalog from "../contract/profile-catalog.json";
import { Persona } from "../ui/web/Persona";
import { profileCopy } from "../ui/web/profileCopy";
import css from "../ui/web/profile.module.css";

// F06 P3 (PROFILES.md «Без дублей и переполнений»): the labels of the work instructions are short in every language,
// and a long one wraps inside its own row. The wrapping itself is CSS (profile.module.css, `.choice`), checked live.
const languages = ["en", "ru", "pt-BR"] as const;
const length = (text: string) => [...text].length;
const LIMIT = { name: 36, alias: 32, section: 90 };

test("every profile name, alias and section text fits its limit in every language", () => {
  const long: string[] = [];
  for (const language of languages) {
    for (const profile of profileCatalog) {
      const name = profile[language][0] ?? "";
      if (!name || length(name) > LIMIT.name) long.push(`${language} name ${profile.id}: ${name}`);
      for (const alias of profile.aliases[language]) if (length(alias) > LIMIT.alias) long.push(`${language} alias ${profile.id}: ${alias}`);
    }
    const text = profileCopy[language];
    for (const key of ["profiles", "profilesExample", "rules", "rulesExample"] as const)
      if (length(text[key]) > LIMIT.section) long.push(`${language} ${key}: ${text[key]}`);
  }
  expect(long).toEqual([]);
});

test("each profile and rule is a row of its own: the name wraps inside the label, «Show» stays beside it", () => {
  const member: Member = { id: "lara", name: "Lara", role: "Developer", kind: "agent", subscriptionId: "link", skills: ["eng-testing"] };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="pt-BR">
      <Persona officerId="mira" member={member} patch={vi.fn()} readOnly={false} initiallyOpen rulesOpen />
    </LocaleProvider>,
  );
  const rows = html.split(`<div class="${css.choice}">`).slice(1);
  expect(rows.length).toBeGreaterThan(profileCatalog.length - 1);
  for (const row of rows) {
    // label > input + name, then the buttons as the row's own children
    expect(row).toMatch(/^<label[^>]*><i[^>]*><input type="checkbox"[^>]*\/><b[^>]*><\/b><\/i><span>[^<]+<\/span><\/label><button/);
  }
});
