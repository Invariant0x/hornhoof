import { Badge, Button } from "#controls";
import type { OwnTimer } from "./client";
import styles from "./schedules.module.css";

export type OwnWords = {
  ownBadge: string;
  onEvent: string;
  onceOwn: string;
  everySeconds: (s: number) => string;
  everyMinutes: (m: number) => string;
  dailyAt: (at: string, tz: string) => string;
  onceAt: (at: string, tz: string) => string;
  nextDue: string;
  deletePlan: string;
};

function howOften({ schedule, dueAt }: OwnTimer, t: OwnWords): string {
  if (!schedule) return dueAt ? t.onceOwn : t.onEvent;
  const { kind, local_time = "", timezone = "", every_seconds = 0 } = schedule;
  if (kind !== "interval") return (kind === "once" ? t.onceAt : t.dailyAt)(local_time, timezone);
  return every_seconds % 60 ? t.everySeconds(every_seconds) : t.everyMinutes(every_seconds / 60);
}

/** One timer the agent set itself: how often, what it says, when next. The captain drops it. */
export function OwnPlan({ item, t, format, busy, onDelete }: {
  item: OwnTimer;
  t: OwnWords;
  format: (ms: number) => string;
  busy: boolean;
  onDelete: () => void;
}) {
  return (
    <li className={styles.plan}>
      <div className={styles.planTop}>
        <div className={styles.badges}>
          <span className={styles.scheduleLabel}>{howOften(item, t)}</span>
          <Badge>{t.ownBadge}</Badge>
        </div>
        <div className={styles.actions}>
          <Button variant="danger" disabled={busy} onClick={onDelete}>
            {t.deletePlan}
          </Button>
        </div>
      </div>
      <p className={styles.orderText}>{item.text}</p>
      {item.dueAt && (
        <div className={styles.meta}>
          <span>
            {t.nextDue}: {format(item.dueAt * 1000)}
          </span>
        </div>
      )}
    </li>
  );
}
