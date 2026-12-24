import type { ReactNode } from "react";
import { useLocale } from "#locale";
import { CutFrame } from "./controls";
import s from "./chatTime.module.css";

const known = (at: number | undefined): at is number => at !== undefined && Number.isFinite(at);

/** The foot of a chat bubble: when the line was said, then what else is told of it. A line whose time is not known
    shows none. */
export function MessageFoot({ at, children }: { at?: number; children?: ReactNode }) {
  const { language } = useLocale();
  if (!known(at) && !children) return null;
  const said = known(at) ? new Date(at) : undefined;
  return (
    <span className={s.foot}>
      {said && (
        <time dateTime={said.toISOString()} title={said.toLocaleString(language)}>
          {said.toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" })}
        </time>
      )}
      {children}
    </span>
  );
}

const midnight = (at: number) => new Date(at).setHours(0, 0, 0, 0);

/** By line: its time where it opens a day of the browser's time zone. A line without a time opens none. */
export function dayStarts(lines: readonly { at?: number }[]): (number | undefined)[] {
  let day: number | undefined;
  return lines.map(({ at }) => {
    if (!known(at) || midnight(at) === day) return undefined;
    day = midnight(at);
    return at;
  });
}

/** «Today», «Yesterday», else the date, with its year when that is another one. */
export function dayWords(at: number, now: number, language: string) {
  // A day of a clock change is not 24 hours long.
  const ago = Math.round((midnight(now) - midnight(at)) / 86_400_000);
  const year = new Date(at).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  const words = ago === 0 || ago === 1
    ? new Intl.RelativeTimeFormat(language, { numeric: "auto" }).format(ago ? -1 : 0, "day")
    : new Intl.DateTimeFormat(language, { day: "numeric", month: "long", year }).format(at);
  return words.charAt(0).toLocaleUpperCase(language) + words.slice(1);
}

/** The label between the lines of two days; `at` comes from `dayStarts`. A page left open over midnight turns
    «today» into «yesterday» when it is drawn again. */
export function DayLabel({ at }: { at?: number }) {
  const { language } = useLocale();
  if (!known(at)) return null;
  // Not a `div`: a chat styles its divs as bubbles.
  return (
    <p className={s.day}>
      <CutFrame className={s.label}>{dayWords(at, Date.now(), language)}</CutFrame>
    </p>
  );
}
