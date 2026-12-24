import type { WorkItem } from "@contract";

/** Why a task form was not saved: the project refused the save. */
export type SaveFailure = "notSaved";
/** A press that did nothing: one save is already under way (`busy`), or the form was closed (`cancelled`). */
export type NoSave = "busy" | "cancelled";

/**
 * Saves a task form, one press at a time. A refused save leaves the form as it was, so the draft stays for the
 * person to correct and press again. A host that answers nothing counts as saved. A refusal that comes after
 * the form was closed (`cancel`) changes nothing.
 */
export function taskSubmitter() {
  let busy = false;
  let closed = false;
  async function submit(
    form: WorkItem,
    save: (form: WorkItem) => void | Promise<boolean>,
  ): Promise<SaveFailure | NoSave | undefined> {
    if (busy) return "busy";
    busy = true;
    try {
      const outcome: unknown = save(form);
      if (!(outcome instanceof Promise) || (await outcome) === true) return undefined;
      return closed ? "cancelled" : "notSaved";
    } finally {
      busy = false;
    }
  }
  return { submit, open: () => void (closed = false), cancel: () => void (closed = true) };
}

/**
 * How the board writes its list: through the host's `onSave` when it has one (it answers whether the project
 * took the list, so a refusal keeps the draft), else through the canon `onChange` (it answers nothing, so the
 * form closes as before). Neither: the board is read only.
 */
export function boardSave(
  onSave: ((items: WorkItem[]) => Promise<boolean>) | undefined,
  onChange: ((items: WorkItem[]) => void) | undefined,
): ((items: WorkItem[]) => void | Promise<boolean>) | undefined {
  return onSave ?? onChange;
}

/**
 * What the board does once a save is answered: `done` (close or show the task) after a save that went through
 * or a host that answers nothing; nothing after a refusal, so the open draft stays as it is.
 */
export function whenSaved(outcome: void | Promise<boolean>, done: () => void): void | Promise<boolean> {
  const answer: unknown = outcome;
  if (!(answer instanceof Promise)) return done();
  return answer.then((ok: unknown) => {
    if (ok === true) done();
    return ok === true;
  });
}
