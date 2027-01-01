import { MathUtils } from "three";
import type { Pilot } from "../orbit";

// The ship is the reference frame. In Three, forward is +X and the terminal
// faces +Z. The pressure faces are both measured from the pilot cabin datum.
export const PORT = { ship: -2.4, terminal: -7.4, height: 1.14, bore: 1.05 } as const;
export const SPAN = PORT.ship - PORT.terminal;
export const IGNITION = 1.65;
const END = 7.25;
type Flight = Pick<Pilot, "flightStarted" | "departure" | "motion" | "paused">;

// Observe the approval transition even if a work page has suspended drawing.
// A fresh visit to a flying project has no pending departure.
export function setFlightStatus(state: Flight, started: boolean) {
  state.flightStarted = started;
  if (!started) state.departure = 0;
}

export function canThrust(state: Pick<Flight, "flightStarted" | "departure">) {
  return state.flightStarted !== false && (state.departure === undefined || state.departure >= IGNITION);
}

export function advanceDeparture(state: Flight, dt: number, pilot: boolean) {
  if (!state.flightStarted || state.departure === undefined || state.paused) return;
  if (!pilot || !state.motion) {
    state.departure = undefined;
    return;
  }
  // Visible, unpaused frame time only. Server catch-up cannot skip the release.
  state.departure += dt;
  if (state.departure >= END) state.departure = undefined;
}

export function departurePose(seconds: number) {
  const unlocked = MathUtils.smoothstep(seconds, 0, .43);
  const stowed = MathUtils.smoothstep(seconds, .42, 1.56);
  const travel = Math.max(0, seconds - IGNITION);
  return { unlocked, reach: SPAN - 3.53 * stowed, setback: 2.9 * travel * travel };
}

export function terminalVisibility(cameraZ: number, setback: number) {
  // The camera must clear the access tube before it can see the left wall.
  const clear = MathUtils.smoothstep(cameraZ, -2.34, .05);
  return clear * (1 - MathUtils.smoothstep(setback, 48, 87));
}

export function throttle(state: Flight) {
  if (!canThrust(state)) return 0;
  return state.departure === undefined ? 1 : MathUtils.smoothstep(state.departure, IGNITION, IGNITION + .66);
}

// Move the framing slightly towards the buildings, keeping the vessel at its
// normal scale. Return to the flight centre gradually as the pier recedes.
export function berthFocus(seconds: number | undefined, side: number, zoom: number) {
  if (seconds === undefined) return 0;
  const facing = MathUtils.smoothstep(side, -.15, .64);
  return facing * (1 - MathUtils.smoothstep(seconds, IGNITION, 4.65)) / Math.max(1, zoom);
}
