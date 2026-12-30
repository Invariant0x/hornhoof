import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import Repository, { words } from "../ui/web/view";

afterEach(() => vi.unstubAllGlobals());

test("the form asks for a link, a branch and a key of the vault, never the key itself", () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Repository />
    </LocaleProvider>,
  );
  for (const word of [words.ru.title, words.ru.url, words.ru.branch, words.ru.add]) expect(html).toContain(word);
  expect(html).not.toContain('type="password"');
});
