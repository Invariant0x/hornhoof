import { useEffect, useState, type ReactNode } from "react";
import { pollVisible } from "#api";
import { useCopy, useLocale } from "#locale";
import { fetchDisplay, type Display, type Row } from "./client";
import { copy } from "./copy";
import s from "./display.module.css";

const EVERY_MS = 15_000;

/** The module the display shows; `null`: none is on; `undefined`: not answered yet. */
function useDisplay(live: boolean) {
  const [display, setDisplay] = useState<Display | null>();
  useEffect(() => {
    if (!live) return;
    return pollVisible(EVERY_MS, async (signal) => {
      try {
        const next = (await fetchDisplay(signal)).display;
        if (!signal.aborted) setDisplay(next);
      } catch {
        // What is shown stays, as old.
        if (!signal.aborted) setDisplay((last) => (last ? { ...last, stale: true } : null));
      }
    });
  }, [live]);
  return live ? display : null;
}

function changeText(change: number, language: string) {
  const percent = new Intl.NumberFormat(language, { maximumFractionDigits: 2, signDisplay: "exceptZero" }).format(change);
  return `${change > 0 ? "▲" : change < 0 ? "▼" : ""}${percent}%`;
}

const trend = (change?: number) => (change === undefined || change === 0 ? undefined : change > 0 ? "up" : "down");

/** The series as a line in a box that is stretched to its place. */
function Line({ points }: { points: number[] }) {
  const low = Math.min(...points);
  const span = Math.max(...points) - low || 1;
  const step = 100 / Math.max(points.length - 1, 1);
  const at = points.map((p, i) => `${(i * step).toFixed(2)},${(28 - ((p - low) / span) * 26).toFixed(2)}`);
  return (
    <svg className={s.line} viewBox="0 0 100 30" preserveAspectRatio="none" aria-hidden="true">
      <polyline points={at.join(" ")} fill="none" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function Cell({ row, lead, old, language }: { row: Row; lead?: boolean; old?: ReactNode; language: string }) {
  const change = row.change === undefined ? undefined : changeText(row.change, language);
  const label = <small>{row.label}</small>;
  const value = <b>{row.value}</b>;
  const delta = change && <i>{change}</i>;
  const shared = {
    "data-trend": trend(row.change),
    title: [row.label, row.value, change].filter(Boolean).join(" · "),
  };
  if (!lead)
    return (
      <span className={s.cell} {...shared}>
        {label}
        {value}
        {delta}
      </span>
    );
  return (
    <span className={s.lead} data-lead="true" {...shared}>
      <span className={s.head}>
        {label}
        {old}
        {delta}
      </span>
      <span className={s.body}>
        {value}
        {row.points && row.points.length > 1 && <Line points={row.points} />}
      </span>
    </span>
  );
}

/** The module's result in the display's place; without one, what is there anyway. */
export function Screen({ display, onOpen, children }: { display: Display | null; onOpen?: () => void; children?: ReactNode }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  if (!display) return <>{children}</>;
  const lead = display.rows.find((row) => row.points && row.points.length > 1) ?? display.rows[0];
  const rest = display.rows.filter((row) => row !== lead);
  const time = new Date(display.checkedAt).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" });
  const old = display.stale && (
    <em className={s.old} title={t.old}>
      {time}
    </em>
  );
  const all = [display.summary, ...display.rows.map((row) => `${row.label} ${row.value}`)].filter(Boolean).join("\n");
  return (
    <button
      type="button"
      className={s.screen}
      data-stale={display.stale}
      data-alone={rest.length === 0}
      title={all}
      aria-label={[all, display.stale ? `${t.old} ${time}` : "", t.open].filter(Boolean).join(" · ")}
      onClick={onOpen}
    >
      {lead ? (
        <Cell row={lead} lead old={old} language={language} />
      ) : (
        <span className={s.text}>
          {display.summary}
          {old}
        </span>
      )}
      {rest.length > 0 && (
        <span className={s.rest}>
          {rest.map((row, i) => (
            <Cell key={i} row={row} language={language} />
          ))}
        </span>
      )}
    </button>
  );
}

/** The bridge display: the module that is on instead of `children`, asked about while the page is seen. */
export default function ModuleDisplay({ live, onOpen, children }: { live: boolean; onOpen?: () => void; children: ReactNode }) {
  const display = useDisplay(live);
  if (display === undefined) return null;
  return (
    <Screen display={display} onOpen={onOpen}>
      {children}
    </Screen>
  );
}
