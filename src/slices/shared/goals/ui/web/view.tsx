import type { CSSProperties } from "react";
import type { Feature } from "@contract";
import { useCopy, useLocale } from "#locale";
import { copy } from "./labels";
import styles from "./goals.module.css";

function Signal() {
  return (
    <svg className={styles.signal} aria-hidden="true" fill="none" viewBox="0 0 28 28">
      <path
        d="M3 9V5l2-2h4m10 0h4l2 2v4m0 10v4l-2 2h-4M9 25H5l-2-2v-4"
        stroke="currentColor"
        strokeWidth="1.4"
      />
      <circle cx="14" cy="14" r="6.3" stroke="currentColor" opacity=".52" />
      <circle cx="14" cy="14" r="2.1" fill="currentColor" />
    </svg>
  );
}

type GoalProps = {
  /** The confirmed goal; empty before there is one. */
  title: string;
  onDiscuss?: () => void;
  onOverview?: () => void;
  paused?: boolean;
};

export default function Goals({ title: said, onDiscuss, onOverview, paused }: GoalProps & Partial<Feature>) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const title = said.trim();
  const content = title ? (
    <span className={styles.compact}>
      <Signal />
      <strong title={title}>{title}</strong>
    </span>
  ) : (
    <span key={language} className={styles.wait} aria-hidden="true">
      <Signal />
      <span className={styles.track} style={{ "--letters": [...t.waiting].length } as CSSProperties}>
        <span className={styles.text}>
          {[...t.waiting].map((letter, i) => (
            <span key={i}>{letter}</span>
          ))}
        </span>
      </span>
    </span>
  );
  const activate = onOverview ?? onDiscuss;
  const action = onOverview ? t.openOverview : t.discuss;
  const accessible = title || t.waiting;
  return (
    <div className={styles.instrument} data-paused={!!paused}>
      {activate ? (
        <button
          type="button"
          className={styles.display}
          aria-label={accessible + " · " + action}
          title={action}
          onClick={activate}
        >
          {content}
        </button>
      ) : (
        <span className={styles.display} aria-label={accessible} role="status">
          {content}
        </span>
      )}
    </div>
  );
}
