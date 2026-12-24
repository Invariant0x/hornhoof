import type { Board, Purpose } from "../../slices/shared/goals/ui/web";

/** Saves the approved board and lays it over the purpose as it is when the server answered. False: not saved. */
export async function saveBoard(deps: {
  board: Board;
  save: () => Promise<boolean>;
  update: (change: (now: Purpose) => Purpose) => void;
}): Promise<boolean> {
  if (!(await deps.save())) return false;
  deps.update((now) => ({ ...now, board: deps.board }));
  return true;
}
