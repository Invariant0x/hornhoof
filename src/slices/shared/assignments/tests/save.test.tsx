import { renderToStaticMarkup } from "react-dom/server";
import View from "../ui/web/view";
import { describe, expect, test, vi } from "vitest";
import type { WorkItem } from "@contract";
import { whenSaved } from "../ui/web/save";

const draft: WorkItem = {
  id: "t-new",
  title: "Fix the footer",
  detail: "Overlaps on mobile",
  ownerIds: ["a"],
  status: "pending",
};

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
  function board(write: (next: WorkItem[]) => void | Promise<boolean>) {
    const done = vi.fn();
    return { done, save: (form: WorkItem) => whenSaved(write([...items, form]), done) };
  }

  test("only onSave: a refusal keeps the draft open and as it was, a save that went through closes it", async () => {
    const onSave = vi.fn<(next: WorkItem[]) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    const { done, save } = board(onSave);
    const form = structuredClone(draft);
    expect(await save(form)).toBe(false);
    expect(done).not.toHaveBeenCalled();
    expect(form).toEqual(draft);
    expect(await save(form)).toBe(true);
    expect(done).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenLastCalledWith([draft, draft]);
  });

  test("only onChange (an older host): the form closes at once, as before", () => {
    const onChange = vi.fn<(next: WorkItem[]) => void>();
    const { done, save } = board(onChange);
    expect(save(draft)).toBeUndefined();
    expect(done).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith([draft, draft]);
  });

  test("neither: the board is read only, with no new task to make", () => {
    expect(renderToStaticMarkup(<View />)).not.toContain("New task");
    expect(renderToStaticMarkup(<View onSave={async () => true} />)).toContain("New task");
    expect(renderToStaticMarkup(<View onChange={() => undefined} />)).toContain("New task");
  });
});
