import * as T from "three";
import { normals } from "./docking";
import type { Pilot } from "./orbit";

export function placementInput(
  host: HTMLElement,
  canvas: HTMLCanvasElement,
  ship: T.Group,
  camera: T.PerspectiveCamera,
  state: Pilot,
  signal: AbortSignal,
) {
  const pointer = new T.Raycaster(),
    local = new T.Matrix4(),
    bounds = new T.Box3(),
    hit = new T.Vector3();
  const uv = new T.Vector2(),
    screen = new T.Vector3();
  const layer = () => host.querySelector<HTMLDivElement>("[data-dock]");
  function projected(x: number, y: number, h: number) {
    screen.set(x, h, -y).applyMatrix4(ship.matrixWorld).project(camera);
    return new T.Vector2(
      ((1 + screen.x) * canvas.clientWidth) / 2,
      ((1 - screen.y) * canvas.clientHeight) / 2,
    );
  }
  function draw() {
    const selection = state.yard?.selection;
    if (!selection) return;
    const root = layer();
    if (!root) return;
    camera.updateMatrixWorld();
    ship.updateMatrixWorld();
    const { current, locked } = selection;
    const { room: r } = current;
    const w = canvas.clientWidth,
      h = canvas.clientHeight;
    const set = (node: HTMLElement, position: T.Vector2) => {
      node.style.visibility = "visible";
      node.style.left = position.x.toFixed(1) + "px";
      node.style.top = position.y.toFixed(1) + "px";
    };
    const spaces: T.Vector2[] = [];
    if (!locked)
      for (const port of Array.from(root.querySelectorAll<HTMLElement>("[data-port]"))) {
        const p = selection.choices.find((c) => c.out.key === port.dataset.port)?.out;
        if (!p) continue;
        const v = projected(p.point[0], p.point[1], 0.98);
        // Prevent tiny, neighbouring touch targets from being superimposed.
        for (const other of spaces) {
          if (other.distanceTo(v) < 38) v.y += v.y < other.y ? -36 : 36;
        }
        v.x = T.MathUtils.clamp(v.x, 24, w - 24);
        v.y = T.MathUtils.clamp(v.y, 79, h - (w < 700 ? 169 : 110));
        spaces.push(v);
        set(port, v);
      }
    if (locked)
      for (const node of Array.from(root.querySelectorAll<HTMLElement>("[data-coupler]"))) {
        const extra = current.offers.find((l) => l.outlet === node.dataset.coupler);
        if (!extra) continue;
        const pos = projected(
          (extra.start[0] + extra.end[0]) / 2,
          (extra.start[1] + extra.end[1]) / 2,
          1.28,
        );
        pos.x = T.MathUtils.clamp(pos.x, 24, w - 24);
        pos.y = T.MathUtils.clamp(pos.y, h < 485 ? 95 : 133, h - (w < 700 && h > 500 ? 175 : 118));
        spaces.push(pos);
        set(node, pos);
      }
    const actions = root.querySelector<HTMLElement>("[data-actions]");
    if (locked && actions) {
      const pos = projected(r.x, r.y, 0.83);
      const ys: number[] = [];
      for (const i of [-1, 1])
        for (const j of [-1, 1]) {
          const x = r.x + (i * r.w) / 2,
            y = r.y + (j * r.d) / 2;
          ys.push(projected(x, y, 0).y, projected(x, y, 2.46).y);
        }
      const bottom = h - (w < 700 && h > 500 ? 190 : 119);
      pos.y = Math.max(...ys) + 31;
      if (pos.y > bottom && Math.min(...ys) > 179) pos.y = Math.min(...ys) - 30;
      pos.x = T.MathUtils.clamp(pos.x, 109, w - 109);
      pos.y = T.MathUtils.clamp(pos.y, h < 485 ? 109 : 147, bottom);
      for (const other of spaces)
        if (Math.abs(other.x - pos.x) < 123 && Math.abs(other.y - pos.y) < 44) {
          pos.y = other.y + 49 <= bottom ? other.y + 49 : other.y - 49;
        }
      set(actions, pos);
    }
  }
  function onRoom(e: PointerEvent) {
    const s = state.yard?.selection;
    if (!s) return false;
    const r = s.current.room,
      b = canvas.getBoundingClientRect();
    uv.set((2 * (e.clientX - b.left)) / b.width - 1, 1 - (2 * (e.clientY - b.top)) / b.height);
    pointer.setFromCamera(uv, camera);
    pointer.ray.applyMatrix4(local.copy(ship.matrixWorld).invert());
    bounds.min.set(r.x - r.w * 0.5, -0.4, -r.y - r.d * 0.5);
    bounds.max.set(r.x + r.w * 0.5, 2.72, -r.y + r.d * 0.5);
    return Boolean(pointer.ray.intersectBox(bounds, hit));
  }
  let active: number | undefined,
    moved = false,
    handle = false,
    gap = 0;
  const start = new T.Vector2(),
    axis = new T.Vector2();
  function begin(e: PointerEvent) {
    const s = state.yard?.selection;
    if (!s || e.button !== 0 || active !== undefined || state.obscured) return;
    const target = e.target as HTMLElement;
    handle = !!target.closest("[data-distance]");
    if (!handle && (target !== canvas || !onRoom(e))) return;
    active = e.pointerId;
    moved = false;
    gap = s.current.joint.gap;
    start.set(e.clientX, e.clientY);
    const { x, y } = s.current.room;
    const [dx, dy] = normals[s.current.out.direction]!;
    axis.copy(projected(x + dx, y + dy, 0.85)).sub(projected(x, y, 0.85));
    if (axis.length() < 7) axis.set(dx * 28, -dy * 28);
    if (axis.length() < 18) axis.setLength(18);
    host.setPointerCapture(active);
    canvas.style.cursor = "grabbing";
    e.stopPropagation();
    e.preventDefault();
  }
  function drag(e: PointerEvent) {
    const s = state.yard?.selection;
    if (!s) return;
    if (active !== e.pointerId) {
      if (e.target === canvas && e.buttons === 0)
        canvas.style.cursor = onRoom(e) ? (s.locked ? "grab" : "pointer") : "grab";
      return;
    }
    e.stopPropagation();
    const dx = e.clientX - start.x,
      dy = e.clientY - start.y;
    if (Math.hypot(dx, dy) > 5) moved = true;
    if (s.locked && moved) s.offset(gap + (dx * axis.x + dy * axis.y) / axis.lengthSq());
  }
  function release(e: PointerEvent) {
    if (active !== e.pointerId) return;
    active = undefined;
    canvas.style.cursor = "grab";
    e.stopPropagation();
    const s = state.yard?.selection;
    if (!s || e.type !== "pointerup" || moved || state.paused) return;
    if (!s.locked) s.latch(s.current.out.key);
    else s.confirm();
  }
  const options = { capture: true, signal };
  host.addEventListener("pointerdown", begin, options);
  host.addEventListener("pointermove", drag, options);
  host.addEventListener("pointerup", release, options);
  host.addEventListener("pointercancel", release, options);
  host.addEventListener("lostpointercapture", release, options);
  window.addEventListener(
    "keydown",
    (e) => {
      const s = state.yard?.selection;
      if (!s || e.defaultPrevented || e.metaKey || e.ctrlKey) return;
      if (e.key === "Escape") s.cancel();
      else if (e.code === "KeyR" && s.locked) s.rotate();
      else return;
      e.preventDefault();
    },
    options,
  );
  return draw;
}
