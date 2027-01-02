// When the officer's chat opens by itself.

type FirstRun = { started: boolean; confirmed: boolean; prompted: boolean; panelOpen: boolean; officer: boolean };

/**
 * First run: the officer's chat opens by itself while the goal is not approved,
 * when the officer is aboard (officerSeat "present"); a gone officer opens nothing.
 */
export function opensOfficerChat(state: FirstRun): boolean {
  const blocked = [state.confirmed, state.prompted, state.panelOpen].some(Boolean);
  return state.officer && state.started && !blocked;
}
