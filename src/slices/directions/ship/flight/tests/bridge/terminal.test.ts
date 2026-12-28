import { afterEach, expect, test, vi } from "vitest";
import * as T from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { aimCamera } from "../../ui/web/bridge/hull/projection";
import { layout } from "../../ui/web/bridge/hull/profile";
import { resolvePlan } from "../../ui/web/bridge/plan";
import { pilotFrame } from "../../ui/web/bridge/pilot/cabin";
import { ISO } from "../../ui/web/bridge/space";
import { startingCamera } from "../../ui/web/bridge/orbit";
import {
  advanceDeparture, berthFocus, canThrust, departurePose, IGNITION, PORT, setFlightStatus,
  SPAN, terminalVisibility, throttle,
} from "../../ui/web/bridge/pilot/departure";
import { gangway } from "../../ui/web/bridge/pilot/gangway";
import { berthModel, orbitalTerminal } from "../../ui/web/bridge/pilot/terminal";
import { sampleCosmos } from "../../ui/web/bridge/cosmos/field";
import { makeRockPool, syncRockPool } from "../../ui/web/bridge/cosmos/layers";
import { makeRockMaterial } from "../../ui/web/bridge/cosmos/materials";

afterEach(() => vi.restoreAllMocks());

test("approval behind a work page waits for a visible bridge and releases exactly once", () => {
  const state = startingCamera();
  setFlightStatus(state, false);
  state.obscured = true;
  setFlightStatus(state, true);
  state.flightSeconds = 300;
  setFlightStatus(state, true);
  expect(state.departure).toBe(0);
  expect(canThrust(state)).toBe(false);
  state.obscured = false;
  for (let i = 0; i < 10; i++) advanceDeparture(state, .04, true);
  expect(throttle(state)).toBe(0);
  const before = state.departure;
  state.paused = true;
  advanceDeparture(state, 4, true);
  expect(state.departure).toEqual(before);
  state.paused = false;
  let previous = 0;
  for (let i = 0; i < 190; i++) {
    advanceDeparture(state, .04, true);
    const next = throttle(state);
    expect(next).toBeGreaterThanOrEqual(previous);
    expect(next - previous).toBeLessThan(.1);
    previous = next;
  }
  expect(state.departure).toBeUndefined();
  expect(throttle(state)).toBe(1);
  const returning = startingCamera();
  setFlightStatus(returning, true);
  expect(returning.departure).toBeUndefined();
  expect(canThrust(returning)).toBe(true);
});

test("the station releases its fingers, nests the bellows, then recedes astern under thrust", () => {
  expect(departurePose(0)).toEqual({ unlocked: 0, reach: 5, setback: 0 });
  const unlocking = departurePose(.3);
  expect(unlocking.unlocked).toBeGreaterThan(0);
  expect(unlocking.reach).toBe(SPAN);
  const retracting = departurePose(1);
  expect(retracting.unlocked).toBe(1);
  expect(retracting.reach).toBeLessThan(SPAN);
  expect(retracting.setback).toBe(0);
  expect(departurePose(IGNITION).reach).toBeLessThan(1.5);
  expect(departurePose(3).setback).toBeGreaterThan(0);
  expect(berthFocus(0, .79, 1)).toBe(1);
  expect(berthFocus(6, .79, 1)).toBe(0);
  expect(terminalVisibility(-3, 0)).toBe(0);
  expect(terminalVisibility(5, 0)).toBe(1);
  expect(terminalVisibility(5, 90)).toBe(0);
});

test("the full extension mates flush at both planes and preserves the clear circular bore", () => {
  const tube = gangway();
  tube.root.updateMatrixWorld(true);
  const bounds = new T.Box3().setFromObject(tube.root);
  expect(bounds.min.z).toBeCloseTo(PORT.terminal, 5);
  expect(bounds.max.z).toBeCloseTo(PORT.ship, 5);
  const ray = new T.Raycaster();
  for (const length of [5, 3.5, 1.47]) {
    tube.move(length, length === 5 ? 0 : 1);
    tube.root.updateMatrixWorld(true);
    const current = new T.Box3().setFromObject(tube.root);
    expect(current.max.z - PORT.terminal).toBeCloseTo(length, 5);
    for (let i = 0; i < 48; i++) {
      const a = Math.PI * i / 24;
      ray.set(new T.Vector3(1.049 * Math.cos(a), PORT.height + 1.049 * Math.sin(a), -2), new T.Vector3(0, 0, -1));
      expect(ray.intersectObject(tube.root)).toHaveLength(0);
    }
  }
});

test("the terminal shares the port datum, hides before occluding the view and clears the flight path", () => {
  const building = new T.Group();
  const quay = new T.Object3D();
  quay.position.set(PORT.terminal, PORT.height, 0);
  building.add(quay);
  const berth = berthModel(building);
  const home = new T.Vector3(4.2045, 0, 2.37);
  const camera = new T.PerspectiveCamera(30, 1.6, 23, 53);
  camera.position.set(-14, 17, 31);
  berth.update(camera, home, 0);
  expect(berth.root.visible).toBe(true);
  expect(quay.getWorldPosition(new T.Vector3()).distanceTo(new T.Vector3(home.x, PORT.height, home.z - 7.4))).toBeLessThan(1e-5);
  expect(camera.far).toBeGreaterThan(98);
  camera.position.z = home.z - 3;
  berth.update(camera, home, 0);
  expect(berth.root.visible).toBe(false);
  camera.position.z = home.z + 18;
  berth.update(camera, home, 4);
  expect(berth.root.position.x).toBeLessThan(home.x - 10);
  expect(home.x).toBe(4.2045);
});

test("the station GLB loads once and releases its own meshes, leaving the pilot reflection intact", () => {
  const load = vi.spyOn(GLTFLoader.prototype, "load").mockImplementation(() => {});
  const scene = new T.Scene(), release = vi.fn();
  const station = orbitalTerminal(scene, release, vi.fn());
  expect(station.ready(true, undefined)).toBe(true);
  expect(station.ready(false, 0)).toBe(true);
  expect(load).not.toHaveBeenCalled();
  expect(station.ready(true, 0)).toBe(false);
  station.ready(true, 0);
  expect(load).toHaveBeenCalledOnce();
  const done = load.mock.calls[0]![1];
  done({ scene: new T.Group() } as Parameters<typeof done>[0]);
  expect(station.ready(true, 0)).toBe(true);
  const reflection = new T.Texture();
  const camera = new T.PerspectiveCamera();
  station.update(camera, 0, { home: new T.Vector3(), reflection });
  station.update(camera, undefined);
  station.dispose();
  expect(scene.children).toHaveLength(0);
  expect(release).toHaveBeenCalledOnce();
  release.mock.calls[0]![0].traverse((object: T.Object3D) => {
    if (object instanceof T.Mesh) expect(object.material.envMap).not.toBe(reflection);
  });
});

test("the dock sky starts clear and the shared rock shader keeps per-body visibility", () => {
  const geo = new T.BoxGeometry();
  const material = makeRockMaterial("basalt");
  const materials = { basalt: material, metallic: material, ochre: material, "ice-veined": material };
  const pool = makeRockPool(new T.Scene(), 7, 1, geo, material);
  const samples = sampleCosmos(0).debris;
  syncRockPool(pool, samples, [geo], materials, 0);
  expect(pool.every(m => !m.visible)).toBe(true);
  syncRockPool(pool, samples, [geo], materials, .4);
  expect(material.transparent).toBe(true);
  expect(pool.every((m, i) => Math.abs(m.userData.opacity - .4 * samples[i]!.opacity) < 1e-6)).toBe(true);
  material.dispose();
  geo.dispose();
});

test("the approach frames both pressure faces and the gate number on a desktop and a narrow phone", () => {
  const frame = pilotFrame(layout(resolvePlan(1)));
  const berth = berthModel(new T.Group());
  const home = new T.Vector3(4.2045, 0, 2.37);
  for (const [width, height] of [[1320, 750], [390, 844], [320, 568]] as const) {
    const camera = new T.PerspectiveCamera();
    aimCamera(camera, new T.Vector3(), new T.Vector3(), frame, startingCamera(), {
      width, height, ...ISO, zoom: 1, offset: new T.Vector3(), deployment: 0, departure: 0,
    });
    berth.update(camera, home, 0);
    camera.updateMatrixWorld();
    const marks = [new T.Vector3(0, PORT.height, PORT.ship), new T.Vector3(0, PORT.height, PORT.terminal),
      new T.Vector3(-3.714, 1.317, -7.837)];
    for (const p of marks) {
      p.add(home).project(camera);
      expect(Math.abs(p.x)).toBeLessThan(.94);
      expect(Math.abs(p.y)).toBeLessThan(.84);
      expect(Math.abs(p.z)).toBeLessThan(1);
    }
    expect(marks[0]!.x - marks[1]!.x).toBeGreaterThan(.12);
  }
});
