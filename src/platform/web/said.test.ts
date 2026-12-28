import { expect, test } from "vitest";
import { say } from "./said";

const table = {
  "The key does not fit": { ru: "Ключ не подходит", "pt-BR": "A chave não serve" },
  "{} is busy: {} holds it": { ru: "{} занят: держит {}", "pt-BR": "{} está ocupado: {} o segura" },
};

test("a sentence is said in the page's language, its values as they came", () => {
  expect(say("The key does not fit", "ru", table)).toBe("Ключ не подходит");
  expect(say("The key does not fit", "en", table)).toBe("The key does not fit");
  // A name that looks like part of the sentence, and like a replacement pattern, stays a name.
  expect(say("Phone is busy: $& holds it holds it", "ru", table)).toBe("Phone занят: держит $& holds it");
  expect(say("The key does not fit is busy: Ada holds it", "pt-BR", table)).toBe("The key does not fit está ocupado: Ada o segura");
});

test("a sentence behind a script error's name is still found", () => {
  expect(say("TypeError: The key does not fit", "ru", table)).toBe("TypeError: Ключ не подходит");
  expect(say("Error: something else", "ru", table)).toBe("Error: something else");
});

test("a translation may take the values in another order", () => {
  const swapped = { "{}: pressed {} on {}.": { ru: "{1}: на {3} нажата {2}.", "pt-BR": "{}: {} em {}." } };
  expect(say("Ada: pressed Down on Mira.", "ru", swapped)).toBe("Ada: на Mira нажата Down.");
});

test("what has no key stays as it is", () => {
  for (const text of ["Ключ не подходит", "report.pdf", "The key does not fit at all"]) expect(say(text, "ru", table)).toBe(text);
});
