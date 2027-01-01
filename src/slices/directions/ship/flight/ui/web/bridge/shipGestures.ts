import type { Order } from "./shipOrders";
import type { Point } from "./plan";

export type GripInput = (event: PointerEvent, edge: number, wall: Point) => boolean | undefined;

type Grip = { edge: number; wall: Point; startX: number; startY: number; moved: boolean };
type Finger = { x: number; y: number; grip?: Grip };

// One gesture spans the picture and all four floating handles. Once a
// second finger has joined, neither release is a tap, even after a cancel.
function editorPointers(order: (o: Order) => void, zoom: (factor: number) => void, fitting: () => boolean) {
  const held = new Map<number, Finger>();
  let pinching = false;
  function spread() {
    const [a, b] = held.values();
    return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0;
  }
  function press(e: PointerEvent, edge?: number, wall?: Point) {
    const x = e.clientX, y = e.clientY;
    const grip = edge !== undefined && wall ? { edge, wall, startX: x, startY: y, moved: false } : undefined;
    held.set(e.pointerId, { x, y, grip });
    pinching ||= held.size > 1 || (e.pointerType === "touch" && e.isPrimary === false);
  }
  function move(e: PointerEvent, canvas?: HTMLCanvasElement) {
    const finger = held.get(e.pointerId);
    if (!finger || !fitting()) return;
    const before = spread();
    finger.x = e.clientX;
    finger.y = e.clientY;
    if (pinching) {
      const after = spread();
      if (before && after) zoom(after / before);
    } else if (finger.grip) {
      const g = finger.grip, dx = finger.x - g.startX, dy = finger.y - g.startY;
      if (!g.moved && Math.hypot(dx, dy) < 4) return;
      g.moved = true;
      order({ edge: g.edge, place: [g.wall[0] + dx, g.wall[1] + dy] });
    } else if (canvas) {
      const box = canvas.getBoundingClientRect();
      order({ place: [finger.x - box.left, finger.y - box.top] });
    }
  }
  function release(e: PointerEvent, cancel: boolean, canvas?: HTMLCanvasElement) {
    const finger = held.get(e.pointerId);
    if (!finger) return false;
    const { grip } = finger;
    const changed = finger.x !== e.clientX || finger.y !== e.clientY;
    if (!cancel && !pinching && (!grip?.moved || changed)) move(e, canvas);
    const tap = !!grip && !grip.moved && !cancel && !pinching && fitting();
    held.delete(e.pointerId);
    if (!held.size) pinching = false;
    return tap;
  }
  const grip: GripInput = (e, edge, wall) => {
    if (e.type === "pointerdown") press(e, edge, wall);
    else if (e.type === "pointermove") move(e);
    else return release(e, e.type !== "pointerup");
    return false;
  };
  return {
    press, move, release, grip,
    has: (id: number) => held.has(id),
    clear() { held.clear(); pinching = false; },
  };
}

// Coordinates are CSS pixels. The render worker owns hit testing, orbit and pinch.
export function gestures(
  el: HTMLCanvasElement,
  input: (event: unknown) => void,
  order: (event: Order) => void,
  free: () => void,
  zoom: (factor: number) => void,
  fitting: () => boolean,
) {
  const at = (e: PointerEvent | WheelEvent) => {
    const box = el.getBoundingClientRect();
    return { x: e.clientX - box.left, y: e.clientY - box.top, at: e.timeStamp };
  };
  const send = (kind: string, e: PointerEvent) => {
    input({
      kind,
      pointer: e.pointerId,
      ...at(e),
      touch: e.pointerType !== "mouse",
      second: e.shiftKey || e.button > 0,
    });
  };
  const editor = editorPointers(order, zoom, fitting);
  function release(e: PointerEvent, cancel: boolean) {
    if (editor.has(e.pointerId)) editor.release(e, cancel, el);
    else send(cancel ? "cancel" : "up", e);
  }
  el.onpointerdown = (e) => {
    if (e.button > 2) return;
    el.focus({ preventScroll: true });
    el.setPointerCapture(e.pointerId);
    if (fitting() && !e.button && !e.shiftKey) editor.press(e);
    else send("down", e);
  };
  el.onpointermove = (e) => {
    if (!el.hasPointerCapture(e.pointerId)) return;
    if (editor.has(e.pointerId)) return editor.move(e, el);
    send("move", e);
    free();
  };
  el.onpointerup = (e) => release(e, false);
  el.onlostpointercapture = (e) => {
    if (editor.has(e.pointerId) || e.buttons) release(e, true);
  };
  el.onpointercancel = (e) => release(e, true);
  el.oncontextmenu = (e) => e.preventDefault();
  el.addEventListener(
    "wheel",
    (e) => {
      if (e.metaKey) return;
      e.preventDefault();
      const by =
        e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? el.clientHeight : 1) * (e.ctrlKey ? 7.3 : 1);
      if (!by) return;
      if (fitting()) zoom(Math.exp(-by / 600));
      else input({kind: "wheel", by, ...at(e)});
    },
    { passive: false },
  );
  cameraKeys(el, order, zoom);
  return { grip: editor.grip, clear: editor.clear };
}

function cameraKeys(el: HTMLCanvasElement, order: (event: Order) => void, zoom: (factor: number) => void) {
  el.onkeydown = (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const pan: Record<string, [number, number]> = {
      ArrowRight: [-48, 0],
      ArrowLeft: [48, 0],
      ArrowUp: [0, 48],
      ArrowDown: [0, -48],
    };
    if (e.key === "+" || e.key === "=") zoom(1.15);
    else if (e.key === "-") zoom(1 / 1.15);
    else if (e.key === "Home" || e.key === "0") order({ home: true });
    else if (Object.hasOwn(pan, e.key)) order({ pan: pan[e.key] });
    else return;
    e.preventDefault();
  };
}
