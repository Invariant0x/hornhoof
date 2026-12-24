import { X } from "lucide-react";
import { useCrewCopy } from "./crewCopy";
import styles from "./crew.module.css";

type Props = { shown: boolean; refused?: boolean; notice: string; dismiss: () => void };

/** What the screen says of the last action. One element both ways, so the screen reader is told
 * either way: seen beside an open card and on the computers tab, where a drag is answered by nothing
 * else (F98), and only read out above the other lists. */
export function ActionLine({ shown, refused, notice, dismiss }: Props) {
  const words = useCrewCopy();
  const seen = shown && notice;
  return (
    <div role="status" className={seen ? styles.feedback : styles.announcement} data-refused={refused}>
      {notice}
      {seen && (
        <button type="button" title={words.hide} aria-label={words.dismiss} onClick={dismiss}>
          <X />
        </button>
      )}
    </div>
  );
}
