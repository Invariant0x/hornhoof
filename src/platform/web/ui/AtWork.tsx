import { createContext, useContext } from "react";
import { useCopy, type Copy } from "#locale";
import s from "./atWork.module.css";

const words: Copy<{ working: string; on: (task: string) => string; letter: (from: string, text: string) => string }> = {
  en: { working: "Working", on: (task) => `Working on: ${task}`, letter: (from, text) => `For ${from}: ${text}` },
  ru: { working: "Работает", on: (task) => `В работе: ${task}`, letter: (from, text) => `Для ${from}: ${text}` },
  "pt-BR": { working: "Trabalhando", on: (task) => `Trabalhando em: ${task}`, letter: (from, text) => `Para ${from}: ${text}` },
};

/** The letter a turn is about: who wrote it, unless the ship did, and its first words. */
export type Doing = Readonly<{ from?: string | null; text: string; moment?: boolean }>;

const freeMoment: Copy<string> = { en: "A free moment", ru: "Свободная минута", "pt-BR": "Um momento livre" };

/** The agents whose program is in a turn right now, each with its letter where that is known to this person.
 *  Online, resting or waiting is not work. */
export const AtWork = createContext<ReadonlyMap<string, Doing | undefined>>(new Map());
export const useAtWork = (id: string | undefined) => useContext(AtWork).has(id ?? "");

/** The sign over a face: its rim lit and, at its corner, a beacon with a ring that runs outward. It fills the
 * positioned box it stands in and takes no room. That box sets `--beacon` (the size), `--work-rim` (the width of
 * the rim), `--work-cut` (its cut corners) and `--work-frame: none` for the beacon alone. */
export function WorkSign() {
  return (
    <span className={s.sign} aria-hidden data-work-sign>
      <i className={s.rim} />
      <i className={s.beacon} />
    </span>
  );
}

/** The same in words, with what they work on: the task of the board, else the letter of `of`; `quiet` where there is
 *  no room: for a screen reader alone. */
export function WorkLine({ of, task, quiet }: { of?: string; task?: string; quiet?: boolean }) {
  const t = useCopy(words);
  const moment = useCopy(freeMoment);
  const letter = useContext(AtWork).get(of ?? "");
  const said = letter && (letter.moment ? moment : letter.from ? t.letter(letter.from, letter.text) : letter.text);
  const text = task ? t.on(task) : said || t.working;
  return <span className={quiet ? s.said : s.line} title={quiet ? undefined : text}>{text}</span>;
}
