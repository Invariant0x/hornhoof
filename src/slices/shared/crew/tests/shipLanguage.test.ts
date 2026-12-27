import { expect, test } from "vitest";
import type { Directory } from "@contract";
import { mergePeople } from "../ui/web/people";
import { inLanguage } from "../ui/web/savedTeam";

const zone = "Europe/Lisbon";
const crew: Directory = { members: [], subscriptions: [], machines: [], timeZone: zone };

test("a ship without a language gets the one of the page, so the server's letters are written in it", () => {
  expect(inLanguage(crew, "ru", false, zone)).toEqual({ ...crew, locale: "ru" });
  expect(inLanguage(crew, "en", false, zone)).toEqual({ ...crew, locale: "en" });
});

test("a second device in another language leaves the ship's language; one picked by hand changes it", () => {
  expect(inLanguage({ ...crew, locale: "ru" }, "en", false, zone)).toBeUndefined();
  expect(inLanguage({ ...crew, locale: "ru" }, "pt-BR", false, zone)).toBeUndefined();
  expect(inLanguage({ ...crew, locale: "ru" }, "en", true, zone)?.locale).toBe("en");
});

test("nothing is written when the record already says it, or there is no record yet", () => {
  expect(inLanguage({ ...crew, locale: "ru" }, "ru", true, zone)).toBeUndefined();
  expect(inLanguage(undefined, "ru", true, zone)).toBeUndefined();
});

test("the page's copy of the crew keeps the ship's language, so its next save does not erase it", () => {
  const session = { user: { id: "captain", name: "Иван" }, members: [{ id: "captain", name: "Иван", owner: true }] };
  expect(mergePeople({ ...crew, locale: "ru" }, session as never).locale).toBe("ru");
});

test("the ship learns the zone of the captain's page, whatever the language", () => {
  const told = inLanguage({ ...crew, locale: "ru" }, "en", false, "Asia/Tokyo");
  expect(told).toEqual({ ...crew, locale: "ru", timeZone: "Asia/Tokyo" });
});
