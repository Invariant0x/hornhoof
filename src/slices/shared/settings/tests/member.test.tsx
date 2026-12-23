import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { normalise, submission, versionText } from "../ui/web/model";
import { copy } from "../ui/web/labels";

// F65: a member keeps their own star motion even when the project's ship has no valid name yet.
test("a member's save sends the saved name and the chosen motion; the owner's new name needs a valid one", () => {
  const unnamed = { name: "", motion: true };
  expect(normalise({ name: "", motion: false })).toBeUndefined();
  expect(submission({ name: "", motion: false }, unnamed, true)).toEqual({ name: "", motion: false });
  // The name comes from what is saved, not from the draft.
  expect(submission({ name: "Другое", motion: true }, { name: "Маяк", motion: true }, true)).toEqual({
    name: "Маяк",
    motion: true,
  });
  expect(submission({ name: "x", motion: "yes" } as never, unnamed, true)).toBeUndefined();
  expect(submission({ name: " Маяк ", motion: false }, { name: "Сокол", motion: true }, false)).toEqual({
    name: "Маяк",
    motion: false,
  });
  expect(submission({ name: "", motion: false }, unnamed, false)).toBeUndefined();
});

test("the owner keeps an older saved name when only the motion changes; a changed name is checked again", () => {
  for (const old of ["K", "Keel №1", " Маяк ", "Ship_1"]) {
    const saved = { name: old, motion: true };
    expect(submission({ name: old, motion: false }, saved, false), old).toEqual({ name: old, motion: false });
    expect(submission({ name: old + "?", motion: false }, saved, false), old + "?").toBeUndefined();
  }
  // An empty or too long saved name is not an older rule the server accepts: it must be fixed.
  expect(submission({ name: "", motion: false }, { name: "", motion: true }, false)).toBeUndefined();
  expect(submission({ name: "   ", motion: false }, { name: "   ", motion: true }, false)).toBeUndefined();
  const long = "a".repeat(33);
  expect(submission({ name: long, motion: false }, { name: long, motion: true }, false)).toBeUndefined();
});

test("a member sees why the ship name is read-only, in every language; the owner sees no such note", () => {
  const html = (participant: boolean, initial: "en" | "ru" | "pt-BR") =>
    renderToStaticMarkup(
      <LocaleProvider initial={initial}>
        <View hosted participant={participant} value={{ name: "Маяк", motion: true }} onSave={() => true} />
      </LocaleProvider>,
    );
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(copy[language].ownerNames.length).toBeGreaterThan(10);
    expect(html(true, language)).toContain(copy[language].ownerNames);
    expect(html(true, language)).toMatch(/<input[^>]*readOnly=""/);
    expect(html(false, language)).not.toContain(copy[language].ownerNames);
    expect(html(false, language)).not.toMatch(/<input[^>]*readOnly=""/);
  }
});

test("only a non-empty text version is shown; anything else reads as unavailable", () => {
  expect(versionText({ version: " 0.3.3 " })).toBe("0.3.3");
  for (const reply of [null, undefined, {}, { version: "" }, { version: "  " }, { version: 3 }, { version: { a: 1 } }])
    expect(versionText(reply), JSON.stringify(reply)).toBe("");
});

test("the account email form follows motion for everyone and submits independently of the settings form", () => {
  const page = (participant: boolean, motion: boolean) =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View
          hosted
          participant={participant}
          value={{ name: "Маяк", motion }}
          accountEmail={<form id="email"><input type="email" /><button type="submit">Save email</button></form>}
          onSave={() => true}
        />
      </LocaleProvider>,
    );
  for (const participant of [false, true]) {
    const html = page(participant, true);
    expect(html).not.toContain("Getting started");
    expect(html).toMatch(/role="switch"[^>]*aria-checked="true"/);
    expect(html).toMatch(/Star motion.*<\/form><form id="email">.*<\/form>/);
    expect(html.match(/type="submit"/g)).toHaveLength(1);
    expect(html).not.toContain('form="email"');
  }
  expect(page(false, false)).toMatch(/role="switch"[^>]*aria-checked="false"/);
});

test("every person finds their messenger accounts in their settings, the participant too", () => {
  for (const participant of [false, true]) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View hosted participant={participant} value={{ name: "x", motion: true }} messengers={<p id="messengers" />} onSave={() => true} />
      </LocaleProvider>,
    );
    expect(html).toContain('id="messengers"');
  }
});
