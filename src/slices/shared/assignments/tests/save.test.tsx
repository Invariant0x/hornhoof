import { renderToStaticMarkup } from "react-dom/server";
import View from "../ui/web/view";
import { describe, expect, test, vi } from "vitest";
import type { WorkItem } from "@contract";
import { boardSave, taskSubmitter, whenSaved } from "../ui/web/save";

const draft: WorkItem = {
  id: "t-new",
  title: "Fix the footer",
  detail: "Overlaps on mobile",
  ownerIds: ["a"],
  status: "pending",
};

test("pressing save twice saves once", async () => {
  const submitter = taskSubmitter();
  const save = vi.fn(async () => true);
  const [first, second] = await Promise.all([
    submitter.submit(draft, save),
    submitter.submit(draft, save),
  ]);
  expect(first).toBeUndefined();
  expect(second).toBe("busy");
  expect(save).toHaveBeenCalledTimes(1);
});

test("after a refusal, pressing save again saves", async () => {
  const submitter = taskSubmitter();
  const save = vi.fn<(form: WorkItem) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  expect(await submitter.submit(draft, save)).toBe("notSaved");
  expect(await submitter.submit(draft, save)).toBeUndefined();
  expect(save).toHaveBeenCalledTimes(2);
});

test("a refusal that comes after the form was closed changes nothing", async () => {
  const submitter = taskSubmitter();
  let answer: (ok: boolean) => void = () => undefined;
  const pending = submitter.submit(draft, () => new Promise<boolean>((resolve) => (answer = resolve)));
  submitter.cancel();
  answer(false);
  expect(await pending).toBe("cancelled");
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
    expect(await taskSubmitter().submit(form, save)).toBe("notSaved");
    expect(done).not.toHaveBeenCalled();
    expect(form).toEqual(draft);
    expect(await taskSubmitter().submit(form, save)).toBeUndefined();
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
    expect(await taskSubmitter().submit(draft, save)).toBeUndefined();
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
