import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { expect, test } from "vitest";
import Goals from "../ui/web/view";

const render = (title: string) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Goals title={title} onOverview={() => {}} onDiscuss={() => {}} />
    </LocaleProvider>,
  );

test("the display says the goal, and that it waits for one without it", () => {
  expect(render("Launch")).toContain(">Launch</strong>");
  expect(render("")).toContain('aria-label="Defining the goal… · Open overview"');
});
