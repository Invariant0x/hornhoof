// The two public workers in a crew-letters/1 package. No game state or scene clock lives here.
import type { Pilot, Sailor } from "./orbit";
import type { Point } from "./plan";
import { cameraOrders, applyProjection, validEdge, validPoint, type Projection, type Order } from "./shipOrders";
import { passageName } from "./passages";
import { tr } from "./labels";
import { lens } from "./camera";
import { shipLoading } from "./shipLoading";
import { uniformUpdates } from "./uniforms";
import { gestures } from "./shipGestures";

export type Scene = {
  refresh?: () => void;
  root: string;
  version?: string;
  problem?: string;
  /** Of the world's download, while the server is at it. */
  percent?: number;
  aliases?: Record<string, string>;
};
type Events = {
  grips?: (points: readonly Point[]) => void;
  status: (value: "loading" | "ready" | "error") => void;
  /** How much of the view is loaded, 0 to 1; 0 when a new view is opened. */
  progress: (part: number) => void;
  tap: (id?: string) => void;
  part?: (name: string) => void;
  roster: (people: readonly Sailor[]) => void;
  zoom: (factor: number) => void;
  free: () => void;
  home: () => void;
};
type FromView =
  | Projection
  | { kind: "helper"; url: string; name: string; id: number; line: MessagePort }
  | { kind: "tap"; tap?: { second: boolean }; pick: { person?: string; part?: string } }
  | { kind: "loading"; part: number }
  | { kind: "sky" | "ready" | "error" | "lost" };
type Row = { id: string; name: string; room?: number; action: string };
type Slow = {
  parts?: Record<string, number>;
  paused?: boolean;
  modules?: { rooms?: { id: number; name?: string }[] };
};
type FromPort =
  | { kind: "answer"; value?: Row[] }
  | {
      kind: "hello";
      setup: { plan?: { rooms?: { id: number; name: string }[] } };
      slow: Slow;
      may?: { speak: boolean };
    }
  | { kind: "beat"; slow?: Slow }
  | { kind: "error" };

function size(host: HTMLElement) {
  return {
    width: Math.max(1, host.clientWidth),
    height: Math.max(1, host.clientHeight),
    scale: window.devicePixelRatio || 1,
  };
}

function openLink(url: URL) {
  const link = new Worker(url, { type: "module", name: "ship-link" });
  const port = () => {
    const { port1, port2 } = new MessageChannel();
    link.postMessage({ kind: "viewer", port: port1 }, [port1]);
    return port2;
  };
  return { link, port };
}

// The world names rooms and actions in Russian, a room with its number.
const roomName = (name: string) => name.replace(/^\D+(?=\s\d+$)|^\D+$/, (said) => tr(said));

function page(port: MessagePort, events: Events, pilot: Pilot) {
  const rooms = new Map<number, string>();
  let hidden = false,
    id = 0,
    previous = "",
    authorised = false;
  const slow: Slow = {};
  const read = () => port.postMessage({ kind: "tell", what: "doing", id: ++id });
  port.onmessage = ({ data }: MessageEvent<FromPort>) => {
    if ((data.kind === "hello" || data.kind === "beat") && data.slow) {
      Object.assign(slow, data.slow);
      for (const r of data.slow.modules?.rooms ?? []) if (r.name) rooms.set(r.id, r.name);
    }
    if (data.kind === "hello") {
      authorised = data.may?.speak === true;
      for (const r of data.setup.plan?.rooms ?? []) rooms.set(r.id, r.name);
      read();
    }
    if (data.kind !== "answer" || !Array.isArray(data.value)) return;
    // The same rows are told again once their bodies get names.
    const key = JSON.stringify([data.value, pilot.aliases]);
    if (key === previous) return;
    previous = key;
    events.roster(
      data.value.map((p) => ({
        id: p.id,
        name: p.name,
        room: p.room == null ? "" : passageName(p.room) ?? roomName(rooms.get(p.room) ?? String(p.room)),
        action: tr(p.action),
        working: false,
      })),
    );
  };
  const timer = window.setInterval(() => {
    if (!hidden) {
      port.postMessage({ kind: "here" });
      read();
    }
  }, 2000);
  return {
    part(name: string) {
      if (hidden || slow.paused || !authorised) return;
      const to = (slow.parts?.[name] ?? 0) > 0.5 ? 0 : 1;
      port.postMessage({ kind: "command", id: ++id, command: { do: "part", name, to } });
    },
    hide(value: boolean) {
      hidden = value;
      port.postMessage({ kind: "control", hidden });
      if (!hidden) read();
    },
    end() {
      clearInterval(timer);
      port.postMessage({ kind: "leave" });
      port.close();
    },
  };
}

function tapOnDeck(pilot: Pilot, events: Events, m: Extract<FromView, { kind: "tap" }>) {
  if (pilot.yard?.selection || pilot.yard?.item) return;
  if (m.pick.person) events.tap(m.pick.person);
  else if (!m.tap?.second && m.pick.part) events.part?.(m.pick.part);
  else if (!m.tap?.second) events.tap();
}

function startHelper(view: Worker, request: Extract<FromView, { kind: "helper" }>) {
  const helper = new Worker(request.url, { type: "module", name: request.name });
  helper.onerror = () => view.postMessage({ kind: "helper-lost", id: request.id, error: "worker" });
  helper.postMessage("line", [request.line]);
  return helper;
}

function picture(
  host: HTMLElement,
  port: MessagePort,
  url: URL,
  assets: string,
  version: string,
  events: Events,
  pilot: Pilot,
  lost: () => void,
  calm: boolean,
) {
  const canvas = document.createElement("canvas");
  const surface = canvas.transferControlToOffscreen();
  const view = new Worker(url, { type: "module", name: "ship-view" });
  canvas.tabIndex = 0;
  canvas.dataset.engine = "ship";
  // The canvas stays out of sight until there is a sky on it; asked to be calm, it comes without a fade.
  if (calm) canvas.dataset.calm = "";
  const helpers: Worker[] = [];
  const uniforms = uniformUpdates((marks) => {
    if (!closed) view.postMessage({ kind: "uniforms", marks });
  });
  const order = (order: Order) => view.postMessage({ kind: "order", order });
  const resize = () => view.postMessage({ kind: "size", ...size(host) });
  const observer = new ResizeObserver(resize);
  let closed = false;
  view.onerror = () => {
    if (!closed) events.status("error");
  };
  view.onmessage = ({ data: m }: MessageEvent<FromView>) => {
    if (closed) return;
    switch (m.kind) {
      case "loading":
        return events.progress(m.part);
      case "sky":
        canvas.dataset.shown = "";
        break;
      case "ready":
        canvas.dataset.shown = "";
        events.status("ready");
        break;
      case "lost":
        lost();
        break;
      case "error":
        events.status("error");
        break;
      case "pinch":
      case "place":
      case "grips":
        if (!host.inert) applyProjection(pilot, events, m);
        break;
      case "tap":
        if (!host.inert) tapOnDeck(pilot, events, m);
        break;
      case "helper":
        helpers.push(startHelper(view, m));
        break;
    }
  };
  host.append(canvas);
  // A worker cannot ask for the fingers itself, and Safari gives the chip of a Mac and of a phone one name.
  const options = { assets, version, helpers: true, lens, calm, touches: navigator.maxTouchPoints };
  view.postMessage({ kind: "open", canvas: surface, world: port, ...size(host), options }, [surface, port]);
  observer.observe(host);
  const fitting = () => !!(pilot.yard?.selection?.fit || pilot.yard?.item);
  // An editor zoom never changes the bridge camera or gets caught at its limit.
  const zoom = (factor: number) => fitting() ? order({ zoom: factor }) : events.zoom(factor);
  const steer = (command: Order) => command.home ? events.home() : order(command);
  const pointers = gestures(canvas, (input) => view.postMessage({ kind: "input", input }), steer, events.free, zoom, fitting);
  return {
    order,
    uniforms,
    grip: pointers.grip,
    cancelGesture: pointers.clear,
    hide(hidden: boolean) {
      if (hidden) pointers.clear();
      view.postMessage({ kind: "hidden", hidden });
      if (!hidden) resize();
    },
    end() {
      closed = true;
      observer.disconnect();
      canvas.remove();
      view.postMessage({ kind: "close" });
      for (const helper of helpers) helper.terminate();
      view.terminate();
    },
  };
}

function connect(scene: Scene) {
  if (!("transferControlToOffscreen" in HTMLCanvasElement.prototype))
    throw new Error("OffscreenCanvas unavailable");
  const base = new URL(scene.root, location.origin);
  if (base.origin !== location.origin || !scene.version) throw new Error("Invalid world address");
  const version = "?v=" + encodeURIComponent(scene.version!);
  const assets = new URL("assets/", base).href,
    socket = new URL("live", base);
  socket.protocol = location.protocol === "https:" ? "wss:" : "ws:";
  const { link, port } = openLink(new URL("link.js" + version, base));
  return { base, version, assets, socket, link, port };
}

/** Keep the worker and its downloads when a panel covers the deck. Reopen only after a loss. */
export function mountShip(host: HTMLElement, scene: Scene, pilot: Pilot, events: Events) {
  const { base, version, assets, socket, link, port } = connect(scene);
  let ui: ReturnType<typeof page> | undefined;
  let view: ReturnType<typeof picture> | undefined;
  let ship: string | undefined,
    lost = 0,
    closed = false,
    first = true,
    disconnected = false,
    ready = false;
  // Read when needed: a new member changes the map, and the view lives on.
  const aliases = () => new Map(Object.entries(pilot.aliases ?? {}));
  const member = (body: string) => [...aliases()].find(([, of]) => of === body)?.[0];
  const loading = shipLoading(() => events.status("error"));
  loading.wait();
  const handlers: Events = {
    ...events,
    progress(part) {
      if (disconnected) return;
      loading.progress(part);
      events.progress(part);
    },
    status(value) {
      ready = value === "ready";
      if (ready) events.progress(1);
      loading.clear();
      events.status(value);
    },
    tap(id) {
      events.tap(id ? (member(id) ?? id) : undefined);
    },
    part(name) {
      ui?.part(name);
    },
    roster(rows) {
      if (rows.some((p) => p.id.startsWith("hh.") && !member(p.id))) scene.refresh?.();
      events.roster(rows.map((p) => ({ ...p, id: member(p.id) ?? p.id })));
    },
  };
  let orders: ReturnType<typeof cameraOrders>;
  const hide = () => {
    const blocked = document.hidden || !!pilot.obscured;
    host.inert = blocked;
    view?.hide(blocked);
    ui?.hide(blocked);
  };
  const update = (resized = false) => {
    if (!view) return;
    if (pilot.paused || !(pilot.yard?.selection?.fit || pilot.yard?.item)) view.cancelGesture();
    void view.uniforms(pilot.cast, aliases());
    for (const command of orders(resized)) view.order(command);
  };
  const open = (again = false) => {
    events.progress(0);
    view?.end();
    ui?.end();
    ready = false;
    loading.clear();
    loading.wait();
    events.status("loading");
    ui = page(port(), handlers, pilot);
    view = picture(
      host,
      port(),
      new URL("view.js" + version, base),
      assets,
      version,
      handlers,
      pilot,
      () => {
        if (++lost > 2) return events.status("error");
        open(true);
      },
      // A lost view comes back where it was: no approach and no fade, as for a person who asked for less motion.
      again || !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches,
    );
    orders = cameraOrders(host, pilot);
    update();
    hide();
  };
  link.onerror = () => events.status("error");
  link.onmessage = ({ data: m }) => {
    if (closed) return;
    if (m.kind === "error") return events.status("error");
    if (m.kind !== "line") return;
    if (!m.up) {
      if (!disconnected && !first) events.status("loading");
      // A ship already seen waits with an empty bar until the line is back.
      if (ready) events.progress(0);
      disconnected = true;
      loading.wait();
      return;
    }
    if (disconnected && ready) handlers.status("ready");
    disconnected = false;
    if (first || ship !== m.ship) {
      first = false;
      ship = m.ship;
      try {
        open();
      } catch {
        ui?.end();
        view?.end();
        events.status("error");
      }
    }
  };
  const resetInsets = () => update(true);
  window.addEventListener("resize", resetInsets);
  pilot.visibilityChanged = hide;
  document.addEventListener("visibilitychange", hide);
  link.postMessage({ kind: "start", assets, version, host: socket.href });
  return {
    update,
    grip(e: PointerEvent, edge: number, wall: Point) {
      if (!ready || host.inert || pilot.paused || !pilot.yard?.selection?.fit) return;
      if (validEdge(edge) && validPoint(wall)) return view?.grip(e, edge, wall);
    },
    end() {
      closed = true;
      loading.clear();
      document.removeEventListener("visibilitychange", hide);
      window.removeEventListener("resize", resetInsets);
      pilot.visibilityChanged = undefined;
      host.inert = false;
      ui?.end();
      view?.end();
      link.terminate();
    },
  };
}
