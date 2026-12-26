import { LocaleProvider } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { ExcludeDialog } from "../ui/web/ExcludeDialog";

const dialog = (successors?: { id: string; name: string }[]) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ExcludeDialog name="Mira" successors={successors} busy={false} error="" onCancel={vi.fn()} onConfirm={vi.fn()} />
    </LocaleProvider>,
  );
/** The confirming button is the last one of the dialog. */
const confirm = (html: string) => html.slice(html.lastIndexOf("<button"));

test("F76: the first officer goes only once the next one is chosen", () => {
  const html = dialog([{ id: "ada", name: "Ada" }]);
  expect(html).toContain("New first officer");
  expect(confirm(html)).toContain("disabled");
});

test("F76: any other agent is excluded by the confirmation alone", () => {
  const html = dialog();
  expect(html).not.toContain("New first officer");
  expect(confirm(html)).not.toContain("disabled");
});
