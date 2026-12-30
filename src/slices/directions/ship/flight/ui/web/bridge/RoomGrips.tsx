import { useImperativeHandle, useState, type KeyboardEvent, type PointerEvent, type Ref } from "react";
import { DoorClosed, DoorOpen, Link2, MoveHorizontal, Unlink2 } from "lucide-react";
import { currentLanguage } from "#locale";
import { sideName, type Placement } from "./docking";
import { localWall, replacement, type FitChange } from "./fitDock";
import { tr } from "./labels";
import { normals, precise } from "./footprint";
import type { Point } from "./plan";
import type { GripInput } from "./shipGestures";
import s from "./RoomGrips.module.css";

export type GripProjection = { set: (points: readonly Point[]) => void };
type Controls = {
  placement: Placement;
  paused: boolean;
  fit: (change: FitChange) => void;
  grip: GripInput;
};

// Four points always come from the current camera in CSS pixels. Only this
// layer follows the camera, so a drag never replaces the canvas or its workers.
export function RoomGrips({ ref, ...controls }: Controls & { ref: Ref<GripProjection> }) {
  const [points, set] = useState<readonly Point[]>([]);
  const [notice, explain] = useState<Placement>();
  const { placement, fit } = controls;
  useImperativeHandle(ref, () => ({ set }), []);
  const toggle = (edge: number) => {
    if (localWall(placement, edge) === placement.entry.direction && !replacement(placement)) explain(placement);
    else fit({ toggleHatch: edge });
  };
  return (
    <div className={s.layer} data-room-grips onBlur={() => explain(undefined)}>
      {points.map((point, edge) =>
        <Grip {...controls} key={edge} edge={edge} point={point} opposite={points[(edge+2)%4]!} toggle={toggle} />
      )}
      {notice === placement && <span className={s.notice} role="status">{tr("Нужен хотя бы один основной вход.")}</span>}
    </div>
  );
}

type Wall = Controls & { edge: number; point: Point; opposite: Point; toggle: (edge: number) => void };

function nudge(e: KeyboardEvent, edge: number, p: Placement, fit: Controls["fit"]) {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const sign = Number(["ArrowRight", "ArrowUp"].includes(e.key)) - Number(["ArrowLeft", "ArrowDown"].includes(e.key));
  if (!sign) return;
  e.preventDefault();
  const delta = sign * (e.shiftKey ? 1 : .1);
  if (localWall(p, edge) === p.entry.direction) {
    fit({ gap: Math.max(0, Math.min(5, precise(p.joint.gap + delta))) });
    return;
  }
  const [nx, ny] = normals[edge]!;
  const shift = p.joint.station === undefined && edge !== p.out.direction ? delta / 2 : delta;
  const x = p.room.x + nx * (p.room.w / 2 + shift);
  const y = p.room.y + ny * (p.room.d / 2 + shift);
  fit({ point: [x, y], edge });
}

function hatchState(placement: Placement, edge: number) {
  const wall = localWall(placement, edge);
  if (wall === placement.entry.direction) {
    const label = replacement(placement) ? tr("Нажмите, чтобы убрать вход. Потяните, чтобы изменить длину перехода.")
      : tr("Вход закреплён. Потяните, чтобы изменить длину перехода.");
    return { kind: "linked", Icon: Link2, label };
  }
  const inlet = placement.room.id + "." + wall;
  if (placement.additional.some((l) => l.inlet === inlet))
    return { kind: "connected", Icon: Link2, label: tr("Отключить проход") };
  const closed = placement.joint.closed?.includes(wall);
  if (placement.offers.some((l) => l.inlet === inlet))
    return { kind: closed ? "closed" : "available", Icon: Unlink2, label: tr("Соединить") };
  return closed ? { kind: "closed", Icon: DoorClosed, label: tr("Вернуть шлюз") }
    : { kind: "open", Icon: DoorOpen, label: tr("Убрать шлюз") };
}

function Grip({ placement, paused, fit, grip, point, opposite, edge, toggle }: Wall) {
  const { kind, Icon, label: action } = hatchState(placement, edge);
  const linked = kind === "linked";
  const label = linked ? action : action + " · " + sideName(edge);
  const metres = linked ? placement.joint.gap : edge % 2 ? placement.room.d : placement.room.w;
  const distance = metres.toLocaleString(currentLanguage(), { maximumFractionDigits: 2 }) + tr(" м");
  // Keep the door visible and adjacent touch targets separate on small previews.
  const dx = point[0] - opposite[0], dy = point[1] - opposite[1];
  const angle = Math.atan2(dy, dx), offset = Math.max(17, 42 - Math.hypot(dx, dy) / 2);

  function handle(e: PointerEvent<HTMLButtonElement>) {
    if (e.type === "pointerdown") {
      if (e.button || paused) return;
      e.currentTarget.setPointerCapture(e.pointerId);
    }
    const tap = grip(e.nativeEvent, edge, point);
    if (tap && !paused) {
      e.currentTarget.focus({ preventScroll: true });
      toggle(edge);
    }
  }
  return (
    <button type="button" className={s.grip} disabled={paused} data-edge={edge}
      data-hatch={kind} aria-label={label}
      {...linked && !replacement(placement) && { role: "slider", "aria-valuemin": 0, "aria-valuemax": 5,
        "aria-valuenow": metres, "aria-valuetext": distance }}
      onKeyDown={(e) => nudge(e, edge, placement, fit)}
      title={linked ? label : label + " · " + tr("Потяните за стену")}
      style={{ left: point[0] + Math.cos(angle)*offset, top: point[1] + Math.sin(angle)*offset }}
      onPointerDown={handle} onPointerMove={handle} onPointerUp={handle}
      onPointerCancel={handle} onLostPointerCapture={handle}
      onClick={(e) => { if (!e.detail) toggle(edge); }}>
      <span className={s.axis} style={{ transform: "rotate("+angle+"rad)" }} aria-hidden>
        <span style={{ width: offset }} /><MoveHorizontal />
      </span>
      <Icon aria-hidden className={s.symbol} />
      <span className={s.measure}>{distance}</span>
    </button>
  );
}
