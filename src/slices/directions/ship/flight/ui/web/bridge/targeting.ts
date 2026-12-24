import * as T from "three";
import { beacon } from "./beacons";
import type { CrewFactory, Pilot } from "./orbit";

export type Instruction =
  | { type: "sit"; seat: string }
  | { type: "move"; x: number; z: number }
  | { type: "post"; roomId: number }
  | { type: "rest" | "resume" | "airlock" };
export type Orders = {
  command: (id: string, command: Instruction) => boolean;
  release: (id: string) => boolean;
};
export type TargetEvents = {
  select: (id?: string, moving?: boolean) => void;
  place: (id: string, result: "move" | "miss" | "outside" | "sit" | "occupied") => void;
  exit: (id: string) => void;
  /** Explicit captain order given in 3D (true) or released back to the routine (false). */
  hold?: (id: string, hold: boolean) => void;
};
type Party = ReturnType<CrewFactory>;

// The pointer targets the live rig rather than its initial duty station.
// All coordinates for routing are converted back to deck metres, even in
// a tilted, off-centre or zoomed-in view.
export function targeting(
  team: Party,
  ship: T.Group,
  camera: T.PerspectiveCamera,
  canvas: HTMLCanvasElement,
  state: Pilot,
  events: TargetEvents,
  redraw: () => void,
) {
  const actorMark = beacon(ship, true),
    cursorMark = beacon(ship, false);
  const marker = actorMark.plane,
    target = cursorMark.plane;
  let pulse = -1;
  const ray = new T.Raycaster();
  const flat = new T.Plane(new T.Vector3(0, 1, 0), -0.07);
  const matrix = new T.Matrix4(),
    temp = new T.Vector3(),
    ground = new T.Vector3();
  let leaving: { actor: T.Group; origin: T.Vector3; start: number } | undefined;
  const command = (id: string, order: Instruction) => {
    if (state.paused) return false;
    const ok = team.command(id, order);
    if (ok) {
      events.hold?.(id, order.type !== "resume");
      redraw();
    }
    return ok;
  };
  function release(id: string) {
    if (state.paused || leaving || !team.report().find((row) => row.id === id)?.readyToExit) return false;
    const actor = team.actors.get(id);
    if (!actor) return false;
    team.remove(id);
    ship.attach(actor);
    actor.visible = true;
    for (const mesh of actor.children) {
      if (mesh instanceof T.Mesh && mesh.geometry instanceof T.PlaneGeometry) mesh.visible = false;
    }
    leaving = { actor, origin: actor.position.clone(), start: state.seconds };
    events.exit(id);
    redraw();
    return true;
  }
  function step(time: number) {
    const actor = state.selected ? team.actors.get(state.selected) : undefined;
    marker.visible = !!actor && actor.visible && state.pinRoof;
    if (actor && marker.visible) {
      const mid = actor.getObjectByName("spine") ?? actor;
      mid.getWorldPosition(temp);
      ship.worldToLocal(temp);
      marker.position.set(temp.x, Math.max(0.104, actor.position.y + 0.074), temp.z);
      actorMark.clock.value = state.motion ? time : 0;
    }
    if (target.visible) {
      cursorMark.clock.value = state.motion ? time : 0;
      if (!state.pinRoof || !state.selected || state.paused || state.yard?.selection)
        target.visible = false;
      else if (pulse >= 0) {
        const age = Math.max(0, time - pulse);
        target.visible = age < 0.78;
        cursorMark.age.value = state.motion ? age / 0.78 : 0;
      }
    }
    if (leaving) {
      const { actor: a, origin: v, start } = leaving;
      const dt = time - start;
      // Follow the same character through the outer port, beyond the ship.
      a.position.set(
        v.x - dt * dt * 1.14,
        v.y + 0.63 * dt + 0.29 * dt * dt,
        v.z + dt * 1.18 + dt * dt * 0.42,
      );
      a.rotation.x = dt * 0.69;
      a.rotation.z = -dt * 0.48;
      a.scale.setScalar(Math.max(0.005, 1 - (dt / 4.5) ** 2));
      if (dt >= 4.5) {
        a.visible = false;
        leaving = undefined;
      }
    }
  }
  function pick(e: PointerEvent) {
    if (!state.pinRoof || state.yard?.selection || state.obscured) return;
    const r = canvas.getBoundingClientRect();
    camera.updateMatrixWorld();
    const x = e.clientX - r.left,
      y = e.clientY - r.top;
    // A bounding capsule from hip to head works for seated, prone and standing poses.
    let target: string | undefined,
      score = Infinity;
    const project = (o: T.Object3D) => {
      o.getWorldPosition(temp).project(camera);
      return new T.Vector2(((temp.x + 1) * r.width) / 2, ((1 - temp.y) * r.height) / 2);
    };
    for (const [id, actor] of team.actors) {
      if (!actor.visible) continue;
      const a = project(actor.getObjectByName("spine") ?? actor);
      const b = project(actor.getObjectByName("head") ?? actor);
      const length = Math.max(1, a.distanceTo(b));
      const k = T.MathUtils.clamp(
        ((x - a.x) * (b.x - a.x) + (y - a.y) * (b.y - a.y)) / (length * length),
        -0.63,
        1.16,
      );
      const dist = a.lerp(b, k).distanceTo(new T.Vector2(x, y));
      if (dist < Math.max(e.pointerType === "touch" ? 19 : 10, length * 0.55) && dist < score) {
        score = dist;
        target = id;
      }
    }
    return target;
  }

  function destination(e: PointerEvent, id: string) {
    const r = canvas.getBoundingClientRect();
    const cursorX = e.clientX - r.left,
      cursorY = e.clientY - r.top;
    const reach = e.pointerType === "touch" ? 16 : 8;
    // Seats are indexed on the same live layout used by pathfinding.
    // Pick at cushion height so an oblique view does not put the click behind the seat.
    camera.updateMatrixWorld();
    let closest: ReturnType<Party["seats"]>[number] | undefined;
    let best = Infinity;
    for (const seat of team.seats()) {
      temp.set(seat.x, seat.y, seat.z).applyMatrix4(ship.matrixWorld).project(camera);
      if (temp.z > 1 || temp.z < -1) continue;
      const dx = ((temp.x + 1) * r.width) / 2 - cursorX;
      const dy = ((1 - temp.y) * r.height) / 2 - cursorY;
      const dist = dx * dx + dy * dy;
      temp
        .set(seat.x, seat.y, seat.z)
        .applyMatrix4(ship.matrixWorld)
        .applyMatrix4(camera.matrixWorldInverse);
      const radius = Math.max(
        reach,
        (0.335 * r.height * camera.projectionMatrix.elements[5]!) / Math.max(1, -2 * temp.z),
      );
      if (dist < best && dist <= radius * radius) {
        closest = seat;
        best = dist;
      }
    }
    if (closest) {
      const busy = !!closest.occupiedBy && closest.occupiedBy !== id;
      return { x: closest.x, y: closest.y + 0.045, z: closest.z, seat: closest.id, busy };
    }
    ray.setFromCamera(new T.Vector2((2 * cursorX) / r.width - 1, 1 - (2 * cursorY) / r.height), camera);
    ray.ray.applyMatrix4(matrix.copy(ship.matrixWorld).invert());
    const hit = ray.ray.intersectPlane(flat, ground);
    if (!hit) return;
    const x = hit.x,
      z = hit.z;
    const plan = state.yard?.plan;
    if (
      plan &&
      !plan.rooms.some(
        (room) =>
          plan.ids.includes(room.id) &&
          Math.abs(x - room.x) <= room.w / 2 &&
          Math.abs(z + room.y) <= room.d / 2,
      ) &&
      !(plan.hasGallery && x >= -0.82 && x <= 1.33 && z <= 0 && z >= -5.09) &&
      !plan.links.some(
        ({ start: [a, b], end: [c, d] }) =>
          x >= Math.min(a, c) - 0.7 &&
          x <= Math.max(a, c) + 0.7 &&
          -z >= Math.min(b, d) - 0.7 &&
          -z <= Math.max(b, d) + 0.7,
      )
    )
      return;
    return { x, y: 0.104, z, seat: undefined, busy: false };
  }
  function clear() {
    if (pulse < 0) target.visible = false;
  }
  function aim(e: PointerEvent, id: string, commit = false) {
    if (!state.pinRoof || state.paused || state.yard?.selection || state.obscured) return clear();
    const dest = destination(e, id);
    if (!dest) {
      clear();
      if (commit) events.place(id, "outside");
      return;
    }
    const { x, y, z, seat, busy } = dest;
    const valid = !busy && (!commit || command(id, seat ? { type: "sit", seat } : { type: "move", x, z }));
    target.visible = true;
    cursorMark.age.value = -1;
    target.position.set(x, y, z);
    cursorMark.tone.setHex(!valid ? 0xff927e : seat ? 0x70f4bf : 0x9aeaff);
    cursorMark.mode.value = !valid ? -1 : seat ? 1 : 0;
    pulse = commit ? state.seconds : -1;
    canvas.style.cursor = busy ? "not-allowed" : seat ? "pointer" : "crosshair";
    if (commit) events.place(id, busy ? "occupied" : valid ? (seat ? "sit" : "move") : "miss");
    return true;
  }
  return { controls: { command, release }, select: events.select, step, pick, aim, clear };
}
