import { renderToStaticMarkup } from "react-dom/server";
import View from "../ui/web/view";
import { describe, expect, test, vi } from "vitest";
import type { TaskDepartment, TaskDepartments, WorkItem } from "@contract";
import { LocaleProvider } from "#locale";
import { RepositoryField, repositoryOptions } from "../ui/web/RepositoryField";
import { copy } from "../ui/web/copy";
import {
  boardSave,
  choiceKey,
  chosen,
  loadChoices,
  repositoryChoices,
  stillAllowed,
  taskSubmitter,
  whenSaved,
  type RepositoryRef,
} from "../ui/web/repositories";

const repo = (id: string, name: string) => ({ id, name, branch: "main" });
const department = (id: string, name: string, repositories?: ReturnType<typeof repo>[]): TaskDepartment => ({
  id,
  name,
  ...(repositories ? { repositories } : {}),
});
const departments = [
  department("web", "Web", [repo("site", "Site"), repo("docs", "Docs")]),
  department("ops", "Ops", [repo("infra", "Infra")]),
  department("old", "Older server"),
];
/** The host's port, answering the given list (or refusing to). */
const port = (list: readonly TaskDepartment[] = departments) =>
  vi.fn<TaskDepartments>(async () => ({ departments: list }));
/** A port whose answer is held until `answer` is called; it keeps the signal it was given. */
function heldPort() {
  let answer: (list: readonly TaskDepartment[]) => void = () => undefined;
  const load = vi.fn<TaskDepartments>(
    () =>
      new Promise((resolve) => {
        answer = (list) => resolve({ departments: list });
      }),
  );
  return { load, answer: (list: readonly TaskDepartment[] = departments) => answer(list) };
}
const site: RepositoryRef = { departmentId: "web", repositoryId: "site" };
const draft: WorkItem = {
  id: "t-new",
  title: "Fix the footer",
  detail: "Overlaps on mobile",
  ownerIds: ["a"],
  status: "pending",
  repository: site,
};

test("a new task is offered exactly the repositories of each department's own list, and nothing else", () => {
  const choices = repositoryChoices(departments);
  expect(choices.map((c) => `${c.department}/${c.name}`)).toEqual(["Web/Site", "Web/Docs", "Ops/Infra"]);
  expect(choices.map(({ departmentId, repositoryId }) => ({ departmentId, repositoryId }))).toEqual([
    site,
    { departmentId: "web", repositoryId: "docs" },
    { departmentId: "ops", repositoryId: "infra" },
  ]);
  // A department without a list (an older server) offers none, and no list offers none at all.
  expect(repositoryChoices([department("old", "Older server")])).toEqual([]);
  expect(repositoryChoices([])).toEqual([]);
  // A value of the list names its repository; the empty value or one no longer offered names none.
  expect(chosen(choices, choiceKey(site))).toEqual(site);
  expect(chosen(choices, "")).toBeUndefined();
  expect(chosen(choices, choiceKey({ departmentId: "web", repositoryId: "gone" }))).toBeUndefined();
});

for (const [language, words] of [
  ["en", copy.en],
  ["ru", copy.ru],
  ["pt-BR", copy["pt-BR"]],
] as const) {
  test(`the field offers no repository first, then each department's repositories (${language})`, () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <RepositoryField choices={repositoryChoices(departments)} value={site} onChange={() => undefined} />
      </LocaleProvider>,
    );
    expect(html).toContain(words.repository);
    // The chosen one is named with its department, which the list has no heading for.
    expect(html).toContain("Web · Site · ");
    const labels = repositoryOptions(repositoryChoices(departments), words.noRepository).map((o) => o.label);
    expect(labels[0]).toBe(words.noRepository);
    expect(labels.slice(1).every((label) => /^(Web|Ops) · /.test(label))).toBe(true);
    expect(labels.join()).not.toContain("Older server");
    // One label of its own, a full-width row: nothing beside it on a narrow screen.
    expect(html.startsWith("<label>")).toBe(true);
    expect(html.match(/aria-haspopup="listbox"/g)).toHaveLength(1);
    expect(words.repositoryRefused.length).toBeGreaterThan(0);
    expect(words.notSaved.length).toBeGreaterThan(0);
  });
}

test("with no repository to offer there is no field: a task is made without one, as before", () => {
  expect(renderToStaticMarkup(<RepositoryField choices={[]} onChange={() => undefined} />)).toBe("");
});

test("the choices are read through the host's port; none when it cannot answer or the form is closed first", async () => {
  const load = port();
  const open = new AbortController();
  expect((await loadChoices(load, open.signal))?.map((c) => c.repositoryId)).toEqual(["site", "docs", "infra"]);
  expect(load).toHaveBeenCalledWith(open.signal);
  expect(await loadChoices(vi.fn<TaskDepartments>(async () => Promise.reject(new Error("offline"))), open.signal)).toBeUndefined();
  // Closing the form cancels the port's request, and its late answer changes nothing.
  const held = heldPort();
  const closing = new AbortController();
  const read = loadChoices(held.load, closing.signal);
  closing.abort();
  expect(held.load.mock.calls[0]?.[0]?.aborted).toBe(true);
  held.answer();
  expect(await read).toBeUndefined();
});

test("whether a department still allows a repository is read fresh through the port", async () => {
  const load = port();
  expect(await stillAllowed(load, site)).toBe(true);
  expect(await stillAllowed(load, { departmentId: "ops", repositoryId: "site" })).toBe(false);
  expect(load).toHaveBeenCalledTimes(2);
  expect(await stillAllowed(vi.fn<TaskDepartments>(async () => Promise.reject(new Error("offline"))), site)).toBeUndefined();
});

test("a refused save (422) leaves the draft and its chosen repository as they were", async () => {
  const form = structuredClone(draft);
  const save = vi.fn(async () => false);
  // Allowed when checked before the save; the list changed meanwhile, so the project refuses it.
  const load = vi
    .fn<TaskDepartments>()
    .mockResolvedValueOnce({ departments })
    .mockResolvedValueOnce({ departments: [department("web", "Web", [repo("docs", "Docs")])] });
  expect(await taskSubmitter().submit(form, { draft: true, save, load })).toBe("repositoryRefused");
  expect(save).toHaveBeenCalledTimes(1);
  expect(form).toEqual(draft);
  expect(form.repository).toEqual(site);
  // Refused for another reason: the draft stays too, with the general message.
  expect(await taskSubmitter().submit(form, { draft: true, save, load: port() })).toBe("notSaved");
  expect(form).toEqual(draft);
});

test("a repository its department no longer allows is caught before the save, the draft kept", async () => {
  const save = vi.fn(async () => true);
  const gone = port([department("web", "Web", [repo("docs", "Docs")])]);
  expect(await taskSubmitter().submit(draft, { draft: true, save, load: gone })).toBe("repositoryRefused");
  expect(save).not.toHaveBeenCalled();
  // A list that cannot be read now does not stop the save: the project decides.
  const offline = vi.fn<TaskDepartments>(async () => Promise.reject(new Error("offline")));
  expect(await taskSubmitter().submit(draft, { draft: true, save, load: offline })).toBeUndefined();
  expect(save).toHaveBeenCalledTimes(1);
});

test("a save that goes through, or a host that answers nothing, is done as before; no port asks nothing", async () => {
  const load = port();
  expect(await taskSubmitter().submit(draft, { draft: true, save: async () => true, load })).toBeUndefined();
  expect(await taskSubmitter().submit(draft, { draft: true, save: () => undefined, load })).toBeUndefined();
  // Editing a task that exists already asks no department: its repository was checked when it was given.
  load.mockClear();
  expect(await taskSubmitter().submit(draft, { draft: false, save: () => undefined, load })).toBeUndefined();
  expect(load).not.toHaveBeenCalled();
  // Without the host's port there is nothing to ask: the project decides.
  const save = vi.fn(async () => true);
  expect(await taskSubmitter().submit(draft, { draft: true, save })).toBeUndefined();
  expect(save).toHaveBeenCalledTimes(1);
});

test("pressing save twice saves once", async () => {
  const submitter = taskSubmitter();
  const save = vi.fn(async () => true);
  const load = port();
  const [first, second] = await Promise.all([
    submitter.submit(draft, { draft: true, save, load }),
    submitter.submit(draft, { draft: true, save, load }),
  ]);
  expect(first).toBeUndefined();
  expect(second).toBe("busy");
  expect(save).toHaveBeenCalledTimes(1);
  expect(load).toHaveBeenCalledTimes(1);
});

test("after a refusal, pressing save again saves", async () => {
  const submitter = taskSubmitter();
  const save = vi.fn<(form: WorkItem) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  const load = port();
  expect(await submitter.submit(draft, { draft: true, save, load })).toBe("notSaved");
  expect(await submitter.submit(draft, { draft: true, save, load })).toBeUndefined();
  expect(save).toHaveBeenCalledTimes(2);
});

test("closing the form cancels the port's request: nothing is saved and nothing changes", async () => {
  const submitter = taskSubmitter();
  const save = vi.fn(async () => true);
  const held = heldPort();
  const form = structuredClone(draft);
  const pending = submitter.submit(form, { draft: true, save, load: held.load });
  submitter.cancel();
  expect(held.load.mock.calls[0]?.[0]?.aborted).toBe(true);
  held.answer();
  expect(await pending).toBe("cancelled");
  expect(save).not.toHaveBeenCalled();
  expect(form).toEqual(draft);
});

test("the board closes the panel only after a save that went through", async () => {
  const done = vi.fn();
  whenSaved(undefined, done);
  expect(done).toHaveBeenCalledTimes(1);
  expect(await whenSaved(Promise.resolve(false), done)).toBe(false);
  expect(done).toHaveBeenCalledTimes(1);
  expect(await whenSaved(Promise.resolve(true), done)).toBe(true);
  expect(done).toHaveBeenCalledTimes(2);
});

describe("the board saves through the host's onSave when it has one, else through the canon onChange", () => {
  const items: WorkItem[] = [draft];
  /** The board's save of a new task: the list goes to the host, the form closes once it is taken. */
  function board(write: ReturnType<typeof boardSave>) {
    const done = vi.fn();
    const save = (form: WorkItem) => (write ? whenSaved(write([...items, form]), done) : undefined);
    return { done, save };
  }

  test("only onSave: a refusal keeps the draft open and as it was, a save that went through closes it", async () => {
    const onSave = vi.fn<(next: WorkItem[]) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    const { done, save } = board(boardSave(onSave, undefined));
    const form = structuredClone(draft);
    expect(await taskSubmitter().submit(form, { draft: true, save })).toBe("notSaved");
    expect(done).not.toHaveBeenCalled();
    expect(form).toEqual(draft);
    expect(await taskSubmitter().submit(form, { draft: true, save })).toBeUndefined();
    expect(done).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenCalledTimes(2);
    expect(onSave).toHaveBeenLastCalledWith([draft, draft]);
  });

  test("only onChange (an older host): the form closes at once, as before", async () => {
    const onChange = vi.fn<(next: WorkItem[]) => void>();
    const { done, save } = board(boardSave(undefined, onChange));
    expect(save(draft)).toBeUndefined();
    expect(done).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith([draft, draft]);
    expect(await taskSubmitter().submit(draft, { draft: true, save })).toBeUndefined();
  });

  test("onSave is used over onChange when a host passes both", async () => {
    const onSave = vi.fn(async () => true);
    const onChange = vi.fn();
    const { save } = board(boardSave(onSave, onChange));
    await save(draft);
    expect(onSave).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();
  });

  test("neither: the board is read only, with no new task to make", () => {
    expect(boardSave(undefined, undefined)).toBeUndefined();
    expect(renderToStaticMarkup(<View />)).not.toContain("New task");
    expect(renderToStaticMarkup(<View onSave={async () => true} />)).toContain("New task");
    expect(renderToStaticMarkup(<View onChange={() => undefined} />)).toContain("New task");
  });
});
