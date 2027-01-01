import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, Link2, RotateCw, Unlink2 } from "lucide-react";
import { Button, CloseButton, CutFrame } from "#controls";
import { currentLanguage, formatNumber } from "#locale";
import rules from "../../../../shipyard/contract/keel.json";
import { precise } from "./footprint";
import { sideName } from "./docking";
import { fixedHatches } from "./keel";
import { endLabel, firstStation, isPassage, lastStation, passageName, passageWalls, wallLabel } from "./passages";
import { tr } from "./labels";
import type { Yard } from "./orbit";
import s from "./PlacementToolbar.module.css";

type Draft = {
  title: string;
  hint: string;
  action: string;
  paused: boolean;
  issue?: string;
  rotate: () => void;
  confirm: () => void;
  cancel: () => void;
  children?: ReactNode;
};

function Toolbar({ title, hint, action, issue, paused, rotate, confirm, cancel, children }: Draft) {
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    panel.current?.focus({ preventScroll: true });
  }, []);
  return (
    <CutFrame as="section" className={s.panel} ref={panel} tabIndex={-1}
      data-fit-dock data-dock data-error={!!issue} aria-label={title}>
      <form onSubmit={(event) => {
        event.preventDefault();
        if (!issue && !paused) confirm();
      }}>
        <div className={s.header}>
          <div className={s.title}>
            <strong>{title}</strong>
            <span role="status">{paused ? tr("Пауза") : issue ?? hint}</span>
          </div>
          <div className={s.actions}>
            <Button disabled={paused} aria-label={tr("Повернуть")} title={tr("Повернуть")} onClick={rotate}>
              <RotateCw aria-hidden />
            </Button>
            <Button variant="primary" type="submit" disabled={paused || !!issue}>
              <Check aria-hidden />{action}
            </Button>
            <CloseButton label={tr("Отменить примерку")} onClick={cancel} />
          </div>
        </div>
        {children}
      </form>
    </CutFrame>
  );
}

type Scale = {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  update: (metres: number) => void;
};

// The slider supports touch and arrow keys. The number field also allows a
// narrow fit or a large hall to be entered exactly without dragging.
function Metres({ label, value, min, max, step, update }: Scale) {
  const [typing, setTyping] = useState<string>();
  return (
    <div className={s.scale}>
      <label>
        <span>{label}</span>
        <input type="number" required min={min} max={max} step="any" value={typing ?? value} inputMode="decimal"
          onFocus={(e) => e.currentTarget.select()}
          onBlur={(e) => { if (e.currentTarget.validity.valid) setTyping(undefined); }}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            if (e.currentTarget.reportValidity()) e.currentTarget.blur();
          }}
          onChange={({ currentTarget: input }) => {
            setTyping(input.value);
            if (input.validity.valid && Number.isFinite(input.valueAsNumber)) update(input.valueAsNumber);
          }} />
        {tr(" м")}
      </label>
      <input type="range" aria-label={label} min={min} max={max} step={step} value={value}
        aria-valuetext={formatNumber(value, currentLanguage()) + tr(" м")}
        onChange={(e) => {
          setTyping(undefined);
          update(e.currentTarget.valueAsNumber);
        }} />
    </div>
  );
}

type Selection = NonNullable<Yard["selection"]>;
function Entrances({ selection, plan }: { selection: Selection; plan: Yard["plan"] }) {
  const { current: p, fit, togglePassage } = selection;
  if (!p.offers.length) return null;
  return (
    <div className={s.entrances}>
      {p.offers.map((link) => {
        const active = p.additional.some((l) => l.outlet === link.outlet);
        const name = passageName(link.a) ?? plan.rooms.find((r) => r.id === link.a)?.name;
        const label = (active ? tr("Отключить проход") : tr("Соединить")) + " · " + name;
        const Icon = active ? Link2 : Unlink2;
        const edge = (Number(link.inlet.split(".")[1]) + p.room.turn!) % 4;
        return (
          <Button key={link.outlet} aria-pressed={active} title={label} aria-label={label}
            onClick={() => fit ? fit({ toggleHatch: edge }) : togglePassage(link.outlet)}>
            <Icon aria-hidden />{name}
          </Button>
        );
      })}
    </div>
  );
}

function RoomControls({ selection, plan, paused }: { selection: Selection; plan: Yard["plan"]; paused: boolean }) {
  const { current: p, fit, choices, latch, offset } = selection;
  const { station, parent, gap, w, d } = p.joint;
  const hatches = fit ? fixedHatches(plan) : choices.map((c) => c.out);
  const name = (id: number) => plan.rooms.find((r) => r.id === id)?.name;
  return (
    <fieldset disabled={paused} className={s.controls}>
      <label className={s.hatch}>
        {tr("Стыковка")}
        <select value={parent} onChange={(e) => fit ? fit({ parent: e.target.value }) : latch(e.target.value)}>
          {fit && passageWalls.map((wall) => (
            <option key={wall.key} value={wall.key}>{wallLabel(wall)}</option>
          ))}
          {hatches.map((h) => <option key={h.key} value={h.key}>
            {isPassage(h.id) ? endLabel(h) : name(h.id) + " · " + sideName(h.direction)}
          </option>)}
        </select>
      </label>
      {fit && station !== undefined && (
        <Metres label={tr("От кабины")} min={firstStation} max={lastStation} step={0.01}
          value={station} update={(v) => fit({ station: v })} />
      )}
      <Metres label={tr("Переход")} min={0} max={5} step={fit ? 0.05 : 1} value={gap}
        update={(v) => fit ? fit({ gap: precise(v) }) : offset(v)} />
      {fit && <>
        <Metres label={tr("Ширина")} min={rules.minSide} max={rules.maxSide} step={0.1}
          value={w!} update={(w) => fit({ w })} />
        <Metres label={tr("Глубина")} min={rules.minSide} max={rules.maxSide} step={0.1}
          value={d!} update={(d) => fit({ d })} />
      </>}
      <Entrances selection={selection} plan={plan} />
    </fieldset>
  );
}

export function PlacementToolbar({ yard, paused }: { yard: Yard; paused: boolean }) {
  const { selection, item, plan } = yard;
  useEffect(() => {
    if (!item || paused) return;
    const nudge = (event: KeyboardEvent) => {
      if (event.altKey || event.metaKey || event.ctrlKey || event.defaultPrevented) return;
      if (!(event.target instanceof Element) || !event.target.closest("[data-fit-dock], canvas[data-engine=ship]")) return;
      const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
      const dy = Number(event.key === "ArrowUp") - Number(event.key === "ArrowDown");
      if (!dx && !dy) return;
      event.stopPropagation();
      event.preventDefault();
      item.move([precise(item.current.x + dx / 10), precise(item.current.y + dy / 10)]);
    };
    window.addEventListener("keydown", nudge, true);
    return () => window.removeEventListener("keydown", nudge, true);
  }, [item, paused]);
  if (item) {
    const room = plan.rooms.find((r) => r.id === item.current.room);
    return <Toolbar title={room ? item.name + " · " + room.name : item.name} action={tr("Разместить")}
      issue={item.issue} hint={tr("Укажите место в отсеке или используйте стрелки")}
      rotate={item.rotate} cancel={item.cancel} confirm={item.confirm} paused={paused} />;
  }
  if (!selection) return null;
  const { current, fit, materials } = selection;
  const short = materials && materials.available < materials.required;
  const price = materials ? " · " + materials.required : "";
  const shortage = short ? tr("Недостаточно материалов") + " · " + materials.available + " / " + materials.required : undefined;
  const hint = current.offers.length
    ? tr("Входов ") + (1 + current.additional.length) + " · " + tr("Нажмите на цепочку, чтобы соединить или закрыть проход.")
    : tr("Тяните отсек, стену или переход. Нажмите на шлюз, чтобы убрать или вернуть его.");
  return (
    <Toolbar title={current.room.name} action={tr("Построить") + price} paused={paused}
      issue={current.issue ?? shortage} hint={fit ? hint : tr("Выберите шлюз на корабле")}
      rotate={fit ? () => fit({ rotate: true }) : selection.rotate}
      cancel={selection.cancel} confirm={selection.confirm}>
      <RoomControls selection={selection} plan={plan} paused={paused} />
    </Toolbar>
  );
}
