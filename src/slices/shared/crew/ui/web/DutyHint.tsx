import { Button } from "#controls";
import { useLocale } from "#locale";
import { useCrewCopy } from "./crewCopy";
import type { Duty } from "./duties";
import styles from "./crew.module.css";

/** F95: one quiet recommendation while a duty is vacant; the captain hires or says it is not needed. */
export function DutyHint({ duty, onHire, onDecline }: { duty: Duty; onHire: () => void; onDecline: () => void }) {
  const words = useCrewCopy();
  const { language } = useLocale();
  return (
    <aside className={styles.duty} aria-label={duty.title[language]}>
      <p>
        <strong>{duty.title[language]}</strong>
        <span>
          {words.dutyVacant}. {duty.note[language]}
        </span>
      </p>
      <Button className={styles.button} onClick={onHire}>
        {words.hireDuty}
      </Button>
      <Button variant="ghost" className={styles.button} onClick={onDecline}>
        {words.skipDuty}
      </Button>
    </aside>
  );
}
