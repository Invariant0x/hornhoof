import { languageFor, useLocale } from "#locale";
import { KM_PER_SECOND } from "./cosmos/types";
import { tr } from "./labels";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Pilot } from "./orbit";
import styles from "./Bridge.module.css";

// All lower-panel marks share a 24-unit grid and a common optical centre.
const marks = {
  play: "M6 4L20 12 6 20ZM3 4V20",
  stop: "M5 3H19L21 5V19L19 21H5L3 19V5ZM9 8V16M15 8V16",
  camera: "M2 7H6L8 4H16L18 7H22V18L20 20H4L2 18ZM9 10L12 9L15 10L16 13L15 16L12 17L9 16L8 13Z",
  team: "M5 5 8 2H12L15 5V10L12 13H8L5 10ZM2 22V18L6 15H14L18 18V22M18 4L21 7V10L18 13M20 15L23 18V22",
  time: "M8 3H16L21 8V16L16 21H8L3 16V8ZM12 7V12L15.5 14",
  yard: "M3 12V17L7 21H17L21 17V12M6 8L12 4L18 8V14L12 17.5L6 14ZM6 8L12 11.5L18 8M12 12V17",
  reporting: "M9 3H15V8H9ZM12 8V12M5.5 16V12H18.5V16M3 16H8V21H3ZM16 16H21V21H16Z",
  iso: "M3.5 7.4 12 2.8 20.5 7.4V16.6L12 21.2 3.5 16.6ZM3.5 7.4 12 12 20.5 7.4M12 12V21",
  rear: "M3.5 20.5 11 3.5H13L20.5 20.5 12 16ZM12 9V12.5",
  roof: "M3 9 11 4H13L21 9 13 14H11ZM3 15 11 20H13L21 15",
  out: "M4 12H20",
  in: "M4 12H20M12 4V20",
  centre:
    "M3.5 9V6.5L6.5 3.5H9M15 3.5H17.5L20.5 6.5V9M20.5 15V17.5L17.5 20.5H15M9 20.5H6.5L3.5 17.5V15M12 8.5 15.5 12 12 15.5 8.5 12Z",
  hatch: "M11 3H5L3 5V19L5 21H11M9 12H21M16 7L21 12 16 17",
  chat: "M3 8 6.5 4.5H21V14.5L18 17.5H9L5 20.5H3ZM7.5 9H16.5M7.5 13H13",
};

export function Mark({ name }: { name: keyof typeof marks }) {
  return (
    <svg
      className={styles.mark}
      aria-hidden="true"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeLinecap="square"
      strokeLinejoin="miter"
      strokeMiterlimit="2"
    >
      <path d={marks[name]} />
    </svg>
  );
}

const flightKey = "hornhoof.ship.active-seconds.v1";

export function readFlightSeconds(): number {
  try {
    const n = Number(localStorage.getItem(flightKey));
    if (Number.isFinite(n) && n > 0) return n;
  } catch {
    /* Storage is optional in the standalone preview. */
  }
  return 0;
}

export function formatFlightTime(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  return [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60]
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
}

export function formatFlightDistance(seconds: number, language: string): string {
  const active = Math.max(0, seconds);
  return new Intl.NumberFormat(language).format(Math.floor(active * KM_PER_SECOND)) + tr(" км", languageFor(language));
}

/** The distance on the screen: it never turns back, whatever second the server says. No time at all is a new flight. */
export function odometer() {
  let shown = 0;
  return (seconds: number) => (shown = seconds > 0 ? Math.max(shown, seconds) : 0);
}

/**
 * The kilometres run between two ticks of the clock by the real time, written straight into the element at each
 * frame. A hidden tab has no frames; with reduced motion they move with the clock, once a second.
 */
function Distance({ seconds, running }: { seconds: number; running: boolean }) {
  const { language } = useLocale();
  const element = useRef<HTMLSpanElement>(null);
  const [advance] = useState(odometer);
  // What React puts there, once: everything after it is written by hand.
  const [first] = useState(() => formatFlightDistance(seconds, language));
  useLayoutEffect(() => {
    const write = (value: number) => {
      if (element.current) element.current.textContent = formatFlightDistance(advance(value), language);
    };
    write(seconds);
    if (!running || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const since = performance.now();
    // Never past the second the clock is about to say.
    let frame = requestAnimationFrame(function run(now) {
      write(seconds + Math.min(1, Math.max(0, now - since) / 1000));
      frame = requestAnimationFrame(run);
    });
    return () => cancelAnimationFrame(frame);
  }, [seconds, running, language, advance]);
  return (
    <span ref={element} title={tr("Пройденное расстояние")}>
      {first}
    </span>
  );
}

// Single authoritative active-flight-seconds source shared by Clock and the 3D scene/route arc.
export function useFlightSeconds(paused: boolean, elapsedSeconds?: number, flightStarted = true): number {
  const hosted = elapsedSeconds !== undefined;
  const [initialBase] = useState(() => flightStarted && !hosted ? readFlightSeconds() : 0);
  const [standalone, setStandalone] = useState(initialBase);
  const tracker = useRef<{ base: number; since: number | null }>({
    base: initialBase,
    since: paused || hosted || !flightStarted ? null : Date.now(),
  });
  useEffect(() => {
    if (hosted || !flightStarted) {
      tracker.current.since = null;
      return;
    }
    const activeSeconds = () => {
      const { base, since } = tracker.current;
      return since === null ? base : base + Math.max(0, (Date.now() - since) / 1000);
    };
    if (paused) {
      if (tracker.current.since !== null) {
        tracker.current.base = activeSeconds();
        tracker.current.since = null;
      }
    } else if (tracker.current.since === null) {
      tracker.current.since = Date.now();
    }
    const save = () => {
      try {
        localStorage.setItem(flightKey, String(activeSeconds()));
      } catch {
        /* session only */
      }
    };
    const tick = () => setStandalone(activeSeconds());
    tick();
    if (paused) {
      save();
      return;
    }
    const onVisibility = () => {
      tick();
      save();
    };
    const id = window.setInterval(tick, 100);
    window.addEventListener("pagehide", save);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearInterval(id);
      window.removeEventListener("pagehide", save);
      document.removeEventListener("visibilitychange", onVisibility);
      save();
    };
  }, [hosted, paused, flightStarted]);
  return flightStarted ? Math.max(0, hosted ? elapsedSeconds : standalone) : 0;
}

/** No host clock: the count is the clock's own. */
const ownCount = () => undefined;

export function Clock({
  state,
  paused,
  toggle,
  useElapsedSeconds = ownCount,
  canPause = true,
}: {
  state: Pilot;
  paused: boolean;
  /** Absent for one who may not pause: there is no button. */
  toggle?: () => void;
  useElapsedSeconds?: () => number | undefined;
  canPause?: boolean;
}) {
  const active = useFlightSeconds(paused, useElapsedSeconds(), state.flightStarted);
  // The 3D scene and the route arc read it each frame.
  state.flightSeconds = active;
  return (
    <div className={styles.clock} data-frozen={paused}>
      {toggle && (
        <button
          type="button"
          className={styles.halt}
          disabled={!canPause}
          aria-label={paused ? tr("Возобновить всё") : tr("Остановить всё")}
          aria-pressed={paused}
          title={
            // Before the flight there is nothing to pause.
            !canPause
              ? undefined
              : paused
                ? tr("Продолжить полёт и работу команды")
                : tr("Остановить полёт и работу команды")
          }
          onClick={() => {
            if (canPause) toggle();
          }}
        >
          <Mark name={paused ? "play" : "stop"} />
        </button>
      )}
      <div>
        <time title={tr("Время в игре")}>{formatFlightTime(active)}</time>
      </div>
      <Distance seconds={active} running={!paused && state.flightStarted !== false} />
    </div>
  );
}

export function CompactFrame() {
  return (
    <svg
      className={styles.compactFrame}
      aria-hidden="true"
      viewBox="0 0 800 170"
      preserveAspectRatio="none"
      fill="none"
    >
      <defs>
        <linearGradient id="deck-face" x2="0" y2="1">
          <stop stopColor="#33495d" />
          <stop offset=".24" stopColor="#142333" />
          <stop offset=".65" stopColor="#0b1623" />
          <stop offset="1" stopColor="#050c16" />
        </linearGradient>
        <linearGradient id="deck-rim">
          <stop stopColor="#49687c" />
          <stop offset=".5" stopColor="#bcf4ff" />
          <stop offset="1" stopColor="#49687c" />
        </linearGradient>
      </defs>
      <g strokeLinejoin="round">
        <path
          d="M-2 0 30 35Q36 42 48 42H143L170 30H630L657 42H752Q764 42 770 35L802 0V172H-2Z"
          fill="url(#deck-face)"
          stroke="url(#deck-rim)"
        />
        <path d="M0 14 36 50H149L174 40H626L651 50H764L800 14" stroke="#040c15" strokeWidth="6" />
        <path d="M0 19 35 54H149L174 44H626L651 54H765L800 19" stroke="#56728a" />
        <path d="M28 55V142L44 157H756L772 142V55" stroke="#465e75" opacity=".68" />
        <path d="M64 42H113M687 42H736M320 30H480M15 80V113M785 80V113" stroke="#a8e6ff" strokeWidth="1.6" />
      </g>
    </svg>
  );
}
