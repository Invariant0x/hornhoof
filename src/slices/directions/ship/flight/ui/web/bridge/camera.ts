import type { CameraPreset, Pilot } from "./orbit";

// UI magnification is independent of the crew and the number of paid rooms.
export const lens = { minimum: 0.2, maximum: 18, reference: 2.6 } as const;

export type CameraState = {
  focusRoom?: number;
  inspectedRoom?: number;
  preset: CameraPreset;
  free: boolean;
  zoom: number;
  reset: number;
};

/** A ship at its berth is first seen whole and from behind: the station and its passage are on the left. */
export const startingCamera = (moored = false): Pilot => ({
  count: 4,
  motion: true,
  closeup: false,
  seconds: 0,
  preset: moored ? "rear" : "iso",
  pinRoof: true,
  solar: true,
  free: false,
  zoom: moored ? lens.minimum : 1,
  reset: 0,
  paused: false,
  chat: false,
});
export const clampZoom = (n: number) =>
  Math.max(lens.minimum, Math.min(lens.maximum, n));
