import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import { Refusal, SHOWN_FILES, refusalFiles } from "../ui/web/Refusal";
import { TaskCopyView } from "../ui/web/TaskCopy";
import { copy } from "../ui/web/copy";

// copy_has_work: the server's answer carries the files that hold the work (`files: string[]`). The task mode and the
// panel list them under the refusal: up to 20 names as plain text, then "and N more"; long paths wrap. Without files
// the refusal reads as before.

const en = copy.en;
const ru = copy.ru;
const names = (count: number) => Array.from({ length: count }, (_, i) => `src/very/long/path/to/a/module/number-${i + 1}.ts`);
const html = (node: React.ReactNode, locale: "en" | "ru" = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={locale}>{node}</LocaleProvider>);

test("the files of a refusal are only the ApiError's own files (a3576693), never the answer's body", () => {
  const files = ["README.md", "src/a.ts"];
  expect(refusalFiles(Object.assign(new ApiError(409, "has work"), { code: "copy_has_work", files }))).toEqual(files);
  expect(refusalFiles(Object.assign(new ApiError(409, "has work"), { body: { error: "has work", files } }))).toBeUndefined();
  expect(refusalFiles(Object.assign(new Error("has work"), { files }))).toBeUndefined();
  // Not a list of names: nothing.
  expect(refusalFiles(Object.assign(new ApiError(409, "x"), { files: [1, "a"] }))).toBeUndefined();
  expect(refusalFiles(new ApiError(409, "x"))).toBeUndefined();
  expect(refusalFiles(new Error("x"))).toBeUndefined();
});

test("the list is shown under the refusal, the names as plain text", () => {
  const markup = html(<Refusal text={ru.refusals.copy_has_work} files={["README.md", "<b>x</b>.ts"]} t={ru} />, "ru");
  expect(markup).toContain(ru.refusals.copy_has_work);
  expect(markup).toContain("<li>README.md</li>");
  expect(markup).toContain("&lt;b&gt;x&lt;/b&gt;.ts");
  expect(markup).not.toContain("<a ");
});

test("more than 20 names: the first 20, then 'and N more'", () => {
  const markup = html(<Refusal text={en.refusals.copy_has_work} files={names(27)} t={en} />);
  expect(markup.split("<li>").length - 1).toBe(SHOWN_FILES + 1);
  expect(markup).toContain("number-20.ts");
  expect(markup).not.toContain("number-21.ts");
  expect(markup).toContain(en.more(7));
  expect(html(<Refusal text="x" files={names(25)} t={ru} />, "ru")).toContain("и ещё 5");
});

test("without files the refusal reads as before, and the task mode lists the files of its state", () => {
  const plain = html(<Refusal text="Шаг отклонён" t={ru} />, "ru");
  expect(plain).toContain("Шаг отклонён");
  expect(plain).not.toContain("<li>");
  expect(html(<Refusal text="" t={ru} />)).toBe("");
  const task = html(
    <TaskCopyView state={{ loaded: true, error: en.refusals.copy_has_work, files: ["README.md"] }} t={en} locked={false} onStep={() => {}} />,
  );
  expect(task).toContain(en.refusals.copy_has_work);
  expect(task).toContain("<li>README.md</li>");
});
