import { useLocale } from "#locale";
import { tr } from "./labels";
import { useEffect, useId, useRef, useState } from "react";
import { AudioLines, Music2, SkipBack, SkipForward } from "lucide-react";
import type { SoundProps } from "@contract";
import { readSettings, station } from "./radio";
import tracks from "../../contract/tracks.json";
import styles from "./sound.module.css";

const bars = [7, 13, 17, 9, 14, 7];
const levelSpecs = [
  ["music", "Музыка", Music2],
  ["engines", "Двигатели", AudioLines],
] as const;
const NARROW_VIEWPORT = "(max-width: 699px)";
const NARROW_SLOT = 154;

export function isCompactSlot(
  viewportNarrow: boolean,
  slotWidth?: number,
  secondaryHidden?: boolean,
) {
  if (viewportNarrow) return true;
  if (typeof slotWidth === "number" && slotWidth > 0 && slotWidth <= NARROW_SLOT) return true;
  return Boolean(secondaryHidden);
}

function measureCompact(root: HTMLDivElement | null, secondary: HTMLButtonElement | null) {
  const viewportNarrow =
    typeof window !== "undefined" && Boolean(window.matchMedia?.(NARROW_VIEWPORT).matches);
  const slotWidth = root?.getBoundingClientRect().width;
  const secondaryHidden =
    secondary != null &&
    typeof getComputedStyle === "function" &&
    getComputedStyle(secondary).display === "none";
  return isCompactSlot(viewportNarrow, slotWidth, secondaryHidden);
}

export default function Sound({ paused = false }: SoundProps) {
  const { language } = useLocale();
  const wrapper = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const powerButton = useRef<HTMLButtonElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const player = useRef<ReturnType<typeof station> | null>(null);
  const [initial] = useState(readSettings);
  const [state, setState] = useState({ ...initial, playing: false, failed: false });
  const [open, setOpen] = useState(false);
  const [compact, setCompact] = useState(false);
  const controlsId = useId();

  useEffect(() => {
    player.current = station(audio.current!, initial, (next) => {
      setState(next);
      if (next.failed) setOpen(true);
    });
    return () => {
      player.current?.dispose();
      player.current = null;
    };
  }, [initial]);

  useEffect(() => player.current?.pauseWorld(paused), [paused]);

  useEffect(() => {
    const sync = () => setCompact(measureCompact(wrapper.current, settingsButton.current));
    sync();
    const media = typeof window !== "undefined" ? window.matchMedia?.(NARROW_VIEWPORT) : undefined;
    media?.addEventListener?.("change", sync);
    const observer =
      typeof ResizeObserver !== "undefined" && wrapper.current
        ? new ResizeObserver(sync)
        : undefined;
    if (observer && wrapper.current) observer.observe(wrapper.current);
    return () => {
      media?.removeEventListener?.("change", sync);
      observer?.disconnect();
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const dismiss = (event: Event) => {
      if (!wrapper.current?.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        const trigger = measureCompact(wrapper.current, settingsButton.current)
          ? powerButton.current
          : settingsButton.current;
        trigger?.focus();
      }
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  const radioName = tr("Радио", language);
  const label = state.playing ? tr("Приостановить радио", language) : tr("Включить радио", language);
  const settingsLabel = tr("Настройки радио", language);
  const controlsLabel = tr("Треки и громкость", language);
  const audible = !paused && state.playing && state.music > 0;
  const onPrimaryClick = () => {
    if (measureCompact(wrapper.current, settingsButton.current)) setOpen((was) => !was);
    else player.current?.toggle();
  };
  return (
    <div ref={wrapper} className={styles.radio} data-playing={audible} data-settings-open={open}>
      <audio ref={audio} preload="none" muted={state.music === 0} />
      <button
        type="button"
        ref={powerButton}
        className={styles.power}
        onClick={onPrimaryClick}
        title={compact ? controlsLabel : label}
        aria-label={compact ? settingsLabel : label}
        disabled={compact ? false : paused}
        aria-pressed={compact ? undefined : !paused && state.playing}
        aria-expanded={compact ? open : undefined}
        aria-controls={compact ? controlsId : undefined}
      >
        <svg
          viewBox="0 0 24 24"
          aria-hidden="true"
          fill="none"
          stroke="currentColor"
          strokeLinecap="square"
          strokeLinejoin="miter"
          strokeMiterlimit="2"
        >
          <path
            d={
              audible
                ? "M2.5 9H7L12 4H13V20H12L7 15H2.5ZM16 9 18 11V13L16 15M19 5.5 21.5 8V16L19 18.5"
                : "M9.5 6.5 12 4H13V10M13 15V20H12L7 15H2.5V9H6.5M16 9 18 11V13M19 5.5 21.5 8V15M3.5 3.5 20.5 20.5"
            }
          />
        </svg>
        <span className={styles.name}>{radioName}</span>
      </button>
      <button
        type="button"
        ref={settingsButton}
        className={styles.settings}
        onClick={() => setOpen((was) => !was)}
        aria-label={settingsLabel}
        title={controlsLabel}
        aria-expanded={open}
        aria-controls={controlsId}
      >
        <span className={styles.wave} aria-hidden="true">
          {bars.map((height, i) => (
            <i key={i} style={{ height, animationDelay: -i * 0.19 + "s" }} />
          ))}
        </span>
        <svg className={styles.tab} viewBox="9 3 18 14" fill="none" aria-hidden="true">
          <path d="M11.5 12.8 16.5 8h3l5 4.8" stroke="currentColor" strokeWidth="1.65" />
        </svg>
      </button>
      <section
        hidden={!open}
        id={controlsId}
        className={styles.controls}
        aria-label={controlsLabel}
      >
        <div className={styles.track}>
          <button
            type="button"
            onClick={() => player.current?.select(-1)}
            aria-label={tr("Предыдущий трек", language)}
          >
            <SkipBack size={17} />
          </button>
          <span aria-live="polite">
            <small>
              {radioName} · {String(state.index + 1).padStart(2, "0")} / {tracks.length}
            </small>
            {tracks[state.index]}
          </span>
          <button
            type="button"
            onClick={() => player.current?.select(1)}
            aria-label={tr("Следующий трек", language)}
          >
            <SkipForward size={17} />
          </button>
        </div>
        <button
          type="button"
          className={styles.play}
          onClick={() => player.current?.toggle()}
          disabled={paused}
          aria-pressed={!paused && state.playing}
        >
          {state.playing ? tr("Остановить", language) : tr("Играть", language)}
        </button>
        {state.failed && <p role="alert">{tr("Не удалось включить трек. Попробуйте следующий.", language)}</p>}
        {levelSpecs.map(([key, nameKey, Icon]) => {
          const name = tr(nameKey, language);
          return (
            <label className={styles.level} key={key}>
              <Icon size={15} />
              {name}
              <input
                type="range"
                min="0"
                max="100"
                aria-label={name}
                value={state[key]}
                onChange={(event) => player.current?.volume(key, event.currentTarget.valueAsNumber)}
              />
              <span>{state[key]}%</span>
            </label>
          );
        })}
      </section>
    </div>
  );
}
