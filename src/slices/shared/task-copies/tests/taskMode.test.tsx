import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import TaskCopiesView from "../ui/web/view";
import { TaskCopyView, WorkingCopyButton } from "../ui/web/TaskCopy";
import { refusalText, taskCopy } from "../ui/web/oneTask";
import { copy } from "../ui/web/copy";
import { ENDPOINT, fetchCopy, type TaskCopy } from "../ui/web/client";
import * as slice from "../ui/web/index";

// The task mode (the captain's host shows <TaskCopies key={task.id} owner taskId={task.id} locked={locked} /> to the
// local owner): only that task's copy and its steps, no id to type; nothing without an explicit owner; locked turns
// every step off and says why; a refusal is said plainly, the copy is read again and the step can be pressed again;
// the card going away (or another task's key) aborts what is under way. Without taskId the panel is as it was.

afterEach(() => {
  vi.unstubAllGlobals();
});

const en = copy.en;
const ru = copy.ru;
const t1: TaskCopy = {
  taskId: "t1",
  departmentId: "dept-1",
  repositoryId: "repo-1",
  url: "https://github.com/acme/shop.git",
  base: "main",
  folder: "shop",
  branch: "task-t1",
  preparedAt: 1,
};
const t2: TaskCopy = { ...t1, taskId: "t2", branch: "task-t2" };
const passed: TaskCopy = { ...t1, check: { head: "abc", passed: true, at: 2, items: [] } };

const html = (node: React.ReactNode, locale: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={locale}>{node}</LocaleProvider>);
const buttons = (markup: string) => markup.match(/<button[^>]*>/g) ?? [];

type Reply = { status: number; body: unknown };
/** The server as the client meets it: each "METHOD path" answers from its queue; every request and signal is noted. */
function server(replies: Record<string, (Reply | Promise<Reply>)[]>) {
  const asked: string[] = [];
  const signals: AbortSignal[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const line = (init?.method ?? "GET") + " " + url;
    asked.push(line);
    if (init?.signal) signals.push(init.signal);
    const queue = replies[line] ?? [];
    const next = await (queue.length > 1 ? queue.shift() : queue[0]);
    if (!next) throw new TypeError("offline");
    return new Response(JSON.stringify(next.body), { status: next.status });
  });
  return { asked, signals };
}
const status = { present: true, head: "abc", baseHead: "abc", ahead: 0, uncommitted: [] };
/** `GET /{task}` (the server's show): this task's copy and its status. */
const shown = (one: TaskCopy) => ({ status: 200, body: { revision: 1, copy: one, status } });
const own = (task: string) => "GET " + ENDPOINT + "/" + encodeURIComponent(task);

test("with a taskId only that task's copy and its steps are shown, and there is no id to type", () => {
  const markup = html(<TaskCopiesView owner taskId="t1" initial={[t1, t2]} />);
  expect(markup).toContain("task-t1");
  expect(markup).not.toContain("task-t2");
  expect(markup).not.toContain("<input");
  expect(markup).not.toContain(en.taskId);
  for (const step of [en.review, en.check, en.integrate, en.send, en.remove]) expect(markup).toContain(step);
  // A task without a copy offers to prepare one, still without an id to type.
  const none = html(<TaskCopiesView owner taskId="t3" initial={[t1]} />);
  expect(none).toContain(en.noCopy);
  expect(none).toContain(en.prepare);
  expect(none).not.toContain("<input");
});

test("without an explicit owner the task mode draws nothing (the panel's owner-by-default does not apply)", () => {
  expect(html(<TaskCopiesView taskId="t1" initial={[t1]} />)).toBe("");
  expect(html(<TaskCopiesView owner={false} taskId="t1" initial={[t1]} />)).toBe("");
});

test("locked: every step is disabled and says why; the copy's state is still shown", () => {
  const markup = html(<TaskCopiesView owner locked taskId="t1" initial={[passed]} />, "ru");
  expect(markup).toContain(ru.locked);
  expect(markup).toContain(ru.passed);
  const steps = buttons(markup);
  expect(steps.length).toBe(5);
  for (const button of steps) {
    expect(button).toContain('disabled=""');
    expect(button).toMatch(/aria-describedby="[^"]+"/);
  }
  const none = html(<TaskCopiesView owner locked taskId="t3" initial={[t1]} />, "ru");
  for (const button of buttons(none)) expect(button).toContain('disabled=""');
});

test("a refusal is said plainly, the copy is read again, and pressing again works", async () => {
  const { asked } = server({
    [own("t1")]: [shown(t1)],
    ["POST " + ENDPOINT + "/t1/check"]: [
      { status: 409, body: { error: "Репозиторий отдела изменился", code: "repository_changed" } },
      { status: 200, body: { check: { head: "abc", passed: true, at: 2, items: [] } } },
    ],
  });
  const card = taskCopy("t1", ru);
  await card.load();
  expect(card.get().copy?.taskId).toBe("t1");
  await card.act("check");
  const refused = card.get();
  expect(refused.busy).toBeUndefined();
  expect(refused.error).toBeTruthy();
  const markup = html(<TaskCopyView state={refused} t={ru} locked={false} onStep={() => {}} />, "ru");
  expect(markup).toContain('role="alert"');
  expect(markup).toContain(refused.error ?? "-");
  // The step is offered again.
  expect(buttons(markup).find((b) => !b.includes('disabled=""'))).toBeTruthy();
  expect(asked).toEqual([own("t1"), "POST " + ENDPOINT + "/t1/check", own("t1")]);
  await card.act("check");
  expect(card.get().error).toBeUndefined();
  expect(asked.filter((line) => line.startsWith("POST"))).toHaveLength(2);
});

test("a known refusal code reads in the slice's own words; an unknown one keeps the server's text", () => {
  const coded = Object.assign(new ApiError(409, "copy has work"), { code: "copy_has_work" });
  expect(refusalText(coded, ru)).toBe(ru.refusals.copy_has_work);
  for (const code of ["copy_unverifiable", "turn_running", "copy_outdated", "repository_changed", "busy"] as const)
    expect(refusalText(Object.assign(new ApiError(409, code), { code }), en)).toBe(en.refusals[code]);
  expect(refusalText(new ApiError(409, "База сдвинулась"), ru)).toBe("База сдвинулась");
  expect(refusalText(undefined, ru)).toBe(ru.refused);
});

test("a second press while a step is under way sends nothing more", async () => {
  let open: (reply: Reply) => void = () => {};
  const held = new Promise<Reply>((resolve) => {
    open = resolve;
  });
  const { asked } = server({ [own("t1")]: [shown(passed)], ["POST " + ENDPOINT + "/t1/integrate"]: [held] });
  const card = taskCopy("t1", en);
  await card.load();
  const first = card.act("integrate");
  const second = card.act("integrate");
  expect(card.get().busy).toBe("integrate");
  open({ status: 200, body: { integrated: { commit: "1234567890", at: 3 } } });
  await Promise.all([first, second]);
  expect(asked.filter((line) => line.startsWith("POST"))).toHaveLength(1);
});

test("the card going away (unmount, or another task's key) aborts the read and tells nothing more", async () => {
  let open: (reply: Reply) => void = () => {};
  const held = new Promise<Reply>((resolve) => {
    open = resolve;
  });
  const { signals } = server({ [own("t1")]: [held] });
  const card = taskCopy("t1", en);
  let told = 0;
  card.subscribe(() => told++);
  const reading = card.load();
  await Promise.resolve();
  expect(signals).toHaveLength(1);
  expect(signals[0]?.aborted).toBe(false);
  card.stop();
  expect(signals[0]?.aborted).toBe(true);
  open(shown(t1));
  await reading;
  expect(card.get().loaded).toBe(false);
  expect(told).toBe(0);
  await card.act("check");
  expect(signals).toHaveLength(1);
});

test("without a taskId the panel is as it was: the id field and every copy", () => {
  const markup = html(<TaskCopiesView owner initial={[t1, t2]} />);
  expect(markup).toContain("<input");
  expect(markup).toContain(en.taskId);
  expect(markup).toContain("task-t1");
  expect(markup).toContain("task-t2");
  // The panel still takes the owner by default.
  expect(html(<TaskCopiesView initial={[t1]} />)).toContain("task-t1");
});

test("the short Working copy button speaks every language and carries the branch icon", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const markup = html(<WorkingCopyButton />, locale);
    expect(markup).toContain(copy[locale].workingCopy);
    expect(markup).toContain("<svg");
  }
  for (const locale of ["en", "pt-BR"] as const) {
    const words = [copy[locale].workingCopy, copy[locale].noCopy, copy[locale].locked, copy[locale].refused, ...Object.values(copy[locale].refusals)];
    for (const word of words) expect(word, locale).not.toMatch(/[а-яё]/i);
  }
});

test("the task mode reads only its own copy (GET /{task}), never the company's list, also after a step", async () => {
  const { asked } = server({
    [own("t1")]: [shown(t1)],
    ["POST " + ENDPOINT + "/t1/check"]: [{ status: 200, body: { check: { head: "abc", passed: true, at: 2, items: [] } } }],
  });
  const card = taskCopy("t1", en);
  await card.load();
  expect(card.get().copy?.branch).toBe("task-t1");
  await card.act("check");
  expect(asked).toEqual([own("t1"), "POST " + ENDPOINT + "/t1/check", own("t1")]);
  expect(asked).not.toContain("GET " + ENDPOINT);
});

test("404 no_copy is no copy, not an error: the card offers to prepare one", async () => {
  server({ [own("t9")]: [{ status: 404, body: { error: "Рабочей копии нет", code: "no_copy" } }] });
  const card = taskCopy("t9", en);
  await card.load();
  const state = card.get();
  expect(state.loaded).toBe(true);
  expect(state.copy).toBeUndefined();
  expect(state.error).toBeUndefined();
  const markup = html(<TaskCopyView state={state} t={en} locked={false} onStep={() => {}} />);
  expect(markup).toContain(en.noCopy);
  expect(markup).toContain(en.prepare);
  expect(markup).not.toContain('role="alert"');
});

test("a removed copy (show still gives it) reads as no copy: prepare offered, nothing of the old one", async () => {
  server({ [own("t1")]: [shown({ ...t1, removedAt: 5 })] });
  const card = taskCopy("t1", en);
  await card.load();
  const markup = html(<TaskCopyView state={card.get()} t={en} locked={false} onStep={() => {}} />);
  expect(markup).toContain(en.noCopy);
  expect(markup).toContain(en.prepare);
  expect(markup).not.toContain(en.removed);
  expect(markup).not.toContain(en.remove);
  expect(markup).not.toContain('role="alert"');
});

test("fetchCopy asks GET /{task} with the id escaped; the slice exports fetchCopy and reviewCopy", async () => {
  const { asked } = server({ [own("a b/c")]: [shown({ ...t1, taskId: "a b/c" })] });
  const reply = await fetchCopy("a b/c");
  expect(asked).toEqual(["GET " + ENDPOINT + "/a%20b%2Fc"]);
  expect(reply.copy.taskId).toBe("a b/c");
  expect(reply.status.present).toBe(true);
  expect(typeof slice.fetchCopy).toBe("function");
  expect(typeof slice.reviewCopy).toBe("function");
});
