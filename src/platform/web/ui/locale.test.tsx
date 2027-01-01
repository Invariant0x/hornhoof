import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider, pageLanguage, useLocale } from "./locale";

afterEach(() => vi.unstubAllGlobals());

function Shown() {
  return <>{useLocale().language}</>;
}
function opened(browser: string, stored: Record<string, string> = {}) {
  vi.stubGlobal("navigator", { language: browser });
  vi.stubGlobal("localStorage", { getItem: (key: string) => stored[key] ?? null, setItem: vi.fn() });
  return renderToStaticMarkup(<LocaleProvider><Shown /></LocaleProvider>);
}

test("the person's own choice in this browser wins over the ship and the browser", () => {
  expect(opened("ru-RU", { "hornhoof.locale.v2": "en" })).toBe("en");
  expect(pageLanguage("en", "ru")).toBe("en");
});

test("without a choice an open ship is read in its own language", () => {
  vi.stubGlobal("navigator", { language: "en-US" });
  expect(pageLanguage(undefined, "ru")).toBe("ru");
});

test("before a ship has a language the browser's is taken, else English", () => {
  expect(opened("ru-RU")).toBe("ru");
  expect(opened("pt-PT")).toBe("pt-BR");
  expect(opened("de-DE")).toBe("en");
});

test("what older pages stored by themselves is not taken for a choice", () => {
  expect(opened("ru", { "hornhoof.locale.v1": "en" })).toBe("ru");
});
