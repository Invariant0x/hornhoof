import type { Placement } from "./docking";
import type { Pilot } from "./orbit";
import type { Item } from "./yard";
import type { Point } from "./plan";

export type Order = {
  item?: (Item & { valid: boolean; riders?: readonly Item[] }) | null;
  placement?: ReturnType<typeof preview> | null;
  place?: Point;
  edge?: number;
  inset?: { left: number; right: number; top: number; bottom: number };
  opening?: 0 | 1;
  home?: boolean;
  rear?: boolean;
  follow?: string | null;
  select?: string | null;
  room?: number;
  zoom?: number;
  level?: number;
  turn?: [number, number];
  pan?: [number, number];
};

function preview(p: Placement, progress?: number | null) {
  const { id, x, y, w, d, turn = 0 } = p.room;
  const { a, b, start, end, normal, outlet, inlet } = p.link;
  return {
    room: { id, x, y, w, d, turn, closed: p.room.closed ?? [] },
    link: { a, b, start, end, normal, outlet, inlet, gap: p.joint.gap },
    additional: p.additional.map(({ a, b, start, end, normal, outlet, inlet, gap }) => ({
      a, b, start, end, normal, outlet, inlet,
      gap: gap ?? Math.hypot(end[0] - start[0], end[1] - start[1]),
    })),
    valid: !p.issue,
    ...(progress == null ? {} : { progress }),
  };
}

function insets(host: HTMLElement, pilot: Pilot) {
  const width = host.clientWidth, height = host.clientHeight;
  const toolbar = (pilot.yard?.selection ?? pilot.yard?.item) && host.parentElement?.querySelector<HTMLElement>("[data-fit-dock]");
  const box = toolbar?.getBoundingClientRect();
  const beside = box && box.left > width - box.right + 2;
  return {
    left: 0,
    top: Math.min(70, height * 0.12),
    right: beside ? width - box.left : pilot.chat && width >= 800 ? Math.min(480, width * 0.32) : 0,
    bottom: box ? (beside ? 0 : height - box.top) :
      pilot.chat && width < 800 ? height * 0.36 : Math.min(105, height * 0.18),
  };
}

function editing({ yard }: Partial<Pilot>) {
  return !!(yard?.selection || yard?.item);
}

// Send the removal exactly once and keep the same order on ordinary renders.
function drafts({ yard }: Pilot, old: Partial<Pilot>) {
  const order: Order = {};
  const placement = yard?.placement;
  const progress = yard?.site?.progress;
  if (placement !== old.yard?.placement || (placement && progress !== old.yard?.site?.progress))
    order.placement = placement ? preview(placement, progress) : null;
  const item = yard?.item;
  if (item?.current !== old.yard?.item?.current || item?.issue !== old.yard?.item?.issue)
    order.item = item ? { ...item.current, valid: !item.issue, riders: item.riders } : null;
  return order;
}

function frameOrder(host: HTMLElement, pilot: Pilot, old: Partial<Pilot>, resized: boolean) {
  const order = drafts(pilot, old);
  const reset = old.reset !== pilot.reset;
  if (reset) {
    order.home = true;
    if (pilot.preset === "rear") order.rear = true;
  }
  // A new picture has no previous dial. Initialise the absolute level even
  // though it also needs home. An explicit Home still resets the lens.
  if (old.reset === undefined && pilot.zoom !== 1)
    order.level = pilot.zoom;
  if (old.pinRoof !== pilot.pinRoof || reset) order.opening = pilot.pinRoof ? 1 : 0;
  if (pilot.chat !== old.chat || reset || resized || editing(pilot) !== editing(old) || (editing(pilot) && order.placement))
    order.inset = insets(host, pilot);
  return order;
}

// The worker suspends its bridge camera as soon as a draft is open. Restore
// the lens first, then resume the editor with its independent magnification.
function commands(order: Order): Order[] {
  if (order.home && (order.item || order.placement)) {
    const { item, placement, ...camera } = order;
    return [camera, { item, placement }];
  }
  return Object.keys(order).length ? [order] : [];
}

// A visit is a one-shot request. Remember its target only for a rebuilt viewer.
function inspect(order: Order, pilot: Pilot, old: Partial<Pilot>) {
  const first = old.reset === undefined;
  if (!first && (order.home || old.selected !== pilot.selected)) pilot.inspectedRoom = undefined;
  const room = pilot.focusRoom ?? (first ? pilot.inspectedRoom : undefined);
  if (room === undefined) return;
  order.room = pilot.inspectedRoom = room;
  pilot.focusRoom = undefined;
}

/** A new worker gets the current camera and any preview, including after context loss. */
export function cameraOrders(host: HTMLElement, pilot: Pilot) {
  let old: Partial<Pilot> = {};
  // The body the camera was last told: a member whose body becomes known later is selected then.
  let body: string | undefined;
  return (resized = false) => {
    const order = frameOrder(host, pilot, old, resized);
    inspect(order, pilot, old);
    const selected = pilot.selected ? (pilot.aliases?.[pilot.selected] ?? pilot.selected) : undefined;
    if (body !== selected) {
      body = selected;
      order.select = selected ?? null;
      if (!order.home || (old.reset === undefined && order.room === undefined)) {
        order.follow = order.select;
        if (order.room === undefined) order.level = pilot.zoom;
      }
    }
    if (old.zoom !== pilot.zoom && !order.home) {
      // Following a person or framing a room may have changed the lens since the last button press.
      order.level = pilot.zoom;
      order.zoom = pilot.zoom / (old.zoom ?? 1);
    }
    old = {
      chat: pilot.chat,
      reset: pilot.reset,
      pinRoof: pilot.pinRoof,
      zoom: pilot.zoom,
      yard: pilot.yard,
    };
    return commands(order);
  };
}

export type Projection =
  | { kind: "place"; point: Point; edge?: number }
  | { kind: "grips"; points: Point[] }
  | { kind: "pinch"; level: number };

export const validPoint = (point: Point) => Array.isArray(point) && point.length === 2 && point.every(Number.isFinite);
export const validEdge = (edge: number) => Number.isInteger(edge) && edge >= 0 && edge < 4;

function placeAt(pilot: Pilot, point: Point, edge?: number) {
  if (pilot.paused || !validPoint(point)) return;
  const { item, selection } = pilot.yard ?? {};
  if (edge !== undefined) {
    if (!item && validEdge(edge)) selection?.fit?.({ point, edge });
  } else if (item) item.move(point);
  else selection?.fit?.({ point });
}

/** Interpret screen replies against the current draft. Hidden screens cannot move it. */
export function applyProjection(pilot: Pilot, events: {
  zoom: (factor: number) => void;
  grips?: (points: readonly Point[]) => void;
}, m: Projection) {
  if (m.kind === "pinch") {
    if (Number.isFinite(m.level) && m.level > 0) events.zoom(m.level / pilot.zoom);
  } else if (m.kind === "place") {
    placeAt(pilot, m.point, m.edge);
  } else if (pilot.yard?.selection?.fit) {
    const { points } = m;
    const complete = Array.isArray(points) && points.length === 4 && points.every(validPoint);
    events.grips?.(complete ? points : []);
  }
}
