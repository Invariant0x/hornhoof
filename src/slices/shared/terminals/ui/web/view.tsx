import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { CircleArrowUp, Layers3, RefreshCw, Unplug } from "lucide-react";
import type { ClientUpdates, Directory, Feature, TerminalLaneKind, TerminalLaneState, TerminalMirror } from "@contract";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { copy, type Words } from "./copy";
import { Frame, type Placement } from "./frame";
import { announcer, resolve, type Access, type Phase, type TerminalChannel, type View as Mirrored } from "./session";
import { line } from "./text";
import { cliVersion } from "./update";
import type { mount } from "./xterm";
import styles from "./terminal.module.css";

export type { TerminalChannel } from "./session";
export type { Placement } from "./frame";
export interface TerminalProps extends Partial<Feature> {
  directory?: Directory;
  memberId?: string;
  /** The lane's state or its model/effort changed (not on every frame); the host keeps its own copy. */
  onState?: (state: TerminalLaneState, screen?: Pick<TerminalMirror, "model" | "effort">) => void;
  paused?: boolean;
  onBack?: () => void;
  onConnect?: () => void;
  /** Signs in again to the agent's subscription; given only where the viewer may do it. */
  onSignIn?: () => void;
  /** F94: the CLI versions; given only to the owner of the computer the agent runs on. */
  clients?: ClientUpdates;
  channel?: TerminalChannel;
  /** Where "back" leads, so the button says so: the member's chat (default) or the profile card. */
  returnTo?: "chat" | "profile";
  /**
   * "page": a region in the host's content area, under its common header (the host gives it the height).
   * "screen" (default): a full-screen dialog over the whole app.
   */
  placement?: Placement;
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
  "owner-action": "ownerAction",
  "no-lane": "nolane",
  "busy-elsewhere": "busyElsewhere",
  paused: "paused",
  revoked: "revoked",
  stopped: "stopped",
  unavailable: "unavailable",
  denied: "denied",
  failed: "failed",
} as const satisfies Record<Phase, keyof Words>;

/** The CLI waits because its sign-in has ended: there is no question on the screen to answer. */
const signedOut = (phase: Phase, action?: string) => phase === "owner-action" && action === "login";
export const phaseName = (phase: Phase, words: Words, action?: string) =>
  words[signedOut(phase, action) ? "loginNeeded" : badgeWords[phase]];
const bodyWords = {
  starting: "startingText",
  "owner-action": "ownerActionText",
  paused: "pausedText",
  "no-lane": "nolaneText",
  "busy-elsewhere": "busyElsewhereText",
  revoked: "revokedText",
  stopped: "stoppedText",
  unavailable: "unavailableText",
  denied: "deniedText",
  failed: "failedText",
} as const satisfies Partial<Record<Phase, keyof Words>>;

/** Honest sentence for a state, or nothing while the screen itself is the answer. */
export function phaseText(phase: Phase, words: Words, attempt = 1, action?: string) {
  if (signedOut(phase, action)) return words.loginNeededText;
  if (phase === "reconnecting") return words.reconnectingText.replace("{n}", String(attempt));
  return phase in bodyWords ? words[bodyWords[phase as keyof typeof bodyWords]] : undefined;
}
/** What a failed start is called, by the server's reason code; whether trying again can help. */
const reasons = {
  model_required: { text: "modelRequiredText", retry: false },
  assignment_invalid: { text: "assignmentInvalidText", retry: false },
  cli_missing: { text: "cliMissingText", retry: true },
  start_failed: { text: "startRoomText", retry: true },
  other_machine: { text: "otherMachineText", retry: false },
  profile_not_supported: { text: "profileNotSupportedText", retry: false },
} as const satisfies Record<string, { text: keyof Words; retry: boolean }>;

/** The sentence for `unavailable`: own words for a known code, a general one and the code itself for the rest. */
export function failure(view: Mirrored, words: Words): { text: string; code?: string; retry: boolean } {
  const reason = view.screen?.reason;
  if (!reason) return { text: words.unavailableText, retry: true };
  if (Object.hasOwn(reasons, reason)) {
    const known = reasons[reason as keyof typeof reasons];
    return { text: words[known.text], retry: known.retry };
  }
  return { text: words.startFailedText, code: reason, retry: true };
}

/**
 * "View only" is a fact the server states (`write:false`) about a connected console. While opening,
 * starting, paused or unavailable nothing is being refused, so nothing is called view only.
 */
export const viewOnly = (view: Mirrored) =>
  view.screen?.write === false && (view.phase === "live" || view.phase === "owner-action");
/** States with no console to draw: a message takes the screen's place. */
export const withoutScreen = (phase: Phase) =>
  phase === "busy-elsewhere" ||
  phase === "revoked" ||
  phase === "stopped" ||
  phase === "unavailable" ||
  phase === "denied" ||
  phase === "failed";

export function Unavailable({
  reason,
  code,
  onTakeover,
  onRetry,
  onConnect,
}: {
  reason: string;
  /** A machine code the screen has no words for, shown small so the owner can report it. */
  code?: string;
  onTakeover?: () => void;
  /** A start that failed: a new round asks for the lane again. */
  onRetry?: () => void;
  onConnect?: () => void;
}) {
  const w = useCopy(copy);
  return (
    <div className={styles.empty}>
      <Unplug aria-hidden />
      <p role="status">{reason}</p>
      {code && <small className={styles.code}>{code}</small>}
      {(onTakeover || onRetry || onConnect) && (
        <div className={styles.actions}>
          {onTakeover && (
            <Button variant="primary" onClick={onTakeover}>
              {w.takeover}
            </Button>
          )}
          {onRetry && (
            <Button variant="primary" onClick={onRetry}>
              <RefreshCw aria-hidden />
              {w.retry}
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
export function Details({ view, machine, version }: { view: Mirrored; machine: string; version?: string }) {
  const w = useCopy(copy);
  const screen = view.screen;
  if (!screen) return null;
  const parts: [string, string | undefined][] = [
    [w.cli, screen.kind && [kindName(screen.kind, w), version].filter(Boolean).join(" ")],
    [w.model, screen.model],
    [w.effort, screen.effort],
    [w.machine, machine || screen.machineId],
  ];
  return (
    <small className={styles.meta}>
      {parts
        .map(([label, value]) => [label, value && line(value).trim()] as const)
        .filter(([, value]) => value)
        .map(([label, value]) => (
          <span key={label} title={label}>
            {value}
          </span>
        ))}
    </small>
  );
}

/** The message that takes the screen's place, with the one action that can help in that state. */
type MissingProps = { view: Mirrored; onTakeover: () => void; onRetry: () => void; onConnect?: () => void };
export function Missing({ view, onTakeover, onRetry, onConnect }: MissingProps) {
  const words = useCopy(copy);
  const phase = view.phase;
  const failed = phase === "unavailable" ? failure(view, words) : undefined;
  return (
    <Unavailable
      reason={failed?.text ?? phaseText(phase, words, view.attempt) ?? words.failedText}
      code={failed?.code}
      onTakeover={phase === "busy-elsewhere" ? onTakeover : undefined}
      onRetry={failed?.retry ? onRetry : undefined}
      onConnect={phase === "unavailable" || phase === "denied" || phase === "failed" ? onConnect : undefined}
    />
  );
}

/** The lines under the console: typing refused, the assignment changed, and what this console is. */
export function Notes({ view, paused, changed }: { view: Mirrored; paused: boolean; changed: boolean }) {
  const words = useCopy(copy);
  const typing = view.typing === true && !paused;
  const readOnly = viewOnly(view);
  const refused = view.screen?.write === true && view.phase === "live" && view.typing === false;
  return (
    <>
      {view.lost && !refused && !readOnly && (
        <div className={styles.footer} role="status">
          <small>{words.lostInputText}</small>
        </div>
      )}
      {view.limited && !refused && !readOnly && (
        <div className={styles.footer} role="status">
          <small>{words.limitInputText}</small>
        </div>
      )}
      {refused && (
        <div className={styles.footer} role="status">
          <small>{words.deniedInputText}</small>
        </div>
      )}
      {changed && (
        <div className={styles.footer} role="status">
          <small>{words.changed}</small>
        </div>
      )}
      {readOnly && !typing && (
        <div className={styles.footer}>
          <small>{words.viewNote}</small>
        </div>
      )}
    </>
  );
}

/** What a state says while the console stays on screen: its own row above it, covering nothing. */
export function Banner({ text, onSignIn }: { text: string; onSignIn?: () => void }) {
  const words = useCopy(copy);
  return (
    <div className={styles.banner} data-banner>
      <span role="status" aria-live="polite">{text}</span>
      {onSignIn && (
        <Button variant="primary" onClick={onSignIn}>
          {words.signInAgain}
        </Button>
      )}
    </div>
  );
}

/** On a phone the version alone is shown; the whole name stays for reading aloud and the tooltip. */
export function UpdateButton({ version, onPress }: { version: string; onPress: () => void }) {
  const words = useCopy(copy);
  const name = words.updateTo.replace("{v}", version);
  return (
    <Button variant="primary" className={styles.update} onClick={onPress} aria-label={name} title={name}>
      <CircleArrowUp aria-hidden />
      <span className={styles.updateName}>{name}</span>
      <span className={styles.updateShort}>{version}</span>
    </Button>
  );
}

function Session({
  access,
  paused = false,
  onBack,
  onConnect,
  onSignIn,
  clients,
  channel,
  returnTo,
  placement,
  onState,
  changed = false,
}: TerminalProps & { access: Access; channel: TerminalChannel; changed?: boolean }) {
  const words = useCopy(copy);
  const [view, setView] = useState<Mirrored>({ phase: "opening" });
  const [hasOutput, setHasOutput] = useState(false);
  const [round, setRound] = useState({ id: 0, takeover: false });
  const box = useRef<HTMLDivElement>(null);
  const emulator = useRef<ReturnType<typeof mount> | null>(null);
  const stop = useRef<(() => void) | null>(null);
  // Read at call time: a new handler never restarts the mirror.
  const handler = useRef(onState);
  handler.current = onState;
  const announce = useRef(announcer(() => handler.current));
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
              if (!live) return;
              setView(next);
              announce.current(next);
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
  const cli = cliVersion(view.screen?.kind, clients, words);
  // The line was replaced for the new version: open it anew, as the reload does.
  const restarts = clients?.restarts ?? 0;
  const seen = useRef(restarts);
  useEffect(() => {
    if (restarts > seen.current) setRound((prev) => ({ id: prev.id + 1, takeover: false }));
    seen.current = restarts;
  }, [restarts]);
  const action = view.screen?.ownerAction;
  const text = phaseText(phase, words, view.attempt, action);
  const missing = withoutScreen(phase);
  const refresh = () => setRound((prev) => ({ id: prev.id + 1, takeover: false }));
  const takeover = () => setRound((prev) => ({ id: prev.id + 1, takeover: true }));
  // `pagehide` and `freeze` close the channel (live.ts); a page that comes back needs a new round.
  // Both events may come at once: the next attach waits for the previous release.
  useEffect(() => {
    const shown = (event: PageTransitionEvent) => {
      if (event.persisted) refresh();
    };
    window.addEventListener("pageshow", shown);
    document.addEventListener("resume", refresh);
    return () => {
      window.removeEventListener("pageshow", shown);
      document.removeEventListener("resume", refresh);
    };
  }, []);
  // A lane that is not running says so in words; there is no output to wait for.
  const waiting = !missing && !hasOutput && !["reconnecting", "paused", "no-lane"].includes(phase);
  const shown = paused && !missing ? "paused" : phase;
  const note = shown === "paused" ? words.pausedText : !missing ? text : undefined;

  return (
    <Frame
      name={line(access.member.name)}
      state={shown}
      stateName={phaseName(shown, words, action)}
      typing={view.typing === true && !paused}
      readOnly={viewOnly(view)}
      details={<Details view={view} machine={line(access.machine.name)} version={cli.version} />}
      action={cli.offer && cli.client && <UpdateButton version={cli.offer} onPress={() => clients!.update(cli.client!)} />}
      onBack={onBack && back}
      onRefresh={refresh}
      returnTo={returnTo}
      placement={placement}
    >
      <div className={styles.screen} hidden={missing}>
        {cli.note && <Banner text={cli.note} />}
        {note && !waiting && (
          <Banner text={note} onSignIn={signedOut(shown, action) ? onSignIn : undefined} />
        )}
        <div className={styles.view}>
          <div className={styles.host} ref={box} />
          {waiting && (
            <div className={styles.loading} role="status" aria-live="polite">
              <span className={styles.spinner} aria-hidden />
              <span>{phase === "starting" ? words.startingText : words.waitingBytes}</span>
            </div>
          )}
        </div>
      </div>
      {missing && <Missing view={view} onTakeover={takeover} onRetry={refresh} onConnect={onConnect} />}
      <Notes view={view} paused={paused} changed={changed} />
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
      <Frame name={line(blocked ? access.name : access.member.name)} state="unavailable" stateName={words.failed} onBack={onBack} returnTo={props.returnTo} placement={props.placement}>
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
