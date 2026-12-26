import { useLocale } from "#locale";
import s from "./logList.module.css";

export type LogLine = { who: string; what: string; at: number };

/** A record of who did what, and when; `at` is seconds since 1970. */
export function LogList({ lines }: { lines: LogLine[] }) {
  const { language } = useLocale();
  return (
    <ul className={s.log}>
      {lines.map((line, i) => (
        <li key={i}>
          <strong>{line.who}</strong>
          <span>{line.what}</span>
          <small>{new Date(line.at * 1000).toLocaleString(language)}</small>
        </li>
      ))}
    </ul>
  );
}
