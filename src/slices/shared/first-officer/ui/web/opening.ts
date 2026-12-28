import { stableRequestId } from "../../../inbox/ui/web";

// When the officer's conversation opens or comes back, and under which id its first turn goes.

type FirstRun = { started: boolean; confirmed: boolean; prompted: boolean; hasThread: boolean; panelOpen: boolean; officer: boolean };

/**
 * First run: the officer's chat opens by itself on an unconfirmed main thread, without waiting for a model,
 * when the officer is aboard (officerSeat "present"); a gone officer opens nothing.
 */
export function opensOfficerChat(state: FirstRun): boolean {
  const blocked = [state.confirmed, state.prompted, state.hasThread, state.panelOpen].some(Boolean);
  return state.officer && state.started && !blocked;
}

/**
 * A return in the same browser before the goal is approved: the officer's thread is started again without opening
 * anything, and reading the chat restores the saved conversation into it. Never for a gone officer or another person.
 */
export function resumesOfficerThread(state: FirstRun & { owner: boolean }): boolean {
  return state.officer && state.started && state.owner && state.prompted && !state.confirmed && !state.hasThread;
}

/**
 * The request id of the officer's first turn: one per officer and captain, the same on every return, window and
 * reload, and never taken from a turn counter. The inbox answers a repeat with the letter it already holds. Only a
 * first turn the captain released moves it on (`released`), since the inbox refuses that id from then on.
 */
export const openingRequestId = (officerId: string, userId: string, released = "") => stableRequestId("opening", officerId, userId, released);

/** The letter id of this captain's newest released first turn, "" when none: every window reads the same one. */
export function releasedOpening(
  letters: readonly { id: string; sender: { id: string }; receivedAt: string; deliveryState: string; deliveryKind?: string }[],
  userId: string,
): string {
  const released = letters.filter((l) => l.deliveryKind === "opening" && l.deliveryState === "abandoned" && l.sender.id === userId);
  return released.sort((a, b) => Date.parse(b.receivedAt) - Date.parse(a.receivedAt))[0]?.id ?? "";
}
