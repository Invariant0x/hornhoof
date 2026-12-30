import type { Ref } from "react";
import { RoomGrips, type GripProjection } from "./RoomGrips";
import type { GripInput } from "./shipGestures";
import { CutFrame } from "#controls";
import { tr } from "./labels";
import { RotateCw, Move, Check, X, Plus, Link2, Unlink2 } from "lucide-react";
import { sideName } from "./docking";
import type { Yard } from "./orbit";
import { mountedOnly } from "./standalone";
import { PlacementToolbar } from "./PlacementToolbar";
import s from "./Dock.module.css";
type Props = { yard: Yard; paused: boolean; mounted?: boolean; covered?: string; ready?: boolean };
type Fitting = { walls?: Ref<GripProjection>; grip?: GripInput };

export default function PlacementControls({ yard, paused, mounted, covered, ready, walls, grip }: Props & Fitting) {
  if (covered || !(yard.selection || yard.item)) return null;
  if (mountedOnly || mounted) {
    const locked = paused || !ready, { selection } = yard;
    return <>
      <PlacementToolbar yard={yard} paused={locked} />
      {selection?.fit && grip && (
        <RoomGrips key={selection.current.room.id} ref={walls ?? null} placement={selection.current}
          fit={selection.fit} paused={locked} grip={grip} />
      )}
    </>;
  }
  return <Dock yard={yard} paused={paused} />;
}

function Dock({ yard, paused }: Props) {
  const placement = yard.selection;
  if (!placement) return null;
  const { current: p, locked } = placement;
  const linked = p.additional.length;
  return (
    <div
      className={s.overlay}
      data-linked={linked}
      data-dock
      data-locked={locked}
      data-error={!!p.issue}
      data-gap={p.joint.gap}
    >
      <div className={s.hint}>
        <div>
          <strong>{p.room.name}</strong>
          <span role="status">
            {paused
              ? tr("Пауза")
              : (p.issue ??
                (!locked
                  ? tr("Выберите шлюз на корабле")
                  : linked
                    ? (linked === 1 ? tr("Два входа") : tr("Входов ") + (linked + 1)) +
                      tr(" · нажмите на цепочку, чтобы разъединить")
                    : p.offers.length
                      ? tr("Нажмите на цепочку для второго входа")
                      : tr("Потяните на 0–5 м. Нажмите на контур, чтобы строить.")))}
          </span>
        </div>
        <CutFrame
          as="button"
          type="button"
          className={s.cancel}
          aria-label={tr("Отменить примерку")}
          title={tr("Отменить примерку")}
          onClick={placement.cancel}
        >
          <X />
        </CutFrame>
      </div>
      {!locked &&
        placement.choices.map(({ out, link }) => {
          const name = yard.plan.rooms.find((r) => r.id === link.a)?.name;
          return (
            <button
              className={s.port}
              key={out.key}
              type="button"
              data-port={out.key}
              aria-label={tr("Шлюз · ") + name + " · " + sideName(out.direction)}
              title={name + " · " + sideName(out.direction)}
              onClick={() => placement.latch(out.key)}
            >
              <Plus />
            </button>
          );
        })}
      {locked &&
        p.offers.map((l) => {
          const active = p.additional.some((t) => t.outlet === l.outlet);
          const peer = yard.plan.rooms.find((r) => r.id === l.a)!.name;
          const label = (active ? tr("Отключить проход") : tr("Соединить")) + " · " + peer;
          return (
            <button
              className={s.port}
              key={l.outlet}
              data-coupler={l.outlet}
              aria-pressed={active}
              aria-label={label}
              title={label}
              type="button"
              onClick={() => placement.togglePassage(l.outlet)}
            >
              {active ? <Link2 /> : <Unlink2 />}
            </button>
          );
        })}
      <div className={s.actions} data-actions>
        {locked && (
          <>
            <button
              className={s.rotate}
              type="button"
              aria-label={tr("Повернуть отсек")}
              title={tr("Повернуть отсек")}
              onClick={placement.rotate}
            >
              <RotateCw />
            </button>
            <button
              className={s.move}
              type="button"
              data-distance
              aria-label={tr("Длина перехода")}
              title={tr("Потяните вдоль стыка. Стрелки — шаг 1 м")}
              onKeyDown={(e) => {
                if (/Arrow(Right|Up)/.test(e.key)) {
                  e.preventDefault();
                  placement.offset(Math.floor(p.joint.gap + 0.5) + 1);
                }
                if (/Arrow(Left|Down)/.test(e.key)) {
                  e.preventDefault();
                  placement.offset(Math.round(p.joint.gap) - 1);
                }
              }}
            >
              <Move />
              <span>
                {p.joint.gap === 0
                  ? tr("Вплотную")
                  : p.joint.gap.toLocaleString("ru-RU", { maximumFractionDigits: 2 }) + tr(" м")}
              </span>
            </button>
            <button
              type="button"
              className={s.commit}
              title={tr("Построить")}
              disabled={!!p.issue || paused}
              aria-label={tr("Построить ") + p.room.name}
              onClick={placement.confirm}
            >
              <Check />
            </button>
          </>
        )}
      </div>
    </div>
  );
}
