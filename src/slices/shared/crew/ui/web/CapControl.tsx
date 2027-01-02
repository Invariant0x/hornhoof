import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Connection, Directory, Member } from "@contract";
import { Select } from "#controls";
import { displayName } from "./catalog";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { capOf, capState, reserveCandidates } from "./cap";
import { capStep, idleHandle, shownCap, type CapEvent } from "./capHandle";
import css from "./cap.module.css";

/** A keyboard or assistive technology step has no release; the value is saved once the steps stop. */
const SETTLE = 500;

export type Threshold = { value: number; handle?: (period?: string) => ReactNode; open?: () => void };

export const capText = (value: number, words: CrewWords) =>
  value < 100 ? words.capUpTo.replace("{n}", String(value)) : words.capNone;

/** The threshold while it is dragged: local until released, saved once, then whatever the data says. */
export function useCapHandle(
  subscription: Connection,
  locked: boolean,
  save: (cap: number) => unknown,
): Required<Omit<Threshold, "open">> {
  const words = useCrewCopy();
  const [, redraw] = useState(0);
  const handle = useRef(idleHandle);
  const timer = useRef<number>(undefined);
  const current = capOf(subscription);
  function apply(event: CapEvent) {
    const step = capStep(handle.current, event);
    handle.current = step.handle;
    redraw((n) => n + 1);
    if (step.timer) window.clearTimeout(timer.current);
    if (step.timer === "start") timer.current = window.setTimeout(() => latest.current("settle"), SETTLE);
    if (step.save === undefined) return;
    const { turn } = step.handle;
    // A refused write leaves the data as it was, and the handle goes back with it.
    void Promise.resolve(save(step.save))
      .catch(() => false)
      .then(() => apply({ type: "answered", turn }));
  }
  // A timer or an unmount must write through the newest data, not the data of the render that started it.
  const latest = useRef((type: "release" | "settle") => apply({ type, current }));
  latest.current = (type) => apply({ type, current });
  useEffect(() => () => latest.current("release"), []);
  const value = shownCap(handle.current, current, locked);
  return {
    value,
    handle: (period) => (
      <input
        type="range"
        className={css.handle}
        min={1}
        max={100}
        step={1}
        value={value}
        disabled={locked}
        aria-label={period ? words.capLabel + " · " + period : words.capLabel}
        aria-valuetext={capText(value, words)}
        onChange={(e) => apply({ type: "change", value: Number(e.target.value) })}
        onPointerDown={() => apply({ type: "press" })}
        onPointerUp={() => latest.current("release")}
        onPointerCancel={() => apply({ type: "cancel", held: false })}
        onKeyDown={(e) => {
          const { pending, held } = handle.current;
          if (e.key !== "Escape" || pending === undefined) return;
          // The choice is dropped, the card around it stays open.
          e.preventDefault();
          e.stopPropagation();
          apply({ type: "cancel", held });
        }}
        onBlur={() => latest.current("release")}
      />
    ),
  };
}

export function CapNote({ data, subscription }: { data: Directory; subscription: Connection }) {
  const words = useCrewCopy();
  const state = capState(data, subscription);
  if (!state) return null;
  const { spent, reserve, waiting } = state;
  const named = (text: string, account: Connection) => text.replace("{name}", displayName(account));
  const text = reserve
    ? named(spent ? words.spentReserve : words.capReserve, reserve)
    : waiting
      ? named(spent ? words.spentUnknown : words.capUnknown, waiting)
      : spent
        ? words.spentPaused
        : words.capPaused;
  return <span className={css.note}>{text}</span>;
}

export function Reserve({
  data,
  subscription,
  locked,
  choose,
}: {
  data: Directory;
  subscription: Connection;
  locked: boolean;
  choose: (id: string) => void;
}) {
  const words = useCrewCopy();
  const chosen = subscription.reserveId ?? "";
  const options = [
    { value: "", label: words.reserveNone },
    ...reserveCandidates(data, subscription).map((c) => ({ value: c.id, label: displayName(c) })),
  ];
  if (!options.some((o) => o.value === chosen)) {
    const stored = data.subscriptions.find((c) => c.id === chosen);
    const label = stored ? displayName(stored) + " · " + words.reserveGone : words.reserveGone;
    options.push({ value: chosen, label });
  }
  return (
    <div className={css.reserve}>
      <h4>{words.reserveTitle}</h4>
      <div>
        {options.length > 1 ? (
          <>
            <Select aria-label={words.reserveTitle} value={chosen} options={options} disabled={locked} onChange={choose} />
            <p>{words.reserveHint}</p>
          </>
        ) : (
          <p>{words.reserveAlone}</p>
        )}
      </div>
    </div>
  );
}

/** F45: said of an agent that sits on a reserve and will return. */
export function ReserveMark({ data, member }: { data: Directory; member: Member }) {
  const words = useCrewCopy();
  if (!member.homeSubscriptionId) return null;
  const home = data.subscriptions.find((s) => s.id === member.homeSubscriptionId);
  return (
    <span className={css.away}>
      {home ? words.onReserve.replace("{name}", displayName(home)) : words.onReserveAlone}
    </span>
  );
}
