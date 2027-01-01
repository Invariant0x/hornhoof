import { createContext, useContext } from "react";
import { useCopy, type Copy } from "#locale";
import s from "./atWork.module.css";

const words: Copy<{ working: string; on: (task: string) => string }> = {
  en: { working: "Working", on: (task) => `Working on: ${task}` },
  ru: { working: "Работает", on: (task) => `В работе: ${task}` },
  "pt-BR": { working: "Trabalhando", on: (task) => `Trabalhando em: ${task}` },
};

/** The agents whose program is in a turn right now. Online, resting or waiting is not work. */
export const AtWork = createContext<ReadonlySet<string>>(new Set());
export const useAtWork = (id: string | undefined) => useContext(AtWork).has(id ?? "");

/** The sign over a face: its rim lit and, at its corner, a beacon with a ring that runs outward. It fills the
 * positioned box it stands in and takes no room. That box sets `--beacon` (the size), `--work-rim` (the width of
 * the rim) and `--work-cut` (its cut corners). */
export function WorkSign() {
  return (
    <span className={s.sign} aria-hidden data-work-sign>
      <i className={s.rim} />
      <i className={s.beacon} />
    </span>
  );
}

/** The same in words, with what they work on; `quiet` where there is no room: for a screen reader alone. */
export function WorkLine({ task, quiet }: { task?: string; quiet?: boolean }) {
  const t = useCopy(words);
  const text = task ? t.on(task) : t.working;
  return <span className={quiet ? s.said : s.line} title={quiet ? undefined : text}>{text}</span>;
}
