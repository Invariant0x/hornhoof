import { useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowLeft, Eye, RefreshCw, SquareTerminal } from "lucide-react";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import type { Phase } from "./session";
import styles from "./terminal.module.css";

/**
 * "page": a region in the host's content area, under its common header (the host gives it the height).
 * "screen" (default): a full-screen dialog over the whole app.
 */
export type Placement = "screen" | "page";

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
  placement?: Placement;
  children: ReactNode;
};
type BarProps = Omit<FrameProps, "children" | "placement">;

/** The console's own bar: the way back, who and what is on screen, view or typing, state and refresh. */
function Bar({ name, state, stateName, typing = false, readOnly = false, details, onBack, onRefresh, action, returnTo = "chat" }: BarProps) {
  const w = useCopy(copy);
  const backLabel = returnTo === "profile" ? w.backProfile : w.back;
  return (
    <header className={styles.bar}>
      {onBack && (
        <Button onClick={onBack} aria-label={backLabel} title={backLabel}>
          <ArrowLeft aria-hidden />
          <span>{backLabel}</span>
        </Button>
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

export function Frame({ placement = "screen", ...props }: FrameProps) {
  return placement === "page" ? <Page {...props} /> : <Screen {...props} />;
}

/**
 * Under the host's common header: the page keeps its header, the console takes the content area.
 * Esc stays with the console (vim, less, CLI menus); the way back is the bar's button.
 */
function Page({ children, ...bar }: Omit<FrameProps, "placement">) {
  const w = useCopy(copy);
  return (
    <section className={styles.page} data-placement="page" aria-label={w.title + " · " + bar.name}>
      <Bar {...bar} />
      {children}
    </section>
  );
}

/** Over the whole app: a modal dialog sized to the visual viewport; Esc is its way back. */
function Screen({ children, ...bar }: Omit<FrameProps, "placement">) {
  const w = useCopy(copy);
  const { name, onBack } = bar;
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    // On mobile the virtual keyboard or browser bars can cover part of a 100dvh dialog;
    // turning the phone changes the visual viewport too.
    const viewport = window.visualViewport;
    function resize() {
      if (!viewport || viewport.scale !== 1) return;
      dialog.style.height = viewport.height + "px";
      dialog.style.top = viewport.offsetTop + "px";
    }
    resize();
    viewport?.addEventListener("resize", resize);
    viewport?.addEventListener("scroll", resize);
    window.addEventListener("orientationchange", resize);
    return () => {
      viewport?.removeEventListener("resize", resize);
      viewport?.removeEventListener("scroll", resize);
      window.removeEventListener("orientationchange", resize);
      dialog.close();
    };
  }, []);
  const shell = (
    <dialog
      ref={ref}
      className={styles.shell}
      aria-label={w.title + " · " + name}
      onCancel={(e) => {
        if (onBack) {
          e.preventDefault();
          onBack();
        }
      }}
      onKeyDown={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
      onWheel={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
    >
      <Bar {...bar} />
      {children}
    </dialog>
  );
  return typeof document === "undefined" ? shell : createPortal(shell, document.body);
}
