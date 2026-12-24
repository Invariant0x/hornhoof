import { tr } from "./labels";
import type { LifeSnapshot } from "@contract";
import * as T from "three";
import { targeting, type Instruction, type Orders } from "./targeting";
import { eraseProps } from "./erase";
import { unbakeImage, unbakeJobs } from "./unbake";
import { fixtures } from "./fixtures";
import { layout, fit, type Equipment } from "./hull/profile";
import { assemblyAssets } from "./assemblyAssets";
import { assemblyChanges, driveClearance, frameFor, selectAssembly, type AssemblyPlan } from "./assemblyPlan";
import { pilotCabin } from "./pilot/cabin";
import { aimCamera } from "./hull/projection";
import { advanceDeparture, canThrust, throttle } from "./pilot/departure";
import { orbitalTerminal } from "./pilot/terminal";
import { hullLights } from "./hull/bloom";
import { furnishings } from "./furnishings";
import { collectors } from "./hull/solar";
import { surface } from "./surface";
import { roomAtlases } from "./atlases";
import metalUrl from "../assets/models/patina.png";
import { activeRooms, commandChart, envelope, partition } from "./assembly";
import { resolvePlan, type Room, type Point, type Plan, type Link } from "./plan";
import { install, fittings, endDrives } from "./installation";
import { placementInput } from "./placementInput";
import { corridorHalf, type Placement } from "./docking";
import { instruments } from "./instruments";
import { createOrbitCosmos } from "./cosmos/orbitSync";
import { group } from "#graphics";
import { workshop } from "./parts";
import { frameLoop } from "./frameLoop";
import { ISO, REAR, plasma, makeSpace } from "./space";

type Cast = Readonly<Record<string, { name?: string; portrait?: number; providerMark?: string; gender?: "female" | "male" }>>;
export type Duty = "work" | "idle" | "offline";
export type Sailor = Readonly<{ id: string; name: string; room: string; action: string; working: boolean; readyToExit?: boolean }>;
export type CrewFactory = (
  parent: T.Group,
  tools: ReturnType<typeof workshop>,
) => {
  mira: T.Group;
  advance: (
    time: number,
    talk: boolean,
    duty: Duty,
    workingIds?: ReadonlySet<string>,
    rosterIds?: ReadonlySet<string>,
    cast?: Cast,
    life?: LifeSnapshot,
  ) => void;
  configure: (
    ids: ReadonlySet<number>,
    layout: Pick<Plan, "rooms" | "links" | "furniture"> & { starter01?: boolean },
    life?: LifeSnapshot,
  ) => void;
  report: () => readonly Sailor[];
  command: (id: string, instruction: Instruction) => boolean;
  gather?: (ids: readonly string[]) => { joined: string[]; waiting: string[] };
  actors: ReadonlyMap<string, T.Group>;
  seats: () => readonly { id: string; x: number; y: number; z: number; occupiedBy?: string }[];
  exitPoint: () => { x: number; z: number };
  remove: (id: string) => void;
};
export type CameraPreset = "iso" | "rear";
type Collars = { half?: number; fromHalf?: number; toHalf?: number };
export type Worksite = Collars & {
  custom?: true;
  invalid?: boolean;
  additional?: readonly Passage[];
  room: Omit<Room, "name">;
  from: Readonly<Point>;
  to: Readonly<Point>;
  reduced: boolean;
  progress: number | null;
};
type View = { x: number; z: number; opening: number };
export type Fabricator = (parent: T.Group) => {
  update: (site: Worksite | null, view?: View) => void;
  dispose: () => void;
};
type Passage = Collars & { from: Readonly<Point>; to: Readonly<Point>; normal: Readonly<Point> };
function collars({ outlet, inlet }: Link): Collars | undefined {
  if (outlet !== "1.0" && inlet !== "1.0") return;
  return { fromHalf: corridorHalf(outlet), toHalf: corridorHalf(inlet) };
}
function passage(link: Link): Passage {
  const { start, end, normal } = link;
  return {
    from: start,
    to: end,
    normal: normal ?? [Math.sign(end[0] - start[0]), Math.sign(end[1] - start[1])],
    ...collars(link),
  };
}
export type Yard = {
  inspection?: { id: number };
  placement?: Placement;
  selection?: {
    locked: boolean;
    current: Placement;
    choices: readonly Placement[];
    latch: (key: string) => void;
    offset: (n: number) => void;
    rotate: () => void;
    togglePassage: (outlet: string) => void;
    confirm: () => void;
    cancel: () => void;
  };
  connect: (parent: T.Group) => {
    update: (links: readonly Passage[], roofOpen: boolean, view?: View) => void;
    dispose: () => void;
  };
  plan: Plan;
  site: Worksite | null;
  busy: boolean;
  open: boolean;
  toggle: (value: boolean) => void;
  change: (count: number) => void;
  construction: Fabricator;
};
export type Pilot = {
  yard?: Yard;
  count: number;
  selected?: string;
  closeup: boolean;
  focusRoom?: number;
  motion: boolean;
  obscured?: boolean;
  visibilityChanged?: () => void;
  seconds: number;
  flightSeconds?: number;
  flightStarted?: boolean;
  departure?: number;
  workingIds?: ReadonlySet<string>;
  rosterIds?: ReadonlySet<string>;
  meetingIds?: readonly string[];
  cast?: Cast;
  life?: LifeSnapshot;
  orders?: Orders;
  posts?: Readonly<Record<string, number>>;
  duty: Duty;
  preset: CameraPreset;
  pinRoof: boolean;
  solar: boolean;
  free: boolean;
  zoom: number;
  reset: number;
  paused: boolean;
  chat: boolean;
};
export const startingCamera = (): Pilot => ({
  count: 4,
  motion: true,
  closeup: false,
  seconds: 0,
  duty: "work",
  preset: "iso",
  pinRoof: true,
  solar: true,
  free: false,
  zoom: 1,
  reset: 0,
  paused: false,
  chat: false,
});
export const zoomLimit = (count: number) => Math.min(18, 4.5 + Math.max(0, count - 1) * 1.5);
export const clampZoom = (n: number, count = 1) =>
  Math.max(0.5, Math.min(zoomLimit(count), Math.round(n * 100) / 100));

export type SimulationClock = {
  time: number;
  skySeconds: number;
  prev: number;
  wasPaused: boolean;
  /** Server life seconds, extrapolated locally; the clock trails or leads it softly. */
  target?: number;
  catching?: boolean;
};

/** Beyond this gap from the server's life seconds the local clock starts correcting. */
export const LIFE_SYNC_TOLERANCE = 5;
/** Correction stops once the gap falls below this, so it never oscillates at the threshold. */
export const LIFE_SYNC_SETTLED = 1;
/** Largest share of real time the correction may add or remove per step. */
export const LIFE_SYNC_RATE = 0.2;

/** Simulation time to start a mounted scene from: the local day unless the server disagrees. */
export function seedSimulationTime(current: number, lifeSeconds?: number): number {
  if (lifeSeconds === undefined || !Number.isFinite(lifeSeconds)) return current;
  if (current > 0 && Math.abs(current - lifeSeconds) <= LIFE_SYNC_TOLERANCE) return current;
  return Math.max(0, lifeSeconds);
}

/** Record a fresh server reading. The very first one may move a fresh clock forward. */
export function anchorSimulationClock(clock: SimulationClock, lifeSeconds: number) {
  if (!Number.isFinite(lifeSeconds)) return;
  if (clock.target === undefined && lifeSeconds > clock.time + LIFE_SYNC_TOLERANCE) clock.time = lifeSeconds;
  clock.target = lifeSeconds;
}

/** Extra seconds to add to this step: catches up or slows down by at most ±20%, never goes back. */
export function lifeCorrection(clock: SimulationClock, simDt: number): number {
  if (clock.target === undefined) return 0;
  const gap = clock.target - clock.time;
  const size = Math.abs(gap);
  if (size > LIFE_SYNC_TOLERANCE) clock.catching = true;
  else if (size <= LIFE_SYNC_SETTLED) clock.catching = false;
  if (!clock.catching) return 0;
  const limit = simDt * LIFE_SYNC_RATE;
  return Math.max(-limit, Math.min(limit, gap));
}

// Keep 3D simulation bounded on resume so backgrounded tabs never burn simulation minutes.
export function stepSimulationClock(
  clock: SimulationClock,
  ms: number,
  paused: boolean,
  motion: boolean,
): number {
  const elapsed = clock.prev ? Math.max(0, (ms - clock.prev) * 0.001) : 0;
  const dt = Math.min(0.08, elapsed);
  const simDt = Math.min(0.25, elapsed);
  clock.prev = ms;
  if (!paused && !clock.wasPaused) {
    clock.time += simDt + lifeCorrection(clock, simDt);
    if (clock.target !== undefined) clock.target += simDt;
    if (motion) clock.skySeconds += simDt;
  }
  clock.wasPaused = paused;
  return dt;
}

export type CrewEventTracker = {
  meetingKey: string;
};

export function syncCrewEvents(
  team: {
    gather?: (ids: readonly string[]) => { joined: string[]; waiting: string[] };
    },
  state: { paused: boolean; meetingIds?: readonly string[] },
  tracker: CrewEventTracker,
): boolean {
  if (state.paused) return false;
  let changed = false;
  if (team.gather) {
    const ids = state.meetingIds ?? [];
    const key = JSON.stringify(ids);
    if (key !== tracker.meetingKey) {
      tracker.meetingKey = key;
      team.gather(ids);
      changed = true;
    }
  }
  return changed;
}

function disposeTree(scene: T.Object3D) {
  const geometries = new Set<T.BufferGeometry>(),
    materials = new Set<T.Material>();
  const images = new Set<T.Texture>();
  scene.traverse((o) => {
    if (!(o instanceof T.Mesh || o instanceof T.Points || o instanceof T.Sprite)) return;
    if (o instanceof T.InstancedMesh) o.dispose();
    geometries.add(o.geometry);
    for (const m of Array.isArray(o.material) ? o.material : [o.material]) materials.add(m);
  });
  for (const geo of geometries) geo.dispose();
  for (const m of materials) {
    for (const x of Object.values(m)) if (x instanceof T.Texture) images.add(x);
    if (m instanceof T.ShaderMaterial)
      for (const u of Object.values(m.uniforms)) if (u.value instanceof T.Texture) images.add(u.value);
    m.dispose();
  }
  for (const tex of images) {
    if (typeof ImageBitmap !== "undefined" && tex.image instanceof ImageBitmap) tex.image.close();
    tex.dispose();
  }
}

export function mountOrbit(
  el: HTMLDivElement,
  state: Pilot,
  events: {
    onStatus: (s: "ready" | "error") => void;
    onZoom: (zoom: number) => void;
    onOrbit: () => void;
    onTalk: import("./targeting").TargetEvents["select"];
    onPlace: import("./targeting").TargetEvents["place"];
    onExit: (id: string) => void;
    onRoster: (rows: readonly Sailor[]) => void;
    onCrewHold?: (id: string, hold: boolean) => void;
    crew: CrewFactory;
  },
) {
  const renderer = new T.WebGLRenderer({
    antialias: true,
    alpha: false,
    powerPreference: "high-performance",
  });
  const canvas = renderer.domElement;
  renderer.autoClear = false;
  renderer.setClearColor(0x050913);
  canvas.setAttribute("aria-label", tr("Киль в полёте. Вращение мышью, масштаб колесом, перемещение с Shift."));
  canvas.tabIndex = 0;
  canvas.style.cssText = "width:100%;height:100%;display:block;touch-action:none;outline:none;cursor:grab";
  el.appendChild(canvas);
  const tools = workshop();
  const scene = new T.Scene(),
    camera = new T.PerspectiveCamera(11, 1, 0.11, 500);
  const ship = group(scene);
  const original = group(ship), people = group(ship);
  const interiors = group(original);
  const cabin = group(interiors);
  const welder = state.yard?.construction(ship);
  const corridors = state.yard?.connect(ship);
  const caps = fittings(original),
    engines = endDrives(original);
  let halls: Passage[] = [];
  let workSocket: Collars | undefined;
  let workLinks: Passage[] | undefined;
  let thrust: Equipment["thrusters"] = [];
  const localEye = new T.Vector3();
  const cut = { x: 0, z: 0, opening: 0 };
  let rotunda: Room | undefined;
  const coatings: T.ShaderMaterial[] = [];
  let framing: Equipment | undefined;
  let mounted: AssemblyPlan | undefined;
  let hull: Equipment | undefined;
  let pending = false;
  const sight = Array.from({ length: 28 }, () => new T.Vector2());
  let arrays: ReturnType<typeof collectors> | undefined;
  const team = events.crew(people, tools);
  let rosterAt = -1;
  const chart = commandChart(cabin);
  let active = activeRooms(resolvePlan(4));
  let bounds = envelope(active);
  const extras = group(interiors);
  const lights = fixtures(cabin);
  const exterior = hullLights(original);
  const furniture = furnishings(cabin);
  const burn = plasma(ship, tools);
  instruments(cabin);
  tools.lamp(cabin, [7.88, 1.88, 2.4], 0xffcb8a, 2.27, 2.4);
  tools.lamp(cabin, [-2.42, 1.64, 3.34], 0xffa456, 1.26, 1.86);
  tools.lamp(cabin, [-5.02, 1.82, 3.13], 0xffb367, 1.45, 2.53);
  tools.lamp(cabin, [-3.34, 1.39, -7.1], 0xff8e29, 1.56, 2.31);
  tools.lamp(cabin, [5.339, 1.864, -5.68], 0xffd979, 2.34, 3.3);
  let disposed = false,
    ready = false,
    failed = false;
  const loading = new T.LoadingManager();
  const space = makeSpace(new T.TextureLoader(loading), tools, el.clientWidth / Math.max(1, el.clientHeight));
  const orbitCosmos = createOrbitCosmos({ el, scene, drawSpace: space.draw });
  const metal = new T.TextureLoader(loading).load(metalUrl);
  metal.colorSpace = T.NoColorSpace;
  metal.premultiplyAlpha = false;
  metal.wrapS = metal.wrapT = T.RepeatWrapping;
  metal.anisotropy = 4;
  // Downsample diffuse atlases before the first GPU upload on small touch
  // devices. The separate normal texture keeps its full spatial resolution.
  const compact = window.matchMedia("(pointer:coarse)").matches && Math.min(innerWidth, innerHeight) < 920;
  const atlases = roomAtlases(compact, () => {
    redraw = true;
  });
  const mapLimit = Math.min(renderer.capabilities.maxTextureSize, compact ? 2560 : 5120);
  function prepareMap(map: T.Texture) {
    map.anisotropy = Math.min(renderer.capabilities.getMaxAnisotropy(), compact ? 2 : 4);
    const img = map.image as HTMLImageElement | ImageBitmap;
    if (img.width <= mapLimit && img.height <= mapLimit) return;
    const factor = mapLimit / Math.max(img.width, img.height);
    const surface = document.createElement("canvas");
    surface.width = Math.round(img.width * factor);
    surface.height = Math.round(img.height * factor);
    const ctx = surface.getContext("2d", { alpha: false });
    if (!ctx) return;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(img, 0, 0, surface.width, surface.height);
    map.image = surface;
    map.needsUpdate = true;
    if (typeof ImageBitmap !== "undefined" && img instanceof ImageBitmap) img.close();
  }

  const updateIndex: ((visible: (id: number, gate: number, code: number) => boolean) => void)[] = [];
  const lids: T.Mesh[] = [];
  let starter01 = false, newlyLoaded = false;
  const starter = pilotCabin(ship, metal, renderer, space.panorama, disposeTree, () => { redraw = true; });
  const terminal = orbitalTerminal(scene, disposeTree, () => { redraw = true; });
  const fail = () => {
    if (!disposed && !failed) {
      failed = true;
      events.onStatus("error");
    }
  };
  loading.onError = fail;
  loading.onLoad = () => {
    if (!disposed && !failed) ready = true;
  };
  const assets = assemblyAssets(renderer.capabilities.getMaxAnisotropy(), atlases.prepare,
    (asset, secondary, { finishes, plates }) => {
      asset.updateMatrixWorld(true);
      asset.traverse((o) => {
        if (!(o instanceof T.Mesh)) return;
        const map = o.material.map as T.Texture;
        prepareMap(map);
        o.material.dispose();

        const jobs = unbakeJobs(o.geometry, o.matrixWorld);
        if (!atlases.owns(map)) {
          const clean = unbakeImage(map.image as ImageBitmap, jobs);
          if (clean) {
            map.image = clean;
            map.needsUpdate = true;
          }
        }
        o.material = surface(o.matrixWorld, map, metal, finishes, plates, space.reflection, furniture.transforms);
        if (/^lid/i.test(map.name)) lids.push(o);
        o.frustumCulled = false;
        o.material.uniforms.sight.value = sight;
        atlases.bind(map, o.material.uniforms.atlas, jobs);
        coatings.push(o.material);
        eraseProps(o.geometry, o.matrixWorld);
        const choose = partition(o.geometry);
        exterior.register(o);
        updateIndex.push((visible) => {
          choose(visible);
          o.visible = o.geometry.drawRange.count > 0;
        });
      });
      (secondary ? extras : interiors).add(asset);
      newlyLoaded = !starter01;
    }, disposeTree);

  function available(view: AssemblyPlan) {
    if (view.starter) {
      if (!starter.available) starter.request();
      return starter.available;
    }
    const status = assets.prepare(view);
    if (status === "failed") fail();
    return status === "ready";
  }
  let wanted = selectAssembly(state, false);
  available(wanted);
  terminal.ready(wanted.starter, state.departure);

  function mountRooms({ plan, starter: pilot }: AssemblyPlan, base: Equipment) {
    if (starter01 !== pilot) {
      starter01 = pilot;
      original.visible = !pilot;
      starter.mount(base, pilot);
      orbitCosmos.pilot(pilot);
      if (pilot) atlases.suspend();
    }
    active = activeRooms(plan);
    bounds = envelope(active, plan.rooms);
    arrays?.remove();
    arrays = base.mounts.length ? collectors(base, metal) : undefined;
    if (arrays) ship.add(arrays.frame);
    if (!pilot) {
      caps.mount(plan);
      lights.install(plan);
    }
    halls = plan.links.filter(l => !l.builtIn).map(passage);
    rotunda = plan.rooms.find(r => r.id === 3);
    el.dataset.pilot = pilot ? "01" : "assembly";
    el.dataset.rooms = String(plan.ids.length);
    el.dataset.connections = String(plan.links.length);
    el.dataset.modules = plan.ids.join(",");
    el.dataset.joints = String(plan.links.filter(l => l.custom).length);
  }

  function installGeometry(view: AssemblyPlan, base: Equipment, changed: boolean) {
    const { plan, placement, building, phase } = view;
    const clearance = driveClearance(view, base);
    thrust = clearance.thrust;
    if (!changed) return;
    const handoff = phase === "handoff";
    const extendedDrive = base.extension && (!building || thrust.length === 2);
    engines.set(extendedDrive ? base.thrusters : []);
    const visible = install(plan, coatings, building ? placement : undefined, handoff, clearance.blocked);
    exterior.mount(plan, visible, coatings[0]!.uniforms.doors!.value);
    const choose = furniture.visible(plan, visible);
    for (const apply of updateIndex) apply(choose);
    extras.visible = view.hasExtra || (handoff && view.needExtra);
  }

  function changeAssembly() {
    const open = Boolean(state.yard?.open);
    if (pending !== open) {
      pending = open;
      redraw = true;
    }
    wanted = selectAssembly(state, starter.failed, wanted);
    if (mounted === wanted && !newlyLoaded) return true;
    if (!available(wanted)) return false;
    const { plan, placement } = wanted;
    const changed = assemblyChanges(wanted, mounted);
    if (placement !== mounted?.placement) {
      workSocket = placement && collars(placement.link);
      workLinks = placement?.additional.map(passage);
    }
    if (changed.rooms || !hull) {
      hull = layout(plan);
      mountRooms(wanted, hull);
    }
    if (changed.frame || !framing) framing = frameFor(wanted, hull);
    if (changed.crew) {
      if (!starter01) furniture.mount(plan);
      team.configure(active, { rooms: plan.rooms, links: plan.links, furniture: plan.furniture, starter01 }, state.life);
      rosterAt = -1;
      lastPost = "";
      assigned = {};
    }
    if (starter01) thrust = framing.thrusters;
    else installGeometry(wanted, hull, changed.geometry || newlyLoaded);
    el.dataset.thrusters = String(canThrust(state) ? thrust.length : 0);
    mounted = wanted;
    newlyLoaded = false;
    redraw = true;
    return true;
  }
  let width = 0,
    height = 0,
    scale = 1;
  function resize() {
    if (document.hidden || state.obscured) return;
    width = Math.max(1, el.clientWidth);
    height = Math.max(1, el.clientHeight);
    scale = Math.min(window.devicePixelRatio || 1, 2, Math.sqrt(4150000 / (width * height)));
    renderer.setPixelRatio(scale);
    renderer.setSize(width, height, false);
    redraw = true;
  }
  let redraw = true;
  const focus = targeting(
    team,
    ship,
    camera,
    canvas,
    state,
    {
      select: events.onTalk,
      place: events.onPlace,
      exit: events.onExit,
      hold: events.onCrewHold,
    },
    () => {
      redraw = true;
      rosterAt = -1;
    },
  );
  state.orders = focus.controls;
  let grabbed: string | undefined;
  let lastFocus: string | undefined;
  let lastTeam = "",
    lastPost = "";
  let assigned: Record<string, number> = {};
  const crewEvents: CrewEventTracker = { meetingKey: "[]" };
  const observer = new ResizeObserver(resize);
  observer.observe(el);
  let angle = ISO.angle,
    tilt = ISO.tilt,
    zoom = 1,
    desiredAngle = angle,
    desiredTilt = tilt;
  let lastReset = state.reset,
    gripped = false,
    moved = false,
    pan = false,
    pinch = 0;
  const drag = new T.Vector2(),
    offset = new T.Vector3(),
    desiredOffset = new T.Vector3();
  const pointers = new Map<number, T.Vector2>();
  const places = () => Array.from(pointers.values());
  function free() {
    if (!state.free) events.onOrbit();
    redraw = true;
  }
  function applyZoom(n: number) {
    state.zoom = clampZoom(n, state.count);
    events.onZoom(state.zoom);
    redraw = true;
  }
  const gripCenter = new T.Vector2();
  const axis = new T.Vector3();
  function translate(dx: number, dy: number, m: number) {
    desiredOffset.addScaledVector(axis.set(1, 0, 0).applyQuaternion(camera.quaternion), dx * m);
    desiredOffset.addScaledVector(axis.set(0, 1, 0).applyQuaternion(camera.quaternion), -dy * m);
    desiredOffset.clampLength(0, Math.max(9, Math.hypot(bounds.width, bounds.depth) * 0.5));
  }
  function anchoredZoom(x: number, y: number, start: number) {
    if (!ready) return;
    if (state.zoom > 1 && state.zoom > start) {
      const rect = canvas.getBoundingClientRect();
      const m =
        ((2 * eye.length() * Math.tan(T.MathUtils.degToRad(camera.fov / 2))) / height) *
        (1 / start - 1 / state.zoom);
      translate(
        x - rect.left - width * 0.5 + (camera.view?.offsetX ?? 0),
        y - rect.top - height * 0.5 + (camera.view?.offsetY ?? 0),
        m,
      );
    } else if (state.zoom < start && start > 1)
      desiredOffset.multiplyScalar(Math.max(0, (state.zoom - 1) / (start - 1)));
  }
  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const delta = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? height : 1);
    if (delta === 0) return;
    const start = state.zoom;
    applyZoom(
      start *
        Math.exp(
          -Math.sign(delta) *
            Math.min(0.255, Math.max(0.012, Math.abs(delta) * (e.ctrlKey ? 0.012 : 0.00165))),
        ),
    );
    anchoredZoom(e.clientX, e.clientY, start);
  }
  function begin(e: PointerEvent) {
    if (e.button > 2) return;
    canvas.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, new T.Vector2(e.clientX, e.clientY));
    drag.set(e.clientX, e.clientY);
    gripped = true;
    moved = pointers.size > 1;
    pan = e.shiftKey || e.button !== 0;
    grabbed = ready && !pan && pointers.size === 1 ? focus.pick(e) : undefined;
    if (pointers.size === 2) {
      const pair = places();
      pinch = pair[0]!.distanceTo(pair[1]!);
      gripCenter.addVectors(pair[0]!, pair[1]!).multiplyScalar(0.5);
    }
    canvas.style.cursor = pan ? "move" : "grabbing";
  }
  function move(e: PointerEvent) {
    const point = pointers.get(e.pointerId);
    if (!gripped || !point) {
      if (!ready || state.yard?.selection || e.pointerType === "touch") return;
      if (focus.pick(e)) {
        focus.clear();
        canvas.style.cursor = "pointer";
      } else if (!state.selected || !focus.aim(e, state.selected)) {
        canvas.style.cursor = "grab";
      }
      return;
    }
    point.set(e.clientX, e.clientY);
    if (pointers.size > 1) {
      const pair = places();
      const dist = pair[0]!.distanceTo(pair[1]!);
      const start = state.zoom,
        x = gripCenter.x,
        y = gripCenter.y;
      gripCenter.addVectors(pair[0]!, pair[1]!).multiplyScalar(0.5);
      if (pinch > 0) {
        applyZoom((state.zoom * dist) / pinch);
        anchoredZoom(x, y, start);
        const m = (2 * eye.length() * Math.tan(T.MathUtils.degToRad(camera.fov / 2))) / height / state.zoom;
        translate(x - gripCenter.x, y - gripCenter.y, m);
      }
      pinch = dist;
      moved = true;
      return;
    }
    const dx = e.clientX - drag.x,
      dy = e.clientY - drag.y;
    if (!moved && Math.hypot(dx, dy) < (e.pointerType === "touch" ? 7 : 4)) return;
    if (!moved && grabbed && !state.paused) focus.select(grabbed, true);
    moved = true;
    if (grabbed && !state.paused) {
      focus.aim(e, grabbed);
      return;
    }
    focus.clear();
    free();
    drag.set(e.clientX, e.clientY);
    if (pan) {
      const m = (2 * eye.length() * Math.tan(T.MathUtils.degToRad(camera.fov / 2))) / height / zoom;
      translate(-dx, -dy, m);
    } else {
      desiredAngle -= (dx * 5.9) / Math.min(width, 1.6 * height);
      desiredTilt = T.MathUtils.clamp(desiredTilt + (dy * 3.75) / height, -1.563, 1.563);
    }
  }
  function release(e: PointerEvent) {
    if (!pointers.has(e.pointerId)) return;
    pointers.delete(e.pointerId);
    if (pointers.size > 0) {
      drag.copy(places()[0]!);
      return;
    }
    gripped = false;
    canvas.style.cursor = "grab";
    if (e.type === "pointerup" && cabin.visible && ready && !pan) {
      if (grabbed && moved && !state.paused) focus.aim(e, grabbed, true);
      else if (!moved && grabbed) focus.select(grabbed);
      else if (!moved && state.selected && !state.paused) focus.aim(e, state.selected, true);
    }
    grabbed = undefined;
  }
  const controller = new AbortController(),
    options = { signal: controller.signal };
  const positionDock = placementInput(el.parentElement!, canvas, ship, camera, state, controller.signal);
  canvas.addEventListener("pointerleave", focus.clear, options);
  canvas.addEventListener("wheel", onWheel, { ...options, passive: false });
  canvas.addEventListener("pointerdown", begin, options);
  canvas.addEventListener("pointermove", move, options);
  canvas.addEventListener("pointerup", release, options);
  canvas.addEventListener("pointercancel", release, options);
  canvas.addEventListener("lostpointercapture", release, options);
  canvas.addEventListener("contextmenu", (e) => e.preventDefault(), options);
  canvas.addEventListener(
    "webglcontextlost",
    (e) => {
      e.preventDefault();
      fail();
    },
    options,
  );
  canvas.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "+" || e.key === "=") applyZoom(state.zoom + 0.1);
      else if (e.key === "-") applyZoom(state.zoom - 0.1);
      else if (e.key === "0") {
        state.reset++;
        applyZoom(1);
      } else if (e.key.startsWith("Arrow")) {
        free();
        desiredAngle += e.key === "ArrowLeft" ? 0.16 : e.key === "ArrowRight" ? -0.16 : 0;
        desiredTilt = T.MathUtils.clamp(
          desiredTilt + (e.key === "ArrowUp" ? 0.12 : e.key === "ArrowDown" ? -0.12 : 0),
          -1.563,
          1.563,
        );
      } else return;
      e.preventDefault();
    },
    options,
  );

  const center = new T.Vector3(),
    eye = new T.Vector3();
  let held = Number(state.pinRoof),
    deployment = Number(state.solar);
  let shown = false;
  let powered: boolean | undefined;
  let seenLife: LifeSnapshot | undefined;
  const simClock: SimulationClock = {
    time: seedSimulationTime(state.seconds, state.life?.seconds),
    skySeconds: 0,
    prev: 0,
    wasPaused: state.paused,
  };
  function flightPower() {
    const started = canThrust(state);
    if (powered !== started) {
      powered = started;
      engines.power(started);
      el.dataset.flightStarted = String(started);
      el.dataset.thrusters = String(started ? thrust.length : 0);
      redraw = true;
    }
    return started;
  }
  function moveHull(time: number, power: number) {
    ship.position.y = power * 0.046 * Math.sin(time * 0.68);
    ship.rotation.x = power * 0.006 * Math.sin(time * 0.52);
    ship.rotation.z = power * 0.0045 * Math.cos(0.72 * time);
  }
  const animate = (ms: number) => {
    if (disposed || failed || document.hidden || state.obscured) {
      run(false);
      return;
    }
    if (!ready) return;
    if (!changeAssembly() || !framing) return;
    if (!terminal.ready(starter01, state.departure)) return;
    if (lastReset !== state.reset) {
      const inspected = state.focusRoom ? framing.modules.find((r) => r.id === state.focusRoom) : undefined;
      state.focusRoom = undefined;
      const goal = inspected
        ? { angle: ISO.angle + ((inspected.turn ?? 0) * Math.PI) / 2, tilt: 0.67 }
        : state.preset === "iso"
          ? ISO
          : REAR;
      desiredAngle = angle + Math.atan2(Math.sin(goal.angle - angle), Math.cos(goal.angle - angle));
      desiredTilt = state.yard?.selection && state.preset === "iso" ? 0.704 : goal.tilt;
      desiredOffset.set(0, 0, 0);
      if (inspected) {
        const r = inspected;
        const viewAspect = width / height;
        const phone = width < 700 || viewAspect < 0.81;
        const view = fit(framing, goal.angle, goal.tilt, viewAspect, 0, phone, height <= 500);
        const w = r.source?.w ?? r.w,
          d = r.source?.d ?? r.d;
        const span = Math.max(
          (w * 0.92 + d * 0.48) / (0.88 * viewAspect),
          (d * 0.56 + w * 0.32 + 2) / (phone ? 0.49 : 0.704),
        );
        state.zoom = clampZoom(view.span / span, state.count);
        events.onZoom(state.zoom);
        desiredOffset.set(r.x - view.cx, 0.395, -r.y + framing.centre);
      }
      lastReset = state.reset;
      redraw = true;
    }
    const opening = Number(state.pinRoof);
    const steady =
      Math.abs(opening - held) +
        Math.abs(Number(state.solar) - deployment) +
        Math.abs(desiredAngle - angle) +
        Math.abs(desiredTilt - tilt) +
        Math.abs(state.zoom - zoom) +
        desiredOffset.distanceTo(offset) <
      0.0002;
    const started = flightPower();
    if (state.selected !== lastFocus) {
      lastFocus = state.selected;
      redraw = true;
    }
    redraw = orbitCosmos.checkDirty(state, redraw);
    if (steady && !redraw && simClock.wasPaused && state.paused) return;
    // Save power during idle flight but let orbit gestures track the display.
    if (steady && !gripped && ms - simClock.prev < 30 && !redraw) return;
    if (state.life !== seenLife) {
      seenLife = state.life;
      if (seenLife) anchorSimulationClock(simClock, seenLife.seconds);
    }
    const dt = stepSimulationClock(simClock, ms, state.paused, started && state.motion);
    const power = throttle(state);
    const time = simClock.time;
    const skySeconds = simClock.skySeconds;
    state.seconds = time;
    const speed = steady ? 1 : 1 - Math.exp(-dt * (gripped ? 25 : 8.6));
    angle += (desiredAngle - angle) * speed;
    tilt += (desiredTilt - tilt) * speed;
    zoom += (state.zoom - zoom) * speed;
    offset.lerp(desiredOffset, speed);
    held += (opening - held) * (steady ? 1 : 1 - Math.exp(-dt * 10));
    deployment += (Number(state.solar) - deployment) * (steady ? 1 : 1 - Math.exp(-dt * 4.2));
    arrays?.advance(time, state.pinRoof ? 0 : deployment);
    const site = state.yard?.site ?? null;

    const ratio = site?.progress ?? 0;
    const cutoff =
      ratio < 0.97 ? -0.99 + 3.84 * Math.max(0, (ratio - 0.68) / 0.29) : 2.85 + (ratio - 0.97) * 80;
    for (const m of coatings) {
      m.uniforms.cutaway!.value = held;
      m.uniforms.sectionId!.value = site?.room.id ?? -1;
      m.uniforms.sectionHeight!.value = cutoff;
    }
    cabin.visible = people.visible = held > 0.002;
    for (const lid of lids) lid.visible = held <= 0.92 && lid.geometry.drawRange.count > 0;
    const aspect = aimCamera(camera, eye, center, framing, state, {
      width, height, angle, tilt, zoom, offset, deployment, departure: starter01 ? state.departure : undefined,
    });
    for (const r of framing.modules) {
      const v = sight[r.id]!;
      v.set(camera.position.x - r.x, camera.position.z + r.y);
      if (v.lengthSq() < 0.03) v.set(Math.sin(angle), Math.cos(angle));
      else v.normalize();
    }
    sight[27]!.set(camera.position.x - 0.24, camera.position.z + 2.62).normalize();
    if (!starter01) caps.cut(sight, held);
    terminal.update(camera, state.departure, starter01 ? starter.berth : undefined);
    moveHull(time, power);
    ship.worldToLocal(localEye.copy(camera.position));
    cut.x = localEye.x;
    cut.z = localEye.z;
    cut.opening = held;
    const job = site && (workSocket || workLinks?.length)
      ? { ...site, ...workSocket, additional: workLinks ?? site.additional }
      : site;
    welder?.update(job, cut);
    corridors?.update(halls, state.pinRoof, cut);
    burn(time, started ? thrust : [], power);
    if (starter01) {
      starter.update(camera, held, (state.life?.items.length ?? 0) > 0, power);
    } else {
      lights.advance(time);
      exterior.cut(held);
    }
    if (!state.paused || redraw) {
      team.advance(
        time,
        state.chat && state.selected === "mira",
        state.duty,
        state.workingIds,
        state.rosterIds,
        state.cast,
        state.life,
      );
      if (state.posts) {
        const key = JSON.stringify(state.posts);
        if (lastPost !== key && !state.paused) {
          lastPost = key;
          for (const [id, roomId] of Object.entries(state.posts)) {
            if (!active.has(roomId) || assigned[id] === roomId) continue;
            if (team.command(id, { type: "post", roomId })) assigned[id] = roomId;
          }
          for (const id of Object.keys(assigned))
            if (!state.posts[id]) {
              team.command(id, { type: "resume" });
              events.onCrewHold?.(id, false);
              delete assigned[id];
            }
        }
      }
      if (!state.paused && syncCrewEvents(team, state, crewEvents)) {
        rosterAt = -1;
        redraw = true;
      }
    }
    focus.step(time);
    if (rosterAt < 0 || time - rosterAt > 0.75) {
      const rows = team.report();
      const key = JSON.stringify(rows);
      if (lastTeam !== key) {
        events.onRoster(rows);
        lastTeam = key;
      }
      rosterAt = time;
    }
    if (!starter01) atlases.update(
      ms, camera, ship, framing.modules, height * scale,
      held > 0.1, furniture.views, !state.pinRoof || held <= 0.92,
    );
    if (!starter01) chart(time, active.has(3), rotunda);
    orbitCosmos.drawAndSync(state, camera.quaternion, aspect, skySeconds, scale, zoom, time);
    renderer.clear();
    renderer.render(space.scene, space.camera);
    renderer.clearDepth();
    renderer.render(scene, camera);
    advanceDeparture(state, dt, starter01);
    if (state.yard?.selection) positionDock();
    if (!shown) {
      shown = true;
      events.onStatus("ready");
    }
    redraw = false;
  };
  const run = frameLoop(animate, () => {
    // Resume at the latest server reading. Never simulate the hidden interval.
    simClock.prev = 0;
    if (shown) {
      simClock.time = seedSimulationTime(0, state.life?.seconds ?? simClock.time);
      simClock.target = state.life?.seconds;
      simClock.catching = false;
      seenLife = state.life;
      orbitCosmos.resume();
      rosterAt = -1;
    }
    resize();
    redraw = true;
  });
  const visibility = () => run(!disposed && !failed && !state.obscured && !document.hidden);
  state.visibilityChanged = visibility;
  document.addEventListener("visibilitychange", visibility, options);
  visibility();
  return () => {
    disposed = true;
    state.orders = undefined;
    state.visibilityChanged = undefined;
    run(false);
    observer.disconnect();
    controller.abort();
    arrays?.remove();
    welder?.dispose();
    corridors?.dispose();
    caps.dispose();
    engines.dispose();
    terminal.dispose();
    starter.dispose();
    metal.dispose();
    assets.dispose();
    atlases.dispose();
    furniture.dispose();
    disposeTree(scene);
    disposeTree(space.scene);
    space.dispose();
    space.reflection.texture.dispose();
    renderer.dispose();
    canvas.remove();
  };
}
