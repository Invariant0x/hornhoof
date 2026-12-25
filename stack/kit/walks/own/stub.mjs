// The ship is restarted while this turn sleeps.
export default (said) => (said.includes("LONG-TURN") ? "sleep 90" : undefined);
