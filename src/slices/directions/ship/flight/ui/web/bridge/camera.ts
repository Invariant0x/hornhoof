import type { CameraPreset, Pilot } from "./orbit";

export type CameraState = {
  focusRoom?: number;
  inspectedRoom?: number;
  preset: CameraPreset;
  free: boolean;
  zoom: number;
  reset: number;
};

export const startingCamera = (): Pilot => ({
  count: 4,
  motion: true,
  closeup: false,
  seconds: 0,
  preset: "iso",
  pinRoof: true,
  solar: true,
  free: false,
  zoom: 1,
  reset: 0,
  paused: false,
  chat: false,
});
// UI magnification is independent of the crew and the number of paid rooms.
export const lens = { minimum: 0.2, maximum: 18, reference: 2.6 } as const;
export const clampZoom = (n: number) =>
  Math.max(lens.minimum, Math.min(lens.maximum, Math.round(n * 100) / 100));
