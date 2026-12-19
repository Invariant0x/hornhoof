import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKey } from "react";
import { createPortal } from "react-dom";
import type { Feature } from "@contract";
import s from "./mira.module.css";
import portrait from "./assets/mira.png";
import Subscriptions from "./Subscriptions";
import { isVerificationUrl } from "./verification";

import {
  request,
  chatAt,
  maxMessage as MAX_LEN,
  pollDevice,
  type Msg,
  type Waiting,
  type Login,
} from "./client";

type Status = "offline" | "connected" | "unavailable";
const LABEL: Record<Status | "loading", string> = {
  loading: "Проверяем…",
  offline: "Не подключено",
  connected: "Подключено",
  unavailable: "Недоступно",
};

const msgOf = (e: unknown) =>
  e instanceof Error ? e.message : "Что-то пошло не так.";

export default function View({
  endpoint,
  shipName = "Киль",
  onClose,
  onScreen,
}: Feature & {
  shipName?: string;
  onClose?: () => void;
  onScreen?: (full: boolean) => void;
}) {
  const [status, setStatus] = useState<Status | "loading">("loading");
  const [login, setLogin] = useState<Waiting | null>(null);
  const [screen, setScreen] = useState<"chat" | "subs">("chat");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [copied, setCopied] = useState(false);
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [text, setText] = useState("");
  const [thinking, setThinking] = useState(false);
  const [profile, setProfile] = useState<string | null>(null);
  const [mismatch, setMismatch] = useState(false);
  const profSeq = useRef(0);
  const endRef = useRef<HTMLDivElement>(null);
  const epoch = useRef(0);
  const sendAc = useRef<AbortController | null>(null);
  const refreshAc = useRef<AbortController | null>(null);
  const screenCb = useRef(onScreen);
  screenCb.current = onScreen;
  const waiting = login !== null;

  const loadProfile = async (signal?: AbortSignal) => {
    const id = ++profSeq.current;
    setProfile(null);
    try {
      const p = await request<{ active?: unknown }>(
        endpoint + "/profiles",
        undefined,
        signal,
      );
      if (id !== profSeq.current || signal?.aborted) return;
      if (typeof p.active !== "string" || !p.active)
        throw new Error("Не удалось определить активный профиль.");
      setProfile(p.active);
    } catch (e) {
      if (id === profSeq.current && !signal?.aborted) setError(msgOf(e));
    }
  };

  const reset = () => {
    epoch.current++;
    sendAc.current?.abort();
    sendAc.current = null;
    setMismatch(false);
    setMsgs([]);
    setText("");
    setThinking(false);
  };

  useEffect(
    () => () => {
      sendAc.current?.abort();
      refreshAc.current?.abort();
    },
    [],
  );

  useEffect(() => {
    const ac = new AbortController();
    (async () => {
      try {
        let l!: Login;
        for (let i = 0; ; i++) {
          try {
            l = await request<Login>(endpoint + "/login", undefined, ac.signal);
            break;
          } catch (e) {
            if (
              ac.signal.aborted ||
              i >= 2 ||
              (e as { status?: number }).status !== 409
            )
              throw e;
            await new Promise((r) => setTimeout(r, 700));
          }
        }
        if (l.status === "waiting") {
          setLogin(l);
          setScreen("subs");
          setStatus("offline");
          return;
        }
        if (l.status === "connected") {
          setStatus("connected");
          setScreen("chat");
          return;
        }
      } catch {
        if (ac.signal.aborted) return;
      }
      try {
        const s = await request<{ status: Status }>(
          endpoint,
          undefined,
          ac.signal,
        );
        setStatus(s.status);
        if (s.status === "connected") setScreen("chat");
      } catch {
        if (!ac.signal.aborted) setStatus("unavailable");
      }
    })();
    return () => ac.abort();
  }, [endpoint]);

  useEffect(() => {
    if (!waiting) return;
    return pollDevice(
      endpoint,
      (login) => {
        setLogin(login.status === "waiting" ? login : null);
        if (login.status === "connected") {
          reset();
          setStatus("connected");
          setScreen("chat");
        } else if (login.status === "failed")
          setError("Не удалось войти. Попробуйте ещё раз.");
        else if (login.status === "offline") setStatus("offline");
      },
      (error) => {
        setLogin(null);
        setError(msgOf(error));
      },
    );
  }, [waiting, endpoint]);

  useEffect(() => {
    endRef.current?.scrollIntoView?.({ block: "end" });
  }, [msgs, thinking, screen]);

  useEffect(() => {
    screenCb.current?.(screen === "subs");
    return () => {
      if (screen === "subs") screenCb.current?.(false);
    };
  }, [screen]);

  useEffect(() => {
    if (screen !== "subs") return;
    const h = (e: KeyboardEvent) => {
      const t = e.target;
      if (e.key !== "Escape" || e.defaultPrevented || busy) return;
      if (
        t instanceof HTMLInputElement ||
        t instanceof HTMLTextAreaElement ||
        t instanceof HTMLSelectElement
      )
        return;
      if (confirm) setConfirm(false);
      else setScreen("chat");
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [screen, confirm, busy]);

  useEffect(() => {
    reset();
  }, [status, endpoint]);

  useEffect(() => {
    profSeq.current++;
    setProfile(null);
    if (status !== "connected") return;
    const ac = new AbortController();
    void loadProfile(ac.signal);
    return () => ac.abort();
  }, [status, endpoint]);

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await fn();
    } catch (e) {
      setError(msgOf(e));
    } finally {
      setBusy(false);
    }
  };
  const start = () =>
    run(async () => {
      const l = await request<Login>(endpoint + "/login", {});
      if (l.status === "connected") {
        reset();
        setStatus("connected");
        setScreen("chat");
        return;
      }
      if (l.status !== "waiting") throw new Error("Не удалось начать вход.");
      setLogin(l);
    });
  const stop = (path: "/cancel" | "/disconnect") =>
    run(async () => {
      await request(endpoint + path, {});
      setLogin(null);
      setStatus("offline");
      setConfirm(false);
      if (path === "/disconnect") reset();
    });
  const refresh = async () => {
    reset();
    refreshAc.current?.abort();
    const ac = new AbortController();
    refreshAc.current = ac;
    try {
      const s = await request<{ status: Status }>(endpoint, undefined, ac.signal);
      if (ac.signal.aborted) return;
      if (s.status === "connected" && connected) void loadProfile(ac.signal);
      setStatus(s.status);
    } catch {
      // Aborted on dispose or superseded by a newer refresh.
    } finally {
      if (refreshAc.current === ac) refreshAc.current = null;
    }
  };
  const copy = async () => {
    if (!login) return;
    try {
      await navigator.clipboard.writeText(login.code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      setError("Не удалось скопировать код. Выделите его вручную.");
    }
  };
  const send = async () => {
    const message = text.trim();
    if (!message || thinking || !profile || mismatch) return;
    if ([...message].length > MAX_LEN) {
      setError("Сообщение должно содержать не более 24 000 символов.");
      return;
    }
    const ep = epoch.current;
    const expectedProfile = profile;
    sendAc.current?.abort();
    const ac = new AbortController();
    sendAc.current = ac;
    setMsgs([...msgs, { role: "user", text: message }]);
    setText("");
    setThinking(true);
    setError("");
    try {
      const reply = await chatAt(
        endpoint,
        expectedProfile,
        message,
        msgs,
        undefined,
        ac.signal,
      );
      if (ep === epoch.current && !ac.signal.aborted)
        setMsgs((m) => [...m, { role: "assistant", text: reply }]);
    } catch (e) {
      if (ep === epoch.current && !ac.signal.aborted) {
        if ((e as { status?: number }).status === 409) {
          setMsgs((m) => m.slice(0, -1));
          setText(message);
          setMismatch(true);
        } else setError(msgOf(e));
      }
    } finally {
      if (sendAc.current === ac) sendAc.current = null;
      if (ep === epoch.current) setThinking(false);
    }
  };
  const onKey = (e: ReactKey<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
    }
  };

  const link = login && isVerificationUrl(login.url) ? login.url : null;
  const connected = status === "connected";
  const subsWaiting = waiting || confirm;

  const device = (
    <>
      {error && (
        <div className={s["mira-error"]} role="alert">
          <p>{error}</p>
          <button
            type="button"
            className={s["mira-btn"]}
            onClick={() => setError("")}
          >
            Скрыть ошибку
          </button>
        </div>
      )}
      {confirm && (
        <div
          className={s["mira-confirm"]}
          role="alertdialog"
          aria-labelledby="mira-confirm-text"
        >
          <p id="mira-confirm-text" className={s["mira-confirm-text"]}>
            Отключить подписку? История этого диалога будет очищена.
          </p>
          <button
            type="button"
            className={`${s["mira-btn"]} ${s["mira-danger"]}`}
            disabled={busy}
            onClick={() => stop("/disconnect")}
          >
            Да, отключить
          </button>
          <button
            type="button"
            className={s["mira-btn"]}
            disabled={busy}
            onClick={() => setConfirm(false)}
          >
            Оставить
          </button>
        </div>
      )}
      {login && (
        <div className={s["mira-device"]} aria-live="polite">
          <p className={s["mira-step"]}>
            1. Откройте страницу входа и введите код устройства.
          </p>
          {link ? (
            <a
              className={s["mira-link"]}
              href={link}
              target="_blank"
              rel="noopener noreferrer"
            >
              Открыть страницу входа
            </a>
          ) : (
            <>
              <button type="button" className={s["mira-btn"]} disabled>
                Открыть страницу входа
              </button>
              <p className={s["mira-note"]} role="alert">
                Адрес входа не прошёл проверку, поэтому я не открываю эту
                ссылку. Отмените вход и повторите, капитан.
              </p>
            </>
          )}
          <div className={s["mira-code-row"]}>
            <code className={s["mira-code"]}>{login.code}</code>
            <button type="button" className={s["mira-btn"]} onClick={copy}>
              {copied ? "Скопировано" : "Копировать код"}
            </button>
          </div>
          <p className={s["mira-step"]}>2. Ждём подтверждения…</p>
          <button
            type="button"
            className={s["mira-btn"]}
            disabled={busy}
            onClick={() => stop("/cancel")}
          >
            Отменить
          </button>
        </div>
      )}
    </>
  );

  const subsPage =
    screen === "subs" && typeof document !== "undefined"
      ? createPortal(
          <div
            style={{
              position: "fixed",
              inset: 0,
              zIndex: 1000,
              overflow: "auto",
              background: "var(--bg, #0b1020)",
            }}
          >
            <Subscriptions
              endpoint={endpoint}
              status={LABEL[status]}
              busy={busy}
              waiting={subsWaiting || Boolean(error)}
              device={device}
              onBack={() => {
                setConfirm(false);
                setScreen("chat");
              }}
              onStart={() => {
                void start();
              }}
              onDisconnect={() => setConfirm(true)}
              onRefresh={refresh}
            />
          </div>,
          document.body,
        )
      : null;

  return (
    <div
      className={connected ? s["mira-root"] : `${s["mira-root"]} ${s["mira-unlinked"]}`}
      style={{ width: "100%", height: "100%", minHeight: 0 }}
      aria-hidden={screen === "subs"}
    >
      <header className={s["mira-header"]}>
        <img
          className={s["mira-portrait"]}
          src={portrait}
          alt="Мира, старпом"
          width={56}
          height={56}
        />
        <div className={s["mira-id"]}>
          <h1 className={s["mira-name"]}>Мира</h1>
          <span className={s["mira-role"]}>Старпом</span>
        </div>
        <button
          type="button"
          className={`${s["mira-btn"]} ${s["mira-sub-btn"]}`}
          onClick={() => setScreen("subs")}
          aria-pressed={screen === "subs"}
        >
          Подписка
        </button>
        <button
          type="button"
          className={s["mira-close"]}
          onClick={onClose}
          aria-label="Закрыть"
        >
          ✕
        </button>
      </header>
      {error && screen === "chat" && (
        <p className={s["mira-error"]} role="alert">
          {error}
        </p>
      )}
      <main className={s["mira-body"]}>
        <section
          className={s["mira-chat"]}
          aria-label={`Чат с Мирой, борт «${shipName}»`}
        >
          <div className={s["mira-log"]} role="log" aria-live="polite">
            <div className={`${s["mira-bubble"]} ${s["mira-bubble-ai"]}`}>
              Добро пожаловать на борт, капитан! Я Мира, ваш старпом. Куда
              держим курс?
            </div>
            {!connected && (
              <div className={s["mira-gate"]}>
                <p className={s["mira-note"]}>
                  Чтобы я могла отвечать, подключите аккаунт или API-ключ
                  OpenAI.
                </p>
                <button
                  type="button"
                  className={`${s["mira-btn"]} ${s["mira-primary"]}`}
                  onClick={() => setScreen("subs")}
                >
                  Подключить подписку
                </button>
              </div>
            )}
            {msgs.map((m, i) => (
              <div
                key={i}
                className={
                  m.role === "user"
                    ? `${s["mira-bubble"]} ${s["mira-bubble-me"]}`
                    : `${s["mira-bubble"]} ${s["mira-bubble-ai"]}`
                }
              >
                {m.text}
              </div>
            ))}
            {thinking && (
              <div className={`${s["mira-bubble"]} ${s["mira-bubble-ai"]} ${s["mira-thinking"]}`}>
                Мира думает…
              </div>
            )}
            <div ref={endRef} />
          </div>
          {mismatch && (
            <div className={s["mira-error"]} role="alert">
              <p>
                Активный профиль изменился в другой вкладке, поэтому сообщение
                не отправлено, чтобы данные профилей не смешались. Перезагрузите
                страницу и отправьте сообщение заново.
              </p>
              <button
                type="button"
                className={`${s["mira-btn"]} ${s["mira-primary"]}`}
                onClick={() => window.location.reload()}
              >
                Перезагрузить страницу
              </button>
            </div>
          )}
          {connected && !profile && !mismatch && (
            <p className={s["mira-note"]}>
              Определяем активный профиль… Чат станет доступен после этого.{" "}
              <button
                type="button"
                className={s["mira-btn"]}
                onClick={() => void loadProfile()}
              >
                Повторить
              </button>
            </p>
          )}
          {connected && (
            <>
              <p className={s["mira-note"]}>
                Когда вы отправляете сообщение, оно уходит в OpenAI в рамках
                лимитов вашего аккаунта или API-ключа.
              </p>
              <form
                className={s["mira-form"]}
                onSubmit={(e) => {
                  e.preventDefault();
                  void send();
                }}
              >
                <textarea
                  className={s["mira-input"]}
                  rows={2}
                  value={text}
                  disabled={thinking || !profile || mismatch}
                  placeholder="Сообщение Мире… (Enter — отправить)"
                  aria-label="Сообщение"
                  onChange={(e) => setText(e.target.value)}
                  onKeyDown={onKey}
                />
                <button
                  type="submit"
                  className={`${s["mira-btn"]} ${s["mira-primary"]}`}
                  disabled={thinking || !profile || mismatch || !text.trim()}
                >
                  Отправить
                </button>
              </form>
            </>
          )}
        </section>
      </main>
      {subsPage}
    </div>
  );
}
