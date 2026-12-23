import type { TaskDepartment, TaskDepartments, WorkItem } from "@contract";

/** The repository a task is given: one from its department's list (F55→F07), as the server checks it. */
export type RepositoryRef = NonNullable<WorkItem["repository"]>;

/** One repository a new task may be given, with the names a person picks it by. */
export type RepositoryChoice = RepositoryRef & { department: string; name: string; branch: string };

/**
 * The repositories a new task may be given: exactly those in each department's own list, for the owner and a
 * member alike. Nothing else is offered: the server allows a repository only while it is in that list.
 */
export function repositoryChoices(departments: readonly TaskDepartment[]): RepositoryChoice[] {
  return departments.flatMap((department) =>
    (department.repositories ?? []).map((repository) => ({
      departmentId: department.id,
      repositoryId: repository.id,
      department: department.name,
      name: repository.name,
      branch: repository.branch,
    })),
  );
}

/** The value of a choice in the form's list; the empty value is no repository. */
export const choiceKey = (ref: RepositoryRef) =>
  `${encodeURIComponent(ref.departmentId)}/${encodeURIComponent(ref.repositoryId)}`;

/** The repository a value of the list names, or none for the empty value or one no longer offered. */
export function chosen(choices: readonly RepositoryChoice[], key: string): RepositoryRef | undefined {
  const choice = choices.find((c) => choiceKey(c) === key);
  return choice && { departmentId: choice.departmentId, repositoryId: choice.repositoryId };
}

/**
 * The repositories a new task's form offers, read through the host's port. None (`undefined`) when the port
 * cannot answer or the form was closed first: the request is cancelled and a late answer changes nothing.
 */
export async function loadChoices(load: TaskDepartments, signal: AbortSignal): Promise<RepositoryChoice[] | undefined> {
  try {
    const { departments } = await load(signal);
    return signal.aborted ? undefined : repositoryChoices(departments);
  } catch {
    return undefined;
  }
}

/** Whether the department still allows the repository now, from a fresh read; `undefined` when it cannot be read. */
export async function stillAllowed(
  load: TaskDepartments,
  ref: RepositoryRef,
  signal?: AbortSignal,
): Promise<boolean | undefined> {
  try {
    const { departments } = await load(signal);
    return repositoryChoices(departments).some(
      (c) => c.departmentId === ref.departmentId && c.repositoryId === ref.repositoryId,
    );
  } catch {
    return undefined;
  }
}

/** Why a task form was not saved: its repository is not allowed any more, or the project refused the save. */
export type SaveFailure = "repositoryRefused" | "notSaved";
/** A press that did nothing: one save is already under way (`busy`), or the form was closed (`cancelled`). */
export type NoSave = "busy" | "cancelled";

/**
 * Saves a task form, one press at a time. A new task's repository is checked against its department's list
 * (through the host's port, when there is one) right before; the save itself may still be refused (422 when
 * the list changed meanwhile). Either way the form is left as it was, so the draft and its repository stay
 * for the person to correct and press again. A host that answers nothing counts as saved. `cancel` (the form
 * closes) aborts the port's request; nothing is saved after it and nothing changes.
 */
export function taskSubmitter() {
  let busy = false;
  let current: AbortController | undefined;
  async function submit(
    form: WorkItem,
    { draft, save, load }: { draft: boolean; save: (form: WorkItem) => void | Promise<boolean>; load?: TaskDepartments },
  ): Promise<SaveFailure | NoSave | undefined> {
    if (busy) return "busy";
    busy = true;
    const abort = new AbortController();
    current = abort;
    const repository = draft ? form.repository : undefined;
    const allowed = async (ref: RepositoryRef) => (load ? stillAllowed(load, ref, abort.signal) : undefined);
    try {
      if (repository && (await allowed(repository)) === false) return abort.signal.aborted ? "cancelled" : "repositoryRefused";
      if (abort.signal.aborted) return "cancelled";
      const outcome: unknown = save(form);
      if (!(outcome instanceof Promise) || (await outcome) === true) return undefined;
      if (abort.signal.aborted) return "cancelled";
      return repository && (await allowed(repository)) === false ? "repositoryRefused" : "notSaved";
    } finally {
      busy = false;
      if (current === abort) current = undefined;
    }
  }
  return { submit, cancel: () => current?.abort() };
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
