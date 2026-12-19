import type { Feature } from "@contract";
import { clamp, stage } from "./phase";
import styles from "./stage.module.css";

type Props = Partial<Feature> & { progress?: number | null; paused?: boolean };

export default function View({ progress, paused }: Props) {
  const t = progress == null || !Number.isFinite(progress) ? null : clamp(progress);
  return (
    <section className={styles.strip} aria-label="Сборка на орбите">
      <span role="status">
        {t === null ? "Место стыковки" : (paused && t < 1 ? "Пауза · " : "") + stage(t)}
      </span>
      {t !== null && (
        <>
          <span className={styles.value}>{Math.floor(t * 100)}%</span>
          <progress aria-label="Готовность отсека" max={1} value={t} />
        </>
      )}
    </section>
  );
}
