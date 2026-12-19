export function canShowPreparePlan(state: {
  hasThread: boolean;
  hasOfficer: boolean;
  canLink: boolean;
  connected: boolean;
  paused: boolean;
  canPrepare: boolean;
  preparing: boolean;
  officerBusy: boolean;
}): boolean {
  return (
    state.hasThread &&
    state.hasOfficer &&
    state.canLink &&
    state.connected &&
    !state.paused &&
    state.canPrepare &&
    !state.preparing &&
    !state.officerBusy
  );
}
