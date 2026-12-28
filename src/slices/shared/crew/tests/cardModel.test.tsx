import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Member, ModelOption } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import { ModelFields } from "../ui/web/CardModel";
import { profileCopy } from "../ui/web/profileCopy";
import { runsOn, type Facts } from "../ui/web/runsOn";

// Only actual settings, catalog models and values the CLI reported are shown.
const lara: Member = { id: "lara", name: "Lara", role: "Developer", kind: "agent", subscriptionId: "ag" };
const live: Facts = { model: "Gemini Neon", effort: "high", modelSource: "cli", effortSource: "cli" };
const cached: Facts = { model: "Gemini Neon", effort: "high", modelSource: "cli-cached", effortSource: "cli-cached" };
// What the server's /models gives for Antigravity: no default.
const served: ModelOption[] = [
  { id: "gemini-4-neon", name: "Gemini Neon", efforts: ["low", "medium", "high", "xhigh"] },
  { id: "gemini-4-flash", name: "Gemini Flash", efforts: ["low", "medium"] },
];
const fields = (member: Member, options: readonly ModelOption[], facts?: Facts, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <ModelFields shown={runsOn(member, "Antigravity", options, facts)} options={options} locked={false} loading={false} patch={() => {}} />
    </LocaleProvider>,
  );
const count = (html: string, part: string) => html.split(part).length - 1;

test("with an empty catalog the card takes the model and effort the CLI said as their values", () => {
  expect(runsOn(lara, "Antigravity", [], live)).toEqual({
    model: { id: "Gemini Neon", name: "Gemini Neon" },
    effort: "high",
    levels: [],
    said: { model: "Gemini Neon", effort: "high", when: "now" },
  });
  expect(runsOn(lara, "Antigravity", [], cached).said.when).toBe("before");
});

test("before the CLI said anything nothing is named: no default the server did not give, no guess", () => {
  expect(runsOn(lara, "Antigravity", [], {})).toEqual({ levels: [], said: {} });
  expect(runsOn(lara, "Antigravity", served, {})).toEqual({ levels: [], said: {} });
});

test("a said model the catalog lists by name is that catalog entry, so its levels can be chosen", () => {
  const shown = runsOn(lara, "Antigravity", served, live);
  expect(shown.model).toEqual({ id: "gemini-4-neon", name: "Gemini Neon" });
  expect(shown.levels).toEqual(served[0]?.efforts);
  expect(shown.effort).toBe("high");
});

test("a person's pick is the setting; what the session runs with differently is still told", () => {
  const shown = runsOn({ ...lara, model: "gemini-4-flash", effort: "low" }, "Antigravity", served, live);
  expect(shown.model).toEqual({ id: "gemini-4-flash", name: "Gemini Flash" });
  expect(shown.effort).toBe("low");
  expect(shown.said).toEqual({ model: "Gemini Neon", effort: "high", when: "now" });
});

test("unknown values stay hidden; only the catalog spinner is shown while loading", () => {
  for (const lang of ["en", "ru", "pt-BR"] as const) {
    expect(fields(lara, [], {}, lang)).toBe("");
    const html = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ModelFields shown={runsOn(lara, "Codex")} options={[]} locked={false} loading patch={() => {}} />
      </LocaleProvider>,
    );
    expect(count(html, 'role="status"')).toBe(1);
    expect(html).not.toMatch(/listbox|CLI|Gemini/);
  }
});

test("a fixed session value is shown once without a redundant caption", () => {
  for (const facts of [live, cached]) {
    const html = fields(lara, [], facts);
    expect(count(html, "Gemini Neon")).toBe(1);
    expect(count(html, ">" + profileCopy.en.levels.high + "<")).toBe(1);
    expect(html).not.toMatch(/<small|listbox|CLI/);
  }
});

test("where the adapter offers a choice both fields are selects showing the said values", () => {
  const html = fields(lara, served, live);
  expect(count(html, 'aria-haspopup="listbox"')).toBe(2);
  expect(html).toMatch(/aria-label="Model"[^>]*>.*?Gemini Neon/);
  expect(html).toMatch(new RegExp(`aria-label="${profileCopy.en.reasoning}"[^>]*>.*?${profileCopy.en.levels.high}`));
});

test("a selected model is visible before the catalog loads and takes priority over a previous session", () => {
  const choice: Member = { ...lara, model: "gemini-4-flash", effort: "low" };
  expect(fields(choice, [], {})).toContain("gemini-4-flash");
  const html = fields(choice, served, live);
  expect(count(html, "Gemini Flash")).toBe(1);
  expect(html).not.toContain("Gemini Neon");
});
