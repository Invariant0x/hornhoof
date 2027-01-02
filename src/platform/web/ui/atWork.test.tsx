import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import { AtWork, Portrait, WorkLine, useAtWork } from "./controls";

function Person({ id }: { id: string }) {
  const working = useAtWork(id);
  return <Portrait name={id} online working={working} />;
}

test("one at work wears the sign in the place of the online dot, one online without a turn does not", () => {
  const html = renderToStaticMarkup(<AtWork.Provider value={new Map([["ada", undefined]])}><Person id="ada" /></AtWork.Provider>);
  expect(html).toContain("data-work-sign");
  expect(html).not.toContain("data-online");
  const idle = renderToStaticMarkup(<AtWork.Provider value={new Map([["ada", undefined]])}><Person id="leo" /></AtWork.Provider>);
  expect(idle).not.toContain("data-work-sign");
  expect(idle).toContain('data-online="true"');
});

test("the words name what is worked on, or say that somebody works", () => {
  const said = (task?: string, quiet?: boolean) =>
    renderToStaticMarkup(<LocaleProvider initial="en"><WorkLine task={task} quiet={quiet} /></LocaleProvider>);
  expect(said("Chart the route")).toContain("Working on: Chart the route");
  expect(said(undefined, true)).toContain(">Working<");
});

test("without a task of the board the line says the letter the turn is about, with one the task still", () => {
  const letters = new Map([["ada", { from: "Ivan", text: "Collect the data" }], ["leo", { from: null, text: "Check the mail" }]]);
  const said = (of: string, task?: string) => renderToStaticMarkup(
    <LocaleProvider initial="en"><AtWork.Provider value={letters}><WorkLine of={of} task={task} /></AtWork.Provider></LocaleProvider>,
  );
  expect(said("ada")).toContain(">For Ivan: Collect the data<");
  expect(said("leo")).toContain(">Check the mail<");
  expect(said("ada", "Chart the route")).toContain(">Working on: Chart the route<");
  expect(said("bo")).toContain(">Working<");
});

test("the ship's free moment is named in the language of the screen", () => {
  const letters = new Map([["ada", { from: null, text: "A moment of your own", moment: true }]]);
  const said = (language: "en" | "ru" | "pt-BR") => renderToStaticMarkup(
    <LocaleProvider initial={language}><AtWork.Provider value={letters}><WorkLine of="ada" /></AtWork.Provider></LocaleProvider>,
  );
  expect(said("en")).toContain(">A free moment<");
  expect(said("ru")).toContain(">Свободная минута<");
  expect(said("pt-BR")).toContain(">Um momento livre<");
});
