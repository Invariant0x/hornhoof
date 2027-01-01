import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import { AtWork, Portrait, WorkLine, useAtWork } from "./controls";

function Person({ id }: { id: string }) {
  const working = useAtWork(id);
  return <Portrait name={id} online working={working} />;
}

test("one at work wears the sign in the place of the online dot, one online without a turn does not", () => {
  const html = renderToStaticMarkup(<AtWork.Provider value={new Set(["ada"])}><Person id="ada" /></AtWork.Provider>);
  expect(html).toContain("data-work-sign");
  expect(html).not.toContain("data-online");
  const idle = renderToStaticMarkup(<AtWork.Provider value={new Set(["ada"])}><Person id="leo" /></AtWork.Provider>);
  expect(idle).not.toContain("data-work-sign");
  expect(idle).toContain('data-online="true"');
});

test("the words name what is worked on, or say that somebody works", () => {
  const said = (task?: string, quiet?: boolean) =>
    renderToStaticMarkup(<LocaleProvider initial="en"><WorkLine task={task} quiet={quiet} /></LocaleProvider>);
  expect(said("Chart the route")).toContain("Working on: Chart the route");
  expect(said(undefined, true)).toContain(">Working<");
});
