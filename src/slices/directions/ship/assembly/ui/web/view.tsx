import type { Feature } from "@contract";
import { clamp, stage } from "./phase";
import styles from "./stage.module.css";

type Props = Partial<Feature> & { progress?: number | null; paused?: boolean };

export default function View({ progress, paused }: Props) {
  const t = progress == null || !Number.isFinite(progress) ? null : clamp(progress);
  return (
    <section className={styles.strip} aria-label="Orbital assembly">
      <span role="status">
        {t === null ? "Docking point" : (paused && t < 1 ? "Paused · " : "") + stage(t)}
      </span>
      {t !== null && (
        <>
          <span className={styles.value}>{Math.floor(t * 100)}%</span>
          <progress aria-label="Compartment readiness" max={1} value={t} />
        </>
      )}
    </section>
  );
}
