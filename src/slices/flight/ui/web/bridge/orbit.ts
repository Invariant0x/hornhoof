import type { LifeSnapshot } from "@contract";
import * as T from "three";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { targeting, type Instruction, type Orders } from "./targeting";
import { eraseProps } from "./erase";
import { unbakeImage, unbakeJobs } from "./unbake";
import { fixtures } from "./fixtures";
import { layout, fit, clearsHull } from "./hull/profile";
import { hullLights } from "./hull/bloom";
import { furnishings, sameLayout } from "./furnishings";
import { collectors } from "./hull/solar";
import { surface } from "./surface";
import { roomAtlases } from "./atlases";
import finishUrl from "../assets/models/finishes.png";
import metalUrl from "../assets/models/patina.png";
import plateUrl from "../assets/models/plates.png";
import { activeRooms, commandChart, envelope, partition } from "./assembly";
import { resolvePlan, type Room, type Point, type Plan, type Link } from "./plan";
import expansionUrl from "../assets/models/expansion.glb?url";
import model from "../assets/models/keel.glb?url";

import { install, fittings, endDrives } from "./installation";
import { placementInput } from "./placementInput";
import { attach, corridorHalf, place, spans, type Placement } from "./docking";
import { instruments } from "./instruments";
import { group, workshop } from "./parts";
import { bearing, ISO, REAR, plasma, makeSpace } from "./space";

type Cast = Readonly<Record<string, { name?: string; portrait?: number; gender?: "female" | "male" }>>;
export type Duty = "work" | "idle" | "offline";
export type Sailor = Readonly<{
  id: string;
  name: string;
  room: string;
  action: string;
  working: boolean;
  readyToExit?: boolean;
}>;
export type PatrolEvent = Readonly<{ id: string; at: number }>;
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
    layout: Pick<Plan, "rooms" | "links" | "furniture">,
    life?: LifeSnapshot,
  ) => void;
  report: () => readonly Sailor[];
  command: (id: string, instruction: Instruction) => boolean;
  gather?: (ids: readonly string[]) => { joined: string[]; waiting: string[] };
  patrol?: (id: string) => boolean;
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
  seconds: number;
  workingIds?: ReadonlySet<string>;
  rosterIds?: ReadonlySet<string>;
  meetingIds?: readonly string[];
  patrol?: PatrolEvent;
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
  patrolKey: string;
};

export function syncCrewEvents(
  team: {
    gather?: (ids: readonly string[]) => { joined: string[]; waiting: string[] };
    patrol?: (id: string) => boolean;
  },
  state: { paused: boolean; meetingIds?: readonly string[]; patrol?: PatrolEvent },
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
  if (team.patrol && state.patrol) {
    const key = state.patrol.id + "\0" + state.patrol.at;
    if (key !== tracker.patrolKey) {
      tracker.patrolKey = key;
      if (team.patrol(state.patrol.id)) changed = true;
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
  canvas.setAttribute("aria-label", "Киль в полёте. Вращение мышью, масштаб колесом, перемещение с Shift.");
  canvas.tabIndex = 0;
  canvas.style.cssText = "width:100%;height:100%;display:block;touch-action:none;outline:none;cursor:grab";
  el.appendChild(canvas);
  const tools = workshop();
  const scene = new T.Scene(),
    camera = new T.PerspectiveCamera(11, 1, 0.11, 500);
  const ship = group(scene);
  const interiors = group(ship);
  const cabin = group(interiors);
  const welder = state.yard?.construction(ship);
  const corridors = state.yard?.connect(ship);
  const caps = fittings(ship),
    engines = endDrives(ship);
  let halls: Passage[] = [];
  let workPlacement: Placement | undefined;
  let workSocket: Collars | undefined;
  let workLinks: Passage[] | undefined;
  let thrust: ReturnType<typeof layout>["thrusters"] = [];
  let lastPreview: Placement | undefined;
  const localEye = new T.Vector3();
  const cut = { x: 0, z: 0, opening: 0 };
  let rotunda: Room | undefined;
  const coatings: T.ShaderMaterial[] = [];
  let modulesKey = "",
    sceneKey = "",
    fitKey = "",
    framing: ReturnType<typeof layout> | undefined;
  let pending = false;
  const sight = Array.from({ length: 28 }, () => new T.Vector2());
  let arrays: ReturnType<typeof collectors> | undefined;
  const team = events.crew(cabin, tools);
  let rosterAt = -1;
  const chart = commandChart(cabin);
  let drawnCount = -1,
    active = activeRooms(resolvePlan(4));
  let bounds = envelope(active);
  const extras = group(interiors);
  const lights = fixtures(cabin);
  const exterior = hullLights(ship);
  const furniture = furnishings(cabin);
  let priorLayout: Plan["furniture"];
  const burn = plasma(ship, tools);
  instruments(cabin);
  const key = new T.DirectionalLight(0xffca91, 2.51);
  key.position.set(4, 7, -6);
  scene.add(key, new T.HemisphereLight(0xffdfbe, 0xb26b3c, 1.36));
  tools.lamp(cabin, [7.88, 1.88, 2.4], 0xffcb8a, 2.27, 2.4);
  tools.lamp(cabin, [-2.42, 1.64, 3.34], 0xffa456, 1.26, 1.86);
  tools.lamp(cabin, [-5.02, 1.82, 3.13], 0xffb367, 1.45, 2.53);
  tools.lamp(cabin, [-3.34, 1.39, -7.1], 0xff8e29, 1.56, 2.31);
  tools.lamp(cabin, [5.339, 1.864, -5.68], 0xffd979, 2.34, 3.3);
  let disposed = false,
    ready = false,
    failed = false;
  const loading = new T.LoadingManager();
  const space = makeSpace(new T.TextureLoader(loading), tools);
  const metal = new T.TextureLoader(loading).load(metalUrl);
  metal.colorSpace = T.NoColorSpace;
  metal.premultiplyAlpha = false;
  metal.wrapS = metal.wrapT = T.RepeatWrapping;
  metal.anisotropy = 4;
  const finishes = new T.TextureLoader(loading).load(finishUrl);
  finishes.colorSpace = T.NoColorSpace;
  finishes.wrapS = finishes.wrapT = T.RepeatWrapping;
  finishes.anisotropy = 4;
  const plates = new T.TextureLoader(loading).load(plateUrl);
  plates.flipY = false;
  plates.colorSpace = T.NoColorSpace;
  plates.anisotropy = Math.min(renderer.capabilities.getMaxAnisotropy(), 8);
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
  let extraState: "empty" | "loading" | "loaded" = "empty";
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
  function loadModel(url: string, parent: T.Group) {
    const secondary = parent === extras;
    const loader = new GLTFLoader(secondary ? undefined : loading).setMeshoptDecoder(MeshoptDecoder);
    atlases.prepare(loader);
    const accept = ({ scene: asset }: { scene: T.Group }) => {
      if (disposed) {
        disposeTree(asset);
        return;
      }
      try {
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
        if (secondary) extraState = "loaded";
        parent.add(asset);
        drawnCount = -1;
        sceneKey = "";
      } catch (error) {
        console.error(error);
        disposeTree(asset);
        fail();
      }
    };
    // Offline builds contain the binary as a data URL. Avoid routing tens
    // of MiB through a URL parser and response stream on capable browsers.
    if (url.startsWith("data:") && "fromBase64" in Uint8Array) {
      const key = secondary ? "extension" : "hull";
      const decode = Uint8Array.fromBase64 as (value: string) => Uint8Array<ArrayBuffer>;
      const bytes = decode(url.slice(url.indexOf(",") + 1));
      loading.itemStart(key);
      loader.parse(
        bytes.buffer,
        "",
        (asset) => {
          accept(asset);
          loading.itemEnd(key);
        },
        fail,
      );
    } else loader.load(url, accept, undefined, fail);
  }
  loadModel(model, interiors);
  const extended = (ids: readonly number[]) => ids.some((id) => ![1, 10, 13, 17].includes(id));
  const usesExpansion = (plan: Plan) =>
    extended(plan.ids) || !!plan.furniture?.some((m) => !m.hidden && extended([m.source.room]));
  if (usesExpansion(state.yard?.plan ?? resolvePlan(state.count))) {
    extraState = "loading";
    loadModel(expansionUrl, extras);
  }
  function changeAssembly() {
    const plan = state.yard?.plan ?? resolvePlan(state.count);
    const site = state.yard?.site;
    const count = plan.ids.length;
    const hasExtra = usesExpansion(plan);
    const needExtra = hasExtra || (site && extended([site.room.id]));
    if (needExtra && extraState === "empty") {
      extraState = "loading";
      loadModel(expansionUrl, extras);
    }
    if (hasExtra && extraState !== "loaded") return;
    const signature =
      plan.ids.join("-") +
      "/" +
      plan.links
        .filter((l) => l.custom)
        .map((l) => [l.outlet, l.inlet, ...l.end].join("."))
        .join(",");
    const placement = state.yard?.placement;
    if (placement !== workPlacement) {
      workPlacement = placement;
      workSocket = placement && collars(placement.link);
      workLinks = placement?.additional.map(passage);
    }
    const handoff = !!site && site.progress !== null && site.progress >= 0.68;
    const building = site?.progress != null;
    const newFrame =
      signature +
      "/" +
      (placement
        ? [
            placement.joint.parent,
            placement.joint.entry,
            building ? "build" : state.yard?.selection?.locked ? "anchor" : "choice",
          ].join("-")
        : "");
    if (newFrame !== fitKey) {
      if (placement) {
        // Keep the camera still as the player pulls along the docking axis.
        const p = state.yard?.selection?.locked ? place(plan, placement.out, placement.entry, 5) : placement;
        const framePlan = {
          ...plan,
          rooms: plan.rooms.map((r) => (r.id === p.room.id ? p.room : r)),
          ids: [...plan.ids, p.room.id],
        };
        framing = layout(framePlan);
      } else framing = layout(plan);
      fitKey = newFrame;
      redraw = true;
    }
    const changedRooms = modulesKey !== signature;
    const moved = !sameLayout(plan.furniture, priorLayout);
    if (changedRooms) {
      modulesKey = signature;
      active = activeRooms(plan);
      bounds = envelope(active, plan.rooms);
      const next = collectors(layout(plan), metal);
      arrays?.remove();
      arrays = next;
      ship.add(next.frame);
      caps.mount(plan);
      halls = plan.links.filter((l) => !l.builtIn).map(passage);
      rotunda = plan.rooms.find((r) => r.id === 3);
      lights.install(plan);
      redraw = true;
      el.dataset.rooms = String(count);
      el.dataset.connections = String(plan.links.length);
      el.dataset.modules = plan.ids.join(",");
      el.dataset.joints = String(plan.links.filter((l) => l.custom).length);
    }
    if (changedRooms || moved) {
      priorLayout = plan.furniture;
      furniture.mount(plan);
      team.configure(active, { rooms: plan.rooms, links: plan.links, furniture: plan.furniture }, state.life);
      rosterAt = -1;
      lastPost = "";
      assigned = {};
    }
    const visibleKey = signature + "/" + (building ? newFrame : "") + "/" + handoff;
    const geometryChanged = visibleKey !== sceneKey || moved;
    const preview = building ? undefined : placement;
    if (geometryChanged || preview !== lastPreview) {
      sceneKey = visibleKey;
      lastPreview = preview;
      const old = arrays!.h;
      const occupied = placement && !placement.issue ? layout(attach(plan, placement)) : old;
      // A red, invalid outline also occludes exhaust, but cannot be attached.
      const obstacle = preview?.issue
        ? spans({
            ...plan,
            ids: [preview.room.id],
            rooms: [preview.room],
            hasGallery: false,
            links: [preview.link, ...preview.additional],
          })
        : null;
      thrust = old.thrusters.filter(
        (t) =>
          occupied.extension === old.extension &&
          occupied.thrusters.some((n) => n.x === t.x && n.y === t.y) &&
          (!obstacle || clearsHull(t, obstacle)),
      );
      el.dataset.thrusters = String(thrust.length);
      // A moving projection changes the plume only. Keep the current metal,
      // crew routes and closed bulkheads until the build is confirmed.
      if (geometryChanged) {
        const extendedDrive = old.extension && (!building || thrust.length === 2);
        engines.set(extendedDrive ? old.thrusters : []);
        const blocked = building ? occupied.blocked : old.blocked;
        const visible = install(plan, coatings, building ? placement : undefined, handoff, blocked);
        exterior.mount(plan, visible, coatings[0]!.uniforms.doors!.value);
        const choose = furniture.visible(plan, visible);
        for (const apply of updateIndex) apply(choose);
        extras.visible = hasExtra || Boolean(handoff && needExtra);
      }
      redraw = true;
      drawnCount = count;
    }
    if (pending !== Boolean(state.yard?.open)) {
      pending = Boolean(state.yard?.open);
      redraw = true;
    }
  }
  let width = 0,
    height = 0,
    scale = 1;
  function resize() {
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
  let lastFocus: string | undefined,
    covered = false;
  let lastTeam = "",
    lastPost = "";
  let assigned: Record<string, number> = {};
  const crewEvents: CrewEventTracker = { meetingKey: "[]", patrolKey: "" };
  const observer = new ResizeObserver(resize);
  observer.observe(el);
  resize();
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
  let frame = 0,
    shown = false;
  let seenLife: LifeSnapshot | undefined;
  const simClock: SimulationClock = {
    time: seedSimulationTime(state.seconds, state.life?.seconds),
    skySeconds: 0,
    prev: 0,
    wasPaused: state.paused,
  };
  const resetFrameTime = () => {
    simClock.prev = 0;
  };
  document.addEventListener("visibilitychange", resetFrameTime, options);
  const animate = (ms: number) => {
    if (disposed || failed) return;
    frame = requestAnimationFrame(animate);
    if (!ready || document.hidden) return;
    changeAssembly();
    if (drawnCount !== state.count || !arrays || !framing) return;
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
    if (covered !== !!state.obscured) {
      covered = !!state.obscured;
      redraw = true;
    }
    if (state.selected !== lastFocus) {
      lastFocus = state.selected;
      redraw = true;
    }
    if (steady && !redraw && simClock.wasPaused && state.paused) return;
    // Save power during idle flight but let orbit gestures track the display.
    if (steady && !gripped && ms - simClock.prev < (state.obscured ? 200 : 30) && !redraw) return;
    if (state.life !== seenLife) {
      seenLife = state.life;
      if (seenLife) anchorSimulationClock(simClock, seenLife.seconds);
    }
    const dt = stepSimulationClock(simClock, ms, state.paused, state.motion);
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
    arrays.advance(time, state.pinRoof ? 0 : deployment);
    const site = state.yard?.site ?? null;

    const ratio = site?.progress ?? 0;
    const cutoff =
      ratio < 0.97 ? -0.99 + 3.84 * Math.max(0, (ratio - 0.68) / 0.29) : 2.85 + (ratio - 0.97) * 80;
    for (const m of coatings) {
      m.uniforms.cutaway!.value = held;
      m.uniforms.sectionId!.value = site?.room.id ?? -1;
      m.uniforms.sectionHeight!.value = cutoff;
    }
    cabin.visible = held > 0.002;
    for (const lid of lids) lid.visible = held <= 0.92 && lid.geometry.drawRange.count > 0;
    chart(time, active.has(3), rotunda);
    const aspect = width / height;
    const mobile = (width < 700 || aspect < 0.81) && height > 500;
    const wide = height <= 500 && width >= 560 && width < 1050;
    const yardArea = wide ? 0 : state.yard?.busy ? Math.min(0.074, 46 / height) : 0;
    const pageOffset =
      (mobile ? 0.102 : wide ? 0.067 : 0.03) +
      yardArea -
      (state.yard?.selection?.current ? (mobile ? 0.052 : 0.043) : 0);
    const {
      range: distance,
      span: raw,
      cx,
      offsetX,
      offsetY,
    } = fit(framing, angle, tilt, aspect, deployment, mobile, wide);
    const span = raw * (1 + yardArea * (mobile ? 3.45 : 2.84) + (state.yard?.selection ? 0.12 : 0));
    camera.aspect = aspect;
    camera.fov = (2 * Math.atan((span * 0.5) / distance) * 180) / Math.PI;
    camera.zoom = zoom;
    if (state.closeup) center.set(4.83, 1.12, 1.72);
    else center.set(cx, 0.671, -framing.centre);
    center.add(offset);
    eye.copy(bearing(angle, tilt)).multiplyScalar(distance);
    camera.position.copy(eye).add(center);
    for (const r of framing.modules) {
      const v = sight[r.id]!;
      v.set(camera.position.x - r.x, camera.position.z + r.y);
      if (v.lengthSq() < 0.03) v.set(Math.sin(angle), Math.cos(angle));
      else v.normalize();
    }
    sight[27]!.set(camera.position.x - 0.24, camera.position.z + 2.62).normalize();
    caps.cut(sight, held);
    camera.lookAt(center);
    // Keep the depth range tight enough to separate sub-millimetre trim.
    const extent = Math.hypot(framing.length * 0.5, framing.maxSpan) + Math.max(6, offset.length() + 2);
    camera.near = Math.max(1, distance - extent);
    camera.far = distance + extent;
    camera.setViewOffset(
      width,
      height,
      height * (state.closeup ? 0 : offsetX) + (wide ? width * (width < 725 ? 0.138 : 0.07) : 0),
      height * (pageOffset + (state.closeup ? 0 : offsetY)),
      width,
      height,
    );
    camera.updateProjectionMatrix();
    ship.position.y = 0.046 * Math.sin(time * 0.68);
    ship.rotation.x = 0.006 * Math.sin(time * 0.52);
    ship.rotation.z = 0.0045 * Math.cos(0.72 * time);
    ship.worldToLocal(localEye.copy(camera.position));
    cut.x = localEye.x;
    cut.z = localEye.z;
    cut.opening = held;
    const job = site && (workSocket || workLinks?.length)
      ? { ...site, ...workSocket, additional: workLinks ?? site.additional }
      : site;
    welder?.update(job, cut);
    corridors?.update(halls, state.pinRoof, cut);
    burn(time, thrust);
    lights.advance(time);
    exterior.cut(held);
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
    // Full-page views cover the canvas. Keep the crew clock alive and
    // avoid submitting an invisible frame to the GPU.
    if (state.obscured && shown) {
      redraw = false;
      return;
    }
    atlases.update(
      ms, camera, ship, framing.modules, height * scale,
      held > 0.1, furniture.views, !state.pinRoof || held <= 0.92,
    );
    space.draw(camera.quaternion, aspect, skySeconds, scale, zoom);
    renderer.clear();
    renderer.render(space.scene, space.camera);
    renderer.clearDepth();
    renderer.render(scene, camera);
    if (state.yard?.selection) positionDock();
    if (!shown) {
      shown = true;
      events.onStatus("ready");
    }
    redraw = false;
  };
  frame = requestAnimationFrame(animate);
  return () => {
    disposed = true;
    state.orders = undefined;
    cancelAnimationFrame(frame);
    observer.disconnect();
    controller.abort();
    arrays?.remove();
    welder?.dispose();
    corridors?.dispose();
    caps.dispose();
    engines.dispose();
    metal.dispose();
    finishes.dispose();
    plates.dispose();
    atlases.dispose();
    furniture.dispose();
    disposeTree(scene);
    disposeTree(space.scene);
    space.reflection.texture.dispose();
    renderer.dispose();
    canvas.remove();
  };
}
