import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { CircleArrowUp, Layers3, RefreshCw, Unplug } from "lucide-react";
import type { ClientUpdates, Directory, Feature, ProviderName } from "@contract";
import { Button } from "#controls";
import { useCopy, whyText, whyWords, type WhyWords } from "#locale";
import { copy, type Words } from "./copy";
import { Frame } from "./frame";
import { announcer, resolve, shownFirst, type Access, type Phase, type TerminalChannel, type View as Mirrored } from "./session";
import { line } from "./text";
import { cliVersion } from "./update";
import type { mount } from "./xterm";
import styles from "./terminal.module.css";

export interface TerminalProps extends Partial<Feature> {
  directory?: Directory;
  memberId?: string;
  /** What the terminal shows changed; the host keeps its own copy. */
  onState?: (state: Phase) => void;
  paused?: boolean;
  onBack?: () => void;
  onConnect?: () => void;
  /** Signs in again to the agent's subscription; given only where the viewer may do it. */
  onSignIn?: () => void;
  /** F94: the CLI versions; given only to the owner of the computer the agent runs on. */
  clients?: ClientUpdates;
  channel?: TerminalChannel;
  /** Lays a dropped file beside the agent's work; answers with its path there. */
  onFile?: (file: File) => Promise<string>;
  /** Where "back" leads, so the button says so: the member's chat (default) or the profile card. */
  returnTo?: "chat" | "profile";
}

const kindWords = {
  Claude: "kindClaude",
  Codex: "kindPlan",
  ChatGPT: "kindPlan",
  "OpenAI API": "kindPlan",
  "Codex API": "kindPlan",
  Kimi: "kindKimi",
  Antigravity: "kindAntigravity",
  GLM: "kindGlm",
  API: "kindApi",
  "Local model": "kindLocalModel",
} as const satisfies Record<ProviderName, keyof Words>;
export const kindName = (provider: string, words: Words) =>
  Object.hasOwn(kindWords, provider) ? words[kindWords[provider as ProviderName]] : provider;

const badgeWords = {
  opening: "opening",
  reconnecting: "reconnecting",
  live: "live",
  starting: "starting",
  "owner-action": "ownerAction",
  paused: "paused",
  stopped: "stopped",
  unavailable: "unavailable",
  denied: "denied",
  failed: "failed",
} as const satisfies Record<Phase, keyof Words>;

/** The CLI waits because its sign-in has ended: there is no question on the screen to answer. */
const signedOut = (phase: Phase, why?: string) => phase === "owner-action" && why === "sign_in";
export const phaseName = (phase: Phase, words: Words, why?: string) =>
  words[signedOut(phase, why) ? "loginNeeded" : badgeWords[phase]];
const bodyWords = {
  starting: "startingText",
  "owner-action": "ownerActionText",
  paused: "pausedText",
  stopped: "stoppedText",
  denied: "deniedText",
  failed: "failedText",
} as const satisfies Partial<Record<Phase, keyof Words>>;

/** Honest sentence for a state, or nothing while the screen itself is the answer. */
export function phaseText(phase: Phase, words: Words, attempt = 1, why?: string, known?: WhyWords) {
  if (signedOut(phase, why)) return words.loginNeededText;
  if (phase === "owner-action" && (why === "limit" || why === "account") && known) return known[why];
  if (phase === "reconnecting") return words.reconnectingText.replace("{n}", String(attempt));
  return phase in bodyWords ? words[bodyWords[phase as keyof typeof bodyWords]] : undefined;
}

/** Why the terminal was not opened: the words of a known code, else the code itself; whether trying again can help. */
export function failure(why: string | undefined, words: Words, known: WhyWords) {
  const text = why ? whyText(known, why) : undefined;
  return { text: text ?? words.startFailedText, code: text ? undefined : why, retry: why !== "excluded" && why !== "no_subscription" };
}

/**
 * "View only" is a fact the server states (`write:false`) about a connected console. While opening,
 * starting, paused or unavailable nothing is being refused, so nothing is called view only.
 */
export const viewOnly = (view: Mirrored) =>
  view.screen?.write === false && (view.phase === "live" || view.phase === "owner-action");
/** States with no console to draw: a message takes the screen's place. */
export const withoutScreen = (phase: Phase) => phase === "unavailable" || phase === "denied" || phase === "failed";

export function Unavailable({
  reason,
  code,
  onRetry,
  onConnect,
}: {
  reason: string;
  /** A machine code the screen has no words for, shown small so the owner can report it. */
  code?: string;
  /** A start that failed: a new round asks again. */
  onRetry?: () => void;
  onConnect?: () => void;
}) {
  const w = useCopy(copy);
  return (
    <div className={styles.empty}>
      <Unplug aria-hidden />
      <p role="status">{reason}</p>
      {code && <small className={styles.code}>{code}</small>}
      {(onRetry || onConnect) && (
        <div className={styles.actions}>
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

/** CLI, model, effort and machine of the terminal on screen. */
export function Details({ view, provider, machine, version }: { view: Mirrored; provider: string; machine: string; version?: string }) {
  const w = useCopy(copy);
  const screen = view.screen;
  if (!screen) return null;
  const parts: [string, string | undefined][] = [
    [w.cli, [kindName(provider, w), version].filter(Boolean).join(" ")],
    [w.model, screen.model],
    [w.effort, screen.effort],
    [w.machine, machine],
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
type MissingProps = { view: Mirrored; onRetry: () => void; onConnect?: () => void };
export function Missing({ view, onRetry, onConnect }: MissingProps) {
  const words = useCopy(copy);
  const known = useCopy(whyWords);
  const phase = view.phase;
  const failed = phase === "unavailable" ? failure(view.screen?.why, words, known) : undefined;
  return (
    <Unavailable
      reason={failed?.text ?? phaseText(phase, words, view.attempt) ?? words.failedText}
      code={failed?.code}
      onRetry={failed?.retry ? onRetry : undefined}
      onConnect={onConnect}
    />
  );
}

/** The lines under the console: typing refused, the assignment changed, and what this console is. */
export function Notes({ view, paused, changed, fileLost }: { view: Mirrored; paused: boolean; changed: boolean; fileLost?: boolean }) {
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
      {fileLost && (
        <div className={styles.footer} role="status">
          <small>{words.fileLostText}</small>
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
  onFile,
  returnTo,
  onState,
  changed = false,
}: TerminalProps & { access: Access; channel: TerminalChannel; changed?: boolean }) {
  const words = useCopy(copy);
  const known = useCopy(whyWords);
  const [view, setView] = useState<Mirrored>({ phase: "opening" });
  const [hasOutput, setHasOutput] = useState(false);
  const [round, setRound] = useState(0);
  const [fileLost, setFileLost] = useState(false);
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
  }, [channel, round]);

  const phase = view.phase;
  const provider = access.subscription.provider;
  const cli = cliVersion(provider, clients, words);
  // The line was replaced for the new version: open it anew, as the reload does.
  const restarts = clients?.restarts ?? 0;
  const seen = useRef(restarts);
  useEffect(() => {
    if (restarts > seen.current) setRound((prev) => prev + 1);
    seen.current = restarts;
  }, [restarts]);
  const why = view.screen?.why;
  // The client's own words where it has ended or does not come up.
  const text = (phase === "stopped" && view.screen?.said) || phaseText(phase, words, view.attempt, why, known);
  const missing = withoutScreen(phase);
  const refresh = () => setRound((prev) => prev + 1);
  // A file dropped on the terminal: its path at the agent is typed into the line.
  const drop = async (files: File[]) => {
    setFileLost(false);
    for (const file of files) {
      try {
        const path = await onFile!(file);
        emulator.current?.type(path + " ");
      } catch {
        setFileLost(true);
      }
    }
  };
  // `pagehide` and `freeze` close the channel (live.ts); a page that comes back needs a new round.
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
  const waiting = !missing && !hasOutput && !["reconnecting", "paused", "stopped"].includes(phase);
  const shown = paused && !missing ? "paused" : phase;
  const note = shown === "paused" ? words.pausedText : !missing ? text : undefined;

  return (
    <Frame
      name={line(access.member.name)}
      state={shown}
      stateName={phaseName(shown, words, why)}
      typing={view.typing === true && !paused}
      readOnly={viewOnly(view)}
      details={<Details view={view} provider={provider} machine={line(access.machine.name)} version={cli.version} />}
      action={cli.offer && cli.client && <UpdateButton version={cli.offer} onPress={() => clients!.update(cli.client!)} />}
      onBack={onBack && back}
      onRefresh={refresh}
      returnTo={returnTo}
    >
      <div className={styles.screen} hidden={missing}>
        {cli.note && <Banner text={cli.note} />}
        {note && !waiting && (
          <Banner text={note} onSignIn={signedOut(shown, why) ? onSignIn : undefined} />
        )}
        <div
          className={styles.view}
          onDragOver={(e) => {
            if (e.dataTransfer.types.includes("Files")) e.preventDefault();
          }}
          onDrop={(e) => {
            if (!e.dataTransfer.files.length) return;
            e.preventDefault();
            if (onFile && view.typing && !paused) void drop(Array.from(e.dataTransfer.files));
          }}
        >
          <div className={styles.host} ref={box} />
          {waiting && (
            <div className={styles.loading} role="status" aria-live="polite">
              <span className={styles.spinner} aria-hidden />
              <span>{phase === "starting" ? words.startingText : words.waitingBytes}</span>
            </div>
          )}
        </div>
      </div>
      {missing && <Missing view={view} onRetry={refresh} onConnect={onConnect} />}
      <Notes view={view} paused={paused} changed={changed} fileLost={fileLost} />
    </Frame>
  );
}

export default function View(props: TerminalProps) {
  const words = useCopy(copy);
  const first = useRef<Access | undefined>(undefined);
  const access = resolve(props.directory, props.memberId);
  // No channel is a state, never a local stand-in for a console.
  if ("reason" in access || !props.channel) {
    const blocked = "reason" in access;
    return (
      <Frame name={line(blocked ? access.name : access.member.name)} state="unavailable" stateName={words.failed} onBack={props.onBack} returnTo={props.returnTo}>
        <Unavailable reason={blocked ? words[access.reason] : words.noService} onConnect={props.onConnect} />
      </Frame>
    );
  }
  // The subscription, profile or machine changed while the terminal was open:
  // it opens the new one and says so instead of silently showing another session.
  first.current = shownFirst(first.current, access);
  const changed = first.current.key !== access.key;
  return <Session key={access.key} access={access} {...props} channel={props.channel} changed={changed} />;
}
