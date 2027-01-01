import type { ReactNode } from "react";
import { BrandMark } from "#controls";
import { tr } from "./labels";
import panel from "../assets/bridge/panel.svg";
import { Fold, type Mode } from "./Dialog";
import styles from "./Bridge.module.css";

/** Nobody is aboard to talk to: the place of the chat says what brings somebody here. */
export function EmptySeat({
  mode,
  change,
  title,
  note,
  children,
}: {
  mode: Mode;
  change: (mode: Mode) => void;
  title: string;
  note?: string;
  children: ReactNode;
}) {
  return (
    <aside className={styles.dialog} aria-label={title} data-mode={mode === "hidden" ? mode : "note"} inert={mode === "hidden"}>
      <img className={styles.panel} alt="" src={panel} />
      <div className={styles.portrait} data-empty>
        <BrandMark />
      </div>
      <div className={styles.message}>
        <div className={styles.officer}>
          <i data-away /> <b>{title.toUpperCase()}</b>
          {note && <span>{note}</span>}
        </div>
        {children}
      </div>
      <Fold label={tr("Скрыть сообщение")} onClick={() => change("hidden")} />
    </aside>
  );
}
