import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowLeft, Eye, Layers3, RefreshCw, SquareTerminal, Unplug } from "lucide-react";
import type { Directory, Feature, TerminalLaneKind, WorkItem } from "@contract";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { copy, type Words } from "./copy";
import { resolve, type Access, type Phase, type TerminalChannel, type View as Mirrored } from "./session";
import { line } from "./text";
import type { mount } from "./xterm";
import styles from "./terminal.module.css";

export type { TerminalChannel } from "./session";
export interface TerminalProps extends Partial<Feature> {
  directory?: Directory;
  memberId?: string;
  /** Kept for the host's call; the mirror shows the console, not task lists. */
  tasks?: readonly WorkItem[];
  paused?: boolean;
  onBack?: () => void;
  onConnect?: () => void;
  channel?: TerminalChannel;
  /** Where "back" leads, so the button says so: the member's chat (default) or the profile card. */
  returnTo?: "chat" | "profile";
}

const kindWords = {
  plan: "kindPlan",
  claude: "kindClaude",
  kimi: "kindKimi",
  antigravity: "kindAntigravity",
  api: "kindApi",
  glm: "kindGlm",
  custom_api: "kindCustomApi",
  local_model: "kindLocalModel",
} as const satisfies Record<TerminalLaneKind, keyof Words>;
export const kindName = (kind: TerminalLaneKind, words: Words) => words[kindWords[kind]];

const badgeWords = {
  opening: "opening",
  reconnecting: "reconnecting",
  live: "live",
  starting: "starting",
  "no-lane": "nolane",
  "busy-elsewhere": "busyElsewhere",
  paused: "paused",
  revoked: "revoked",
  stopped: "stopped",
  unavailable: "unavailable",
  denied: "denied",
  failed: "failed",
} as const satisfies Record<Phase, keyof Words>;
const bodyWords = {
  starting: "startingText",
  paused: "pausedText",
  "no-lane": "nolaneText",
  "busy-elsewhere": "busyElsewhereText",
  revoked: "revokedText",
  stopped: "stoppedText",
  unavailable: "unavailableText",
  denied: "deniedText",
  failed: "failedText",
} as const satisfies Partial<Record<Phase, keyof Words>>;

export const phaseName = (phase: Phase, words: Words) => words[badgeWords[phase]];
/** Honest sentence for a state, or nothing while the screen itself is the answer. */
export function phaseText(phase: Phase, words: Words, attempt = 1) {
  if (phase === "reconnecting") return words.reconnectingText.replace("{n}", String(attempt));
  return phase in bodyWords ? words[bodyWords[phase as keyof typeof bodyWords]] : undefined;
}
/** States with no console to draw: a message takes the screen's place. */
export const withoutScreen = (phase: Phase) =>
  phase === "no-lane" ||
  phase === "busy-elsewhere" ||
  phase === "revoked" ||
  phase === "stopped" ||
  phase === "unavailable" ||
  phase === "denied" ||
  phase === "failed";

function Frame({
  name,
  state,
  details,
  onBack,
  onRefresh,
  returnTo = "chat",
  children,
}: {
  name: string;
  state: Phase;
  details?: ReactNode;
  onBack?: () => void;
  onRefresh?: () => void;
  returnTo?: "chat" | "profile";
  children: ReactNode;
}) {
  const w = useCopy(copy);
  const backLabel = returnTo === "profile" ? w.backProfile : w.back;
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
        <span className={styles.readonly} title={w.viewNote}>
          <Eye aria-hidden />
          <span>{w.readOnly}</span>
        </span>
        <span className={styles.badge} role="status" data-state={state}>
          {phaseName(state, w)}
        </span>
        {onRefresh && (
          <Button onClick={onRefresh} aria-label={w.refresh} title={w.refresh}>
            <RefreshCw aria-hidden />
            <span>{w.refresh}</span>
          </Button>
        )}
      </header>
      {children}
    </dialog>
  );
  return typeof document === "undefined" ? shell : createPortal(shell, document.body);
}

export function Unavailable({
  reason,
  onTakeover,
  onConnect,
}: {
  reason: string;
  onTakeover?: () => void;
  onConnect?: () => void;
}) {
  const w = useCopy(copy);
  return (
    <div className={styles.empty}>
      <Unplug aria-hidden />
      <p role="status">{reason}</p>
      {(onTakeover || onConnect) && (
        <div className={styles.actions}>
          {onTakeover && (
            <Button variant="primary" onClick={onTakeover}>
              {w.takeover}
            </Button>
          )}
          {onConnect && (
            <Button onClick={onConnect}>
              <Layers3 aria-hidden />
              {w.subscriptions}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

/** CLI, model, effort and machine of the console on screen (the server's answer, not the plan). */
export function Details({ view, machine }: { view: Mirrored; machine: string }) {
  const w = useCopy(copy);
  const screen = view.screen;
  if (!screen) return null;
  const parts: [string, string | undefined][] = [
    [w.cli, kindName(screen.kind, w)],
    [w.model, screen.model],
    [w.effort, screen.effort],
    [w.machine, machine || screen.machineId],
  ];
  return (
    <small className={styles.meta}>
      {parts
        .filter(([, value]) => value)
        .map(([label, value]) => (
          <span key={label} title={label}>
            {line(value!)}
          </span>
        ))}
    </small>
  );
}

function Session({
  access,
  paused = false,
  onBack,
  onConnect,
  channel,
  returnTo,
  changed = false,
}: TerminalProps & { access: Access; channel: TerminalChannel; changed?: boolean }) {
  const words = useCopy(copy);
  const [view, setView] = useState<Mirrored>({ phase: "opening" });
  const [hasOutput, setHasOutput] = useState(false);
  const [round, setRound] = useState({ id: 0, takeover: false });
  const box = useRef<HTMLDivElement>(null);
  const emulator = useRef<ReturnType<typeof mount> | null>(null);
  const stop = useRef<(() => void) | null>(null);
  const back = () => {
    stop.current?.();
    onBack?.();
  };

  useLayoutEffect(() => {
    let live = true;
    const teardown = () => {
      live = false;
      emulator.current?.dispose();
      emulator.current = null;
    };
    stop.current = teardown;
    setView({ phase: "opening" });
    setHasOutput(false);
    // No terminal runtime, socket or agent request until access has been checked.
    import("./xterm")
      .then(({ mount }) => {
        if (live && box.current) {
          emulator.current = mount(
            box.current,
            (next) => {
              if (live) setView(next);
            },
            channel,
            {
              takeover: round.takeover,
              onOutput: () => {
                if (live) setHasOutput(true);
              },
            },
          );
        }
      })
      .catch(() => {
        if (live) setView({ phase: "failed" });
      });
    return () => {
      teardown();
      if (stop.current === teardown) stop.current = null;
    };
    // `round.takeover` only matters together with a new round.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channel, round.id]);

  const phase = view.phase;
  const text = phaseText(phase, words, view.attempt);
  const missing = withoutScreen(phase);
  const refresh = () => setRound((prev) => ({ id: prev.id + 1, takeover: false }));
  const takeover = () => setRound((prev) => ({ id: prev.id + 1, takeover: true }));
  const waiting = !missing && !hasOutput && phase !== "reconnecting" && phase !== "paused";
  const note = paused && !missing ? words.pausedText : !missing ? text : undefined;

  return (
    <Frame
      name={line(access.member.name)}
      state={paused && !missing ? "paused" : phase}
      details={<Details view={view} machine={line(access.machine.name)} />}
      onBack={onBack && back}
      onRefresh={refresh}
      returnTo={returnTo}
    >
      <div className={styles.screen} hidden={missing}>
        <div className={styles.host} ref={box} />
        {waiting && (
          <div className={styles.loading} role="status" aria-live="polite">
            <span className={styles.spinner} aria-hidden />
            <span>{phase === "starting" ? words.startingText : words.waitingBytes}</span>
          </div>
        )}
        {note && !waiting && (
          <div className={styles.loading} role="status" aria-live="polite" data-banner>
            <span>{note}</span>
          </div>
        )}
      </div>
      {missing && (
        <Unavailable
          reason={text ?? words.failedText}
          onTakeover={phase === "busy-elsewhere" ? takeover : undefined}
          onConnect={phase === "unavailable" || phase === "denied" || phase === "failed" ? onConnect : undefined}
        />
      )}
      {changed && (
        <div className={styles.footer} role="status">
          <small>{words.changed}</small>
        </div>
      )}
      <div className={styles.footer}>
        <small>{words.viewNote}</small>
      </div>
    </Frame>
  );
}

export default function View(props: TerminalProps) {
  const words = useCopy(copy);
  const [dismissed, setDismissed] = useState(false);
  const first = useRef<string | undefined>(undefined);
  if (dismissed) return null;
  const onBack = props.onBack ?? (() => setDismissed(true));
  const access = resolve(props.directory, props.memberId, props.channel);
  // No channel is a state, never a local stand-in for a console.
  if ("reason" in access || !props.channel) {
    const blocked = "reason" in access;
    return (
      <Frame name={line(blocked ? access.name : access.member.name)} state="failed" onBack={onBack} returnTo={props.returnTo}>
        <Unavailable reason={blocked ? words[access.reason] : words.noService} onConnect={props.onConnect} />
      </Frame>
    );
  }
  // The subscription, profile or machine changed while the terminal was open:
  // it opens the new one and says so instead of silently showing another session.
  first.current ??= access.key;
  const changed = first.current !== access.key;
  return <Session key={access.key} access={access} {...props} channel={props.channel} onBack={onBack} changed={changed} />;
}
