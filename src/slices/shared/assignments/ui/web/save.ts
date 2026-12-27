/** Why a task form was not saved: the project refused the save. */
export type SaveFailure = "notSaved";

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
