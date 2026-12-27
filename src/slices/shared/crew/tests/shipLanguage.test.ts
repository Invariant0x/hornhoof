import { expect, test } from "vitest";
import type { Directory } from "@contract";
import { mergePeople } from "../ui/web/people";
import { inLanguage } from "../ui/web/savedTeam";

const crew: Directory = { members: [], subscriptions: [], machines: [] };

test("a ship without a language gets the one of the page, so the server's letters are written in it", () => {
  expect(inLanguage(crew, "ru", false)).toEqual({ ...crew, locale: "ru" });
  expect(inLanguage(crew, "en", false)).toEqual({ ...crew, locale: "en" });
});

test("a second device in another language leaves the ship's language; one picked by hand changes it", () => {
  expect(inLanguage({ ...crew, locale: "ru" }, "en", false)).toBeUndefined();
  expect(inLanguage({ ...crew, locale: "ru" }, "pt-BR", false)).toBeUndefined();
  expect(inLanguage({ ...crew, locale: "ru" }, "en", true)?.locale).toBe("en");
});

test("nothing is written when the record already says it, or there is no record yet", () => {
  expect(inLanguage({ ...crew, locale: "ru" }, "ru", true)).toBeUndefined();
  expect(inLanguage(undefined, "ru", true)).toBeUndefined();
});

test("the page's copy of the crew keeps the ship's language, so its next save does not erase it", () => {
  const session = { user: { id: "captain", name: "Иван" }, members: [{ id: "captain", name: "Иван", owner: true }] };
  expect(mergePeople({ ...crew, locale: "ru" }, session as never).locale).toBe("ru");
});
