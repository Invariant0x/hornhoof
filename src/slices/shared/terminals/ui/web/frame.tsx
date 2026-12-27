import type { ReactNode } from "react";
import { Eye, RefreshCw, SquareTerminal } from "lucide-react";
import { Back, Button } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import type { Phase } from "./session";
import styles from "./terminal.module.css";

type FrameProps = {
  name: string;
  state: Phase;
  /** The state in the reader's language (the badge). */
  stateName: string;
  /** Keys go to the console: the bar stays quiet (no badge), the screen is the signal. */
  typing?: boolean;
  /** The server said `write:false`: only then the console is called "view only". */
  readOnly?: boolean;
  details?: ReactNode;
  onBack?: () => void;
  onRefresh?: () => void;
  /** A button of the console's own, before the reload. */
  action?: ReactNode;
  returnTo?: "chat" | "profile";
  children: ReactNode;
};
type BarProps = Omit<FrameProps, "children">;

/** The console's own bar: the way back, who and what is on screen, view or typing, state and refresh. */
function Bar({ name, state, stateName, typing = false, readOnly = false, details, onBack, onRefresh, action, returnTo = "chat" }: BarProps) {
  const w = useCopy(copy);
  const backLabel = returnTo === "profile" ? w.backProfile : w.back;
  return (
    <header className={styles.bar}>
      {onBack && (
        <Back label={backLabel} title={backLabel} onClick={onBack} />
      )}
      <div className={styles.title}>
        <SquareTerminal aria-hidden />
        <span title={name}>{name || w.title}</span>
        {details}
      </div>
      {readOnly && !typing && (
        <span className={styles.readonly} title={w.viewNote}>
          <Eye aria-hidden />
          <span>{w.readOnly}</span>
        </span>
      )}
      <span className={styles.badge} role="status" data-state={state}>
        {stateName}
      </span>
      {action}
      {onRefresh && (
        <Button onClick={onRefresh} aria-label={w.refresh} title={w.refresh}>
          <RefreshCw aria-hidden />
        </Button>
      )}
    </header>
  );
}

/**
 * Under the host's common header: the page keeps its header, the console takes the content area.
 * Esc stays with the console (vim, less, CLI menus); the way back is the bar's button.
 */
export function Frame({ children, ...bar }: FrameProps) {
  const w = useCopy(copy);
  return (
    <section className={styles.page} data-placement="page" aria-label={w.title + " · " + bar.name}>
      <Bar {...bar} />
      {children}
    </section>
  );
}
