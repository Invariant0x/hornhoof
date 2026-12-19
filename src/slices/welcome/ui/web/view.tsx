import {
  Suspense,
  useCallback,
  useEffect,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import type { BridgeProps } from "@contract";
import s from "./welcome.module.css";
import shipImage from "./assets/kil.png";
import { Starfield, EngineEffects } from "./flight";
import { validName, parseShip, parseWelcome } from "./model";

const TIMEOUT_MS = 10_000;
const MOTION_KEY = "wl-motion";

type Phase =
  | { kind: "loading" }
  | { kind: "error"; message: string }
  | { kind: "new" }
  | { kind: "ready"; name: string };
type Link = "connecting" | "online" | "offline";
type SubmitError = { retryable: boolean; text: string };

const LINK_LABEL: Record<Link, string> = {
  connecting: "Установка связи…",
  online: "Связь установлена",
  offline: "Нет связи",
};

const SUBMIT_ERRORS: Record<number, SubmitError> = {
  409: {
    retryable: true,
    text: "Корабль уже зарегистрирован. Проверьте сохранение.",
  },
  422: {
    retryable: false,
    text: "Верфь не приняла название. Проверьте его и повторите.",
  },
  507: {
    retryable: false,
    text: "На верфи нет места для нового корабля. Попробуйте позже.",
  },
};

function failureText(error: unknown, fallback: string): string {
  return error instanceof DOMException && error.name === "TimeoutError"
    ? "Верфь не ответила вовремя. Повторите попытку."
    : fallback;
}

function initialPaused(): boolean {
  try {
    const saved = localStorage.getItem(MOTION_KEY);
    if (saved === "paused") return true;
    if (saved === "running") return false;
  } catch {
    // storage unavailable: fall back to the system preference
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

type IconProps = {
  className: string;
  size: number;
  stroke?: number;
  box?: number;
  children: ReactNode;
};

function Icon({
  className,
  size,
  stroke = 1.75,
  box = 20,
  children,
}: IconProps) {
  return (
    <svg
      className={className}
      viewBox={`0 0 ${box} ${box}`}
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={stroke}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

function Insignia() {
  return (
    <Icon className={s["wl-insignia__mark"]!} size={28} stroke={1.25} box={32}>
      <path d="M16 2.5 28 9.5v13L16 29.5 4 22.5v-13z" />
      <path d="M10 22V10m12 12V10M10 16h12" />
      <path d="M7.5 7.5c1.5-2 3-3 4.5-3.5M24.5 7.5c-1.5-2-3-3-4.5-3.5" />
    </Icon>
  );
}

function Hud() {
  return (
    <svg
      className={s["wl-hud"]}
      viewBox="0 0 100 100"
      preserveAspectRatio="none"
      fill="none"
      stroke="currentColor"
      strokeWidth="0.25"
      vectorEffect="non-scaling-stroke"
      aria-hidden="true"
    >
      <path className={s["wl-hud__corner"]} d="M2 10V2h8" />
      <path className={s["wl-hud__corner"]} d="M90 2h8v8" />
      <path className={s["wl-hud__corner"]} d="M98 90v8h-8" />
      <path className={s["wl-hud__corner"]} d="M10 98H2v-8" />
      <path className={s["wl-hud__tick"]} d="M50 2v3M2 50h3M98 50h-3M50 98v-3" />
    </svg>
  );
}

function Head({ title }: { title: string }) {
  return (
    <>
      <p className={s["wl-eyebrow"]}>Орбитальная верфь</p>
      <h1 className={s["wl-title"]}>{title}</h1>
    </>
  );
}

export default function View({
  endpoint,
  Flight,
  Officer,
  connection,
}: BridgeProps) {
  const [fullPage, setFullPage] = useState(false);
  const [talk, setTalk] = useState(false);
  const [fallback, setFallback] = useState(false);
  const onFallback = useCallback(() => setFallback(true), []);

  const base = endpoint.replace(/\/+$/, "");
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [link, setLink] = useState<Link>("connecting");
  const [attempt, setAttempt] = useState(0);
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [submitError, setSubmitError] = useState<SubmitError | null>(null);
  const [paused, setPaused] = useState(initialPaused);

  useEffect(() => {
    let active = true;
    setPhase({ kind: "loading" });
    setLink("connecting");
    (async () => {
      try {
        const response = await fetch(base, {
          headers: { Accept: "application/json" },
          signal: AbortSignal.timeout(TIMEOUT_MS),
        });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const welcome = parseWelcome(await response.json());
        if (!active) return;
        setLink("online");
        setSubmitError(null);
        setPhase(
          welcome.status === "new"
            ? { kind: "new" }
            : { kind: "ready", name: welcome.ship.name },
        );
      } catch (error) {
        if (!active) return;
        setLink("offline");
        setPhase({
          kind: "error",
          message: failureText(
            error,
            "Не удалось связаться с верфью. Проверьте соединение и повторите попытку.",
          ),
        });
      }
    })();
    return () => {
      active = false;
    };
  }, [base, attempt]);

  const retry = () => setAttempt((n) => n + 1);

  const toggleMotion = () => {
    const next = !paused;
    setPaused(next);
    try {
      localStorage.setItem(MOTION_KEY, next ? "paused" : "running");
    } catch {
      // storage unavailable: the choice applies to this session only
    }
  };

  const nameOk = validName(name);
  const nameError =
    touched && !nameOk
      ? "Название: от 2 до 32 символов — буквы, цифры, пробел и дефис, минимум одна буква или цифра."
      : null;

  const onSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    setTouched(true);
    setSubmitError(null);
    if (!nameOk) return;
    setBusy(true);
    try {
      const response = await fetch(`${base}/ship`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Accept: "application/json",
        },
        body: JSON.stringify({ name: name.trim() }),
        signal: AbortSignal.timeout(TIMEOUT_MS),
      });
      if (response.status === 201) {
        const ship = parseShip(await response.json());
        setLink("online");
        setPhase({ kind: "ready", name: ship.name });
        return;
      }
      setSubmitError(
        SUBMIT_ERRORS[response.status] ?? {
          retryable: false,
          text: `Верфь ответила ошибкой (код ${response.status}). Повторите попытку.`,
        },
      );
    } catch (error) {
      setLink("offline");
      setSubmitError({
        retryable: true,
        text: failureText(
          error,
          "Нет связи с верфью. Неизвестно, сохранился ли корабль.",
        ),
      });
    } finally {
      setBusy(false);
    }
  };

  const entered = phase.kind === "ready";
  useEffect(() => {
    if (!entered) return;
    const timer = window.setTimeout(() => setTalk(true), paused ? 0 : 1540);
    return () => window.clearTimeout(timer);
  }, [entered]);
  return (
    <div
      className={[s["wl-root"], entered && s["wl-onboard"]]
        .filter(Boolean)
        .join(" ")}
      data-stage={entered ? "onboard" : undefined}
    >
      <div className={s["wl-space"]} aria-hidden="true">
        <Starfield paused={paused || fullPage} />
        <div className={s["wl-glow"]} />
      </div>

      <header className={s["wl-bar"]}>
        <div className={s["wl-insignia"]}>
          <Insignia />
          <span className={s["wl-insignia__text"]}>Hornhoof</span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: "0.75rem" }}>
          <div
            className={`${s["wl-link"]} ${s[`wl-link--${link}`]}`}
            role="status"
            aria-live="polite"
          >
            <span className={s["wl-link__dot"]} aria-hidden="true" />
            <span className={s["wl-link__label"]}>{LINK_LABEL[link]}</span>
          </div>
          <button
            type="button"
            className={s["wl-motion"]}
            onClick={toggleMotion}
            title={paused ? "Включить анимацию" : "Приостановить анимацию"}
            aria-label={paused ? "Включить анимацию" : "Приостановить анимацию"}
          >
            <Icon className="" size={16} stroke={1.5}>
              {paused ? (
                <path d="M6.5 4.5v11l9-5.5z" />
              ) : (
                <path d="M7 4.5v11M13 4.5v11" />
              )}
            </Icon>
          </button>
        </div>
      </header>

      <main className={s["wl-main"]}>
        <section className={s["wl-stage"]} aria-label="Корабль">
          <figure className={s["wl-figure"]}>
            <div className={s["wl-figure__frame"]}>
              {Flight && !fallback ? (
                <Suspense
                  fallback={
                    <div className="hh-center">
                      <div className="hh-diamond" />
                    </div>
                  }
                >
                  <Flight
                    entered={entered}
                    paused={paused || fullPage}
                    talk={talk}
                    onTalk={() => setTalk(true)}
                    onFallback={onFallback}
                  />
                </Suspense>
              ) : (
                <>
                  <img
                    className={s["wl-figure__image"]}
                    src={shipImage}
                    alt="Киль. Два члена экипажа в пилотной кабине."
                    decoding="async"
                  />
                  <EngineEffects paused={paused || fullPage} />
                </>
              )}
              <Hud />
            </div>
            <figcaption className={s["wl-caption"]}>
              <span className={s["wl-caption__label"]}>
                {phase.kind === "ready" ? phase.name : "Киль"}
              </span>
              <span className={s["wl-caption__module"]}>
                {fallback ? "Обзорный режим" : "Пилотный модуль"}
              </span>
            </figcaption>
          </figure>
        </section>

        <section className={s["wl-panel"]} aria-live="polite" aria-busy={busy}>
          {phase.kind === "loading" && (
            <div className={s["wl-state"]} role="status">
              <Head title="Начало работы" />
              <div className={s["wl-skeleton"]} aria-hidden="true">
                <span className={s["wl-skeleton__line"]} />
                <span className={`${s["wl-skeleton__line"]} ${s["wl-skeleton__line--short"]}`} />
              </div>
              <p className={s["wl-note"]}>Запрашиваем данные у верфи…</p>
            </div>
          )}

          {phase.kind === "error" && (
            <div className={s["wl-state"]}>
              <Head title="Начало работы" />
              <p className={s["wl-alert"]} role="alert">
                {phase.message}
              </p>
              <button type="button" className={s["wl-button"]} onClick={retry}>
                <span>Повторить</span>
              </button>
            </div>
          )}

          {phase.kind === "new" && (
            <form className={s["wl-form"]} onSubmit={onSubmit} noValidate>
              <Head title="Начало работы" />
              <p className={s["wl-lead"]}>
                Назовите корабль, чтобы зарегистрировать его на верфи.
              </p>
              <div className={s["wl-field"]}>
                <label className={s["wl-label"]} htmlFor="wl-name">
                  Название корабля
                </label>
                <input
                  id="wl-name"
                  className={s["wl-input"]}
                  type="text"
                  placeholder="Киль"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy}
                  aria-invalid={nameError ? true : undefined}
                  aria-describedby={
                    nameError ? "wl-name-error" : "wl-name-hint"
                  }
                />
                {nameError ? (
                  <p className={s["wl-error"]} id="wl-name-error">
                    {nameError}
                  </p>
                ) : (
                  <p className={s["wl-hint"]} id="wl-name-hint">
                    2–32 символа: буквы, цифры, пробел, дефис.
                  </p>
                )}
              </div>

              {submitError && (
                <div className={s["wl-alert"]} role="alert">
                  <p>{submitError.text}</p>
                  {submitError.retryable && (
                    <button
                      type="button"
                      className={s["wl-alert__action"]}
                      onClick={retry}
                    >
                      Проверить сохранение
                    </button>
                  )}
                </div>
              )}

              <button type="submit" className={s["wl-button"]} disabled={busy}>
                <span>{busy ? "Создаём корабль…" : "Создать корабль"}</span>
                {!busy && (
                  <Icon className={s["wl-button__icon"]!} size={20}>
                    <path d="M3.5 10h12M10.5 4.5 16 10l-5.5 5.5" />
                  </Icon>
                )}
              </button>
            </form>
          )}

          {phase.kind === "ready" && (
            <>
              {Officer && connection && (
                <div className={s["wl-dialog"]} data-host="welcome" data-stage={entered ? "onboard" : undefined} hidden={!talk}>
                  <Suspense
                    fallback={<div role="status">Устанавливаем связь…</div>}
                  >
                    <Officer
                      {...connection}
                      shipName={phase.name}
                      onScreen={setFullPage}
                      onClose={() => setTalk(false)}
                    />
                  </Suspense>
                </div>
              )}
              {!talk && (
                <div className={`${s["wl-state"]} ${s["wl-ready"]}`}>
                  <p className={s["wl-eyebrow"]}>Командный пункт</p>
                  <h1 className={s["wl-title"]}>{phase.name}</h1>
                  {connection && (
                    <button
                      type="button"
                      className={s["wl-button"]}
                      onClick={() => setTalk(true)}
                    >
                      Связь с Мирой <span aria-hidden="true">↗</span>
                    </button>
                  )}
                </div>
              )}
            </>
          )}
        </section>
      </main>
    </div>
  );
}
