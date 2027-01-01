// F45: the states of the threshold handle, apart from React, the clock and the save.

export type CapHandle = {
  /** What the handle shows instead of the data: the value dragged, or the one on its way. */
  draft?: number;
  /** Chosen and not yet sent. */
  pending?: number;
  /** Sent and not yet answered. */
  sent?: number;
  /** The number of the last save; an answer to an earlier one changes nothing. */
  turn: number;
  /** A finger or a button is on the handle: nothing is saved before the release. */
  held: boolean;
  /** Escape ended this drag: its further steps are not a choice. */
  cancelled: boolean;
};

export type CapEvent =
  | { type: "press" }
  | { type: "change"; value: number }
  /** `current`: the value in the data now, which may have changed from outside during the drag. */
  | { type: "release" | "settle"; current: number }
  /** Escape, or a touch that turned into a page scroll. `held`: the handle is still pressed. */
  | { type: "cancel"; held: boolean }
  /** The write has answered, done or refused: the data says what is true now. */
  | { type: "answered"; turn: number };

export type CapStep = {
  handle: CapHandle;
  /** Write this value, and report `answered` with `handle.turn`. */
  save?: number;
  /** A keyboard step has no release: it is saved once the steps stop. */
  timer?: "start" | "stop";
};

export const idleHandle: CapHandle = { turn: 0, held: false, cancelled: false };

/** The value on screen. A locked handle always shows the data. */
export const shownCap = (handle: CapHandle, current: number, locked: boolean) =>
  locked ? current : (handle.draft ?? current);

function send(handle: CapHandle, current: number): CapStep {
  const { pending, sent } = handle;
  const next = { ...handle, pending: undefined, held: false, cancelled: false };
  if (pending === undefined) return { handle: next };
  if (pending === (sent ?? current)) return { handle: { ...next, draft: sent }, timer: "stop" };
  return { handle: { ...next, sent: pending, turn: handle.turn + 1 }, save: pending, timer: "stop" };
}

export function capStep(handle: CapHandle, event: CapEvent): CapStep {
  switch (event.type) {
    case "press":
      return { handle: { ...handle, held: true, cancelled: false }, timer: "stop" };
    case "change":
      if (handle.cancelled) return { handle };
      return {
        handle: { ...handle, draft: event.value, pending: event.value },
        timer: handle.held ? "stop" : "start",
      };
    case "release":
    case "settle":
      return send(handle, event.current);
    case "cancel":
      return {
        handle: { ...handle, draft: handle.sent, pending: undefined, held: false, cancelled: event.held },
        timer: "stop",
      };
    case "answered":
      if (event.turn !== handle.turn) return { handle };
      return { handle: { ...handle, sent: undefined, draft: handle.pending } };
  }
}
