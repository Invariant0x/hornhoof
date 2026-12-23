import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { words } from "../ui/web/copy";
import { EntryForm } from "../ui/web/entries";
import View, { Log } from "../ui/web/view";

afterEach(() => vi.unstubAllGlobals());

const shown = (node: React.ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial="ru">{node}</LocaleProvider>);

test("the field of a secret takes several lines and is never filled", () => {
  const entry = { id: "1", name: "GitHub", site: "github.com", login: "ship" };
  const html = shown(<EntryForm entry={entry} busy={false} onSave={() => {}} onCancel={() => {}} />);
  const secret = html.match(/<textarea[^>]*name="secret"[^>]*>([^<]*)<\/textarea>/)!;
  expect(secret[1]).toBe("");
  expect(secret[0]).not.toContain("required");
  expect(html).toContain(words.ru.keep);
});

test("the log says who took an entry, for which task and why", () => {
  const html = shown(
    <Log name="Ключ GitHub" lines={[{ at: 1, kind: "taken", agent: "Лара", task: "T7", reason: "выложить ветку" }]} />,
  );
  expect(html).toContain("Лара · «Ключ GitHub» · выложить ветку · задача T7");
});

test("the screen opens on its own words", () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  const html = shown(<View />);
  expect(html).toContain(words.ru.title);
  expect(html).toContain(words.ru.intro);
});
