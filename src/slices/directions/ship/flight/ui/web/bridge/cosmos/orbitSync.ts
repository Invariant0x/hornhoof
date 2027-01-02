// Synchronizes space cosmos, flight clock drift/pause snapping, lighting tint, and DOM dataset.

import * as T from "three";
import { film } from "../pilot/film";
import { canThrust } from "../pilot/departure";
import { KM_PER_SECOND } from "./types";
import type { SpaceFrame } from "../space";

type OrbitCosmosDeps = {
  el: HTMLElement;
  scene: T.Scene;
  drawSpace: (
    orientation: T.Quaternion,
    aspect: number,
    skySeconds: number,
    scale: number,
    zoom: number,
    distanceKm: number,
    allowMotion: boolean,
  ) => SpaceFrame;
};

type OrbitCosmosState = {
  flightSeconds?: number;
  flightStarted?: boolean;
  departure?: number;
  motion: boolean;
  paused: boolean;
  still?: boolean;
};

export function createFlightClockSync() {
  let lastExternal: number | undefined;
  let lastPaused: boolean | undefined;
  let flightOffset = 0;

  return {
    isDirty(flightSeconds: number | undefined, paused: boolean): boolean {
      return flightSeconds !== lastExternal || paused !== lastPaused;
    },
    resolveSeconds(
      flightSeconds: number | undefined,
      paused: boolean,
      time: number,
    ): { seconds: number; snapped: boolean } {
      const firstFrame = lastPaused === undefined;
      const pausedChanged = paused !== lastPaused;
      if (flightSeconds === undefined) {
        lastExternal = undefined;
        lastPaused = paused;
        return { seconds: Math.max(0, time), snapped: firstFrame || pausedChanged };
      }
      const exact = Math.max(0, flightSeconds);
      if (firstFrame || paused || pausedChanged) {
        flightOffset = exact - time;
        lastExternal = flightSeconds;
        lastPaused = paused;
        return { seconds: exact, snapped: true };
      }
      if (flightSeconds !== lastExternal) {
        const drift = exact - Math.max(0, time + flightOffset);
        lastExternal = flightSeconds;
        if (Math.abs(drift) >= 1.25) {
          flightOffset = exact - time;
          return { seconds: exact, snapped: true };
        }
        flightOffset += drift * 0.35;
      }
      return { seconds: Math.max(0, time + flightOffset), snapped: false };
    },
  };
}

// Small corrections to the server clock must not drag the sky backwards or
// move it when a paused camera turns. Explicit jumps still seek immediately.
function visualCourse() {
  let position: number | undefined;
  let previous = 0;
  return (target: number, time: number, paused: boolean, flying: boolean) => {
    const dt = Math.max(0, time - previous);
    previous = time;
    if (!flying || position === undefined || Math.abs(target - position) >= 1.25) {
      position = target;
    } else if (!paused) {
      const error = target - (position + dt);
      position += dt + T.MathUtils.clamp(error, -.16 * dt, .16 * dt);
    }
    return position;
  };
}

export function createOrbitCosmos(deps: OrbitCosmosDeps) {
  const baseKeyColor = new T.Color(0xffca91);
  const baseHemiSky = new T.Color(0xffdfbe);
  const baseHemiGround = new T.Color(0xb26b3c);
  const nebulaTint = new T.Color();
  const key = new T.DirectionalLight(0xffca91, 2.51);
  key.position.set(4, 7, -6);
  const hemi = new T.HemisphereLight(0xffdfbe, 0xb26b3c, 1.36);
  deps.scene.add(key, hemi);

  let clockSync = createFlightClockSync();
  let course = visualCourse();
  let lastCourseAt = -1;
  let lastCourseKm = -1;
  let flying = true;
  let stillAt: number | undefined;

  return {
    resume() {
      clockSync = createFlightClockSync();
      course = visualCourse();
      stillAt = undefined;
    },
    pilot(enabled: boolean) {
      baseKeyColor.setHex(enabled ? 0xbacccd : 0xffca91);
      baseHemiSky.setHex(enabled ? film.bounce.sky : 0xffdfbe);
      baseHemiGround.setHex(enabled ? film.bounce.ground : 0xb26b3c);
      key.intensity = enabled ? 0.16 : 2.51;
      hemi.intensity = enabled ? film.bounce.power : 1.36;
    },
    checkDirty(state: OrbitCosmosState, redraw: boolean): boolean {
      if (redraw || flying !== canThrust(state)) return true;
      if (!flying) return false;
      if (state.still) return stillAt === undefined;
      return stillAt !== undefined || clockSync.isDirty(state.flightSeconds, state.paused);
    },
    drawAndSync(
      state: OrbitCosmosState,
      orientation: T.Quaternion,
      aspect: number,
      skySeconds: number,
      scale: number,
      zoom: number,
      time: number,
    ) {
      flying = canThrust(state);
      if (!flying || !state.still) stillAt = undefined;
      const frozen = !flying || state.paused || !!state.still;
      // Life keeps its own clock while the ship waits for an approved goal.
      const external = !flying ? 0 : state.still ? (stillAt ??= state.flightSeconds ?? time) : state.flightSeconds;
      const { seconds: flightSec, snapped } = clockSync.resolveSeconds(external, frozen, time);
      const distanceKm = flightSec * KM_PER_SECOND;
      const floorKm = Math.floor(distanceKm);
      const frame = deps.drawSpace(
        orientation,
        aspect,
        flying ? skySeconds : 0,
        scale,
        zoom,
        course(flightSec, time, frozen, flying) * KM_PER_SECOND,
        flying && state.motion,
      );
      nebulaTint.set(frame.nebulaColor);
      const tintAmt = frame.nebulaIntensity * 0.28;
      key.color.copy(baseKeyColor).lerp(nebulaTint, tintAmt);
      hemi.color.copy(baseHemiSky).lerp(nebulaTint, tintAmt * 0.85);
      hemi.groundColor.copy(baseHemiGround).lerp(nebulaTint, tintAmt * 0.65);
      if (lastCourseAt < 0 || snapped || floorKm !== lastCourseKm || time - lastCourseAt > 0.12) {
        deps.el.dataset.flightKm = String(floorKm);
        deps.el.dataset.nebulaPhase = frame.nebulaPhase;
        lastCourseAt = time;
        lastCourseKm = floorKm;
      }
    },
  };
}
