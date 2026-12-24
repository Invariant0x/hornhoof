import { useCopy } from "#locale";
import { rosterText } from "./labels";
import type { Feature } from "@contract";
import type { CrewReport } from "./watch";
import styles from "./roster.module.css";

type Props = Partial<Feature> & { roster?: readonly CrewReport[]; onPick?: (id: string) => void };

export default function View({ roster = [], onPick }: Props) {
  const t = useCopy(rosterText);
  const active = roster.filter((person) => person.working).length;
  return (
    <section className={styles.roster} aria-label={t.shift}>
      <header>
        <strong>{t.title}</strong>
        <span>
          {t.working} {active} / {roster.length}
        </span>
      </header>
      {!roster.length && <p>{t.empty}</p>}
      {roster.map((person) => (
        <button type="button" key={person.id} disabled={!onPick} onClick={() => onPick?.(person.id)}>
          <strong>
            {person.name}
            {person.level !== undefined ? ` · ${t.levelShort} ${person.level}` : ""}
          </strong>
          <span>{person.room}</span>
          <small data-on-duty={person.working}>{person.action}</small>
        </button>
      ))}
    </section>
  );
}
