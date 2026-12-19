import {
  Fragment,
  useCallback,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { CardTabs } from "./CardTabs";
import ProviderLink from "./ProviderLink";
import { api } from "#api";
import s from "./subscriptions.module.css";

import {
  canCreateProfile,
  matchesKind,
  request,
  endpoint as localBase,
  chatAt,
  type Catalog,
  type Kind,
  type Profile,
} from "./client";
type Tab = "people" | "usage" | "machines" | "settings";
const providers = {
  plan:"Codex",kimi:"Kimi",antigravity:"Antigravity",custom_api:"API",local_model:"Local model",glm:"GLM",
  claude: "Claude",
  api: "OpenAI API",
} as const;
type Win = { minutes: number; percent: number; reset: number | null };

const KIND: Record<Kind, string> = {
  ...providers,plan: "Подписка ChatGPT",
  claude: "Claude",
  api: "OpenAI API",
};
const PROBE = "Ответь одним словом ОК";

const msg = (e: unknown, fallback = "Неизвестная ошибка") =>
  e instanceof Error && e.message ? e.message : fallback;

const usage = (p: Profile) =>
  p.limit === 0 ? `${p.calls} / без ограничений` : `${p.calls} / ${p.limit}`;
const exhausted = (p: Profile) => p.limit > 0 && p.calls >= p.limit;
const windowLabel = (m: number) =>
  m % 1440 === 0 ? `${m / 1440} д` : m % 60 === 0 ? `${m / 60} ч` : `${m} мин`;
const resetAt = (r: number) =>
  new Date(r < 1e12 ? r * 1000 : r).toLocaleString("ru-RU");

export default function Subscriptions({
  endpoint,
  status,
  busy,
  waiting,
  device,
  onBack,
  onStart,
  onDisconnect,
  onRefresh,
}: {
  endpoint: string;
  status: string;
  busy: boolean;
  waiting: boolean;
  device: React.ReactNode;
  onBack: () => void;
  onStart: () => void;
  onDisconnect: () => void;
  onRefresh: () => Promise<void>;
}) {
  const [linkKind, showLink] = useState<Kind>();
  const [cat, setCat] = useState<Catalog | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [pending, setPending] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("people");
  const [names, setNames] = useState<Record<string, string>>({});
  const [limits, setLimits] = useState<Record<string, string>>({});
  const [rates, setRates] = useState<Win[] | null>(null);
  const [ratesError, setRatesError] = useState("");
  const locked = busy || waiting || pending !== "";
  const url = `${endpoint}/profiles`;
  const connected = status === "Подключено";
  const current = cat?.profiles.find((p) => p.id === cat.active);

  const load = useCallback(async () => {
    try {
      setCat(await request<Catalog>(url));
      setError("");
    } catch (e) {
      setError(msg(e, "Не удалось загрузить список подписок"));
    }
  }, [url]);

  useEffect(() => {
    void load();
  }, [load, status]);

  useEffect(() => {
    setRates(null);
    setRatesError("");
  }, [cat?.active, status, endpoint]);

  const run = async (
    label: string,
    body: Record<string, unknown>,
    after?: () => Promise<void> | void,
    fail?: string,
  ) => {
    if (locked) return;
    setPending(label);
    setError("");
    setNotice("");
    try {
      setCat(await request<Catalog>(url, body));
      if (after) await after();
    } catch (e) {
      setError(
        body.kind === "api"
          ? "Не удалось подключить OpenAI API. Проверьте ключ и доступ к серверу."
          : fail
            ? `${fail} ${msg(e)}`
            : msg(e),
      );
    } finally {
      setPending("");
    }
  };

  const select = (id: string) =>
    run(
      "select",
      { action: "select", id },
      async () => {
        await onRefresh();
        setNotice("Мира переключена. Видимый чат очищен.");
      },
      cat?.profiles.find((p) => p.id === id)?.kind === "api"
        ? "Доступ к этому API отозван. Добавьте новое API-подключение."
        : undefined,
    );

  const remove = (p: Profile) => {
    if (endpoint !== localBase) return;
    if (
      !window.confirm(
        `Удалить запись «${p.name}»? Локальная папка входа будет удалена.`,
      )
    )
      return;
    void run("delete", { action: "delete", id: p.id }, async () => {
      setOpen(null);
      await onRefresh();
    });
  };

  const rename = (p: Profile) => {
    const name = (names[p.id] ?? p.name).trim();
    if (!name) {
      setError("Название не может быть пустым");
      return;
    }
    void run("rename", { action: "rename", id: p.id, name }, () =>
      setNotice("Название сохранено"),
    );
  };

  const saveLimit = (p: Profile) => {
    const value = Number(limits[p.id] ?? String(p.limit));
    if (!Number.isInteger(value) || value < 0) {
      setError("Лимит должен быть целым числом не меньше 0");
      return;
    }
    void run("limit", { action: "limit", id: p.id, limit: value }, () =>
      setNotice("Недельный лимит сохранён"),
    );
  };

  const probe = async () => {
    if (locked) return;
    if (
      !window.confirm(
        "Проверка отправит настоящий запрос модели и спишет 1 вызов недельного лимита. Продолжить?",
      )
    )
      return;
    setPending("test");
    setError("");
    setNotice("");
    try {
      const reply = await chatAt(endpoint, cat?.active ?? "", PROBE);
      setNotice("Связь есть. Ответ модели: " + reply);
      await load();
    } catch (e) {
      setError(msg(e, "Проверка не удалась"));
    } finally {
      setPending("");
    }
  };

  const fetchRates = async () => {
    if (locked || !current || current.kind === "api" || !connected) return;
    setPending("rates");
    setRates(null);
    setRatesError("");
    try {
      const d = await api<{ windows?: Win[] }>(`${endpoint}/rates`, {
        headers: { "X-Hornhoof-Profile": current.id },
      });
      const ok =
        Array.isArray(d.windows) &&
        d.windows.every(
          (w) =>
            w !== null &&
            typeof w === "object" &&
            Number.isFinite(w.minutes) &&
            Number.isFinite(w.percent) &&
            (w.reset === null || Number.isFinite(w.reset)),
        );
      if (!ok) throw new Error("Сервер вернул лимиты в неверном формате");
      setRates(d.windows ?? []);
    } catch (e) {
      setRatesError(msg(e, "Не удалось получить лимиты ChatGPT"));
    } finally {
      setPending("");
    }
  };

  const detail = (p: Profile, active: boolean): ReactNode => {
    if (tab === "people")
      return (
        <div className={s["hh-subs-pane"]}>
          <p>
            Владелец: <strong>Капитан</strong>
          </p>
          {active ? (
            <p>
              {connected
                ? "Мира, старпом, работает через эту запись."
                : "Мира назначена."}
            </p>
          ) : (
            <button
              className={s["btn"]}
              disabled={locked}
              onClick={() => void select(p.id)}
            >
              Назначить Миру
            </button>
          )}
        </div>
      );
    if (tab === "usage")
      return (
        <div className={s["hh-subs-pane"]}>
          <p>
            Локальный недельный лимит, вызовов: {usage(p)}. Сброс:{" "}
            {new Date((p.week + 1) * 604800000).toLocaleDateString("ru-RU")}
          </p>
          {exhausted(p) && (
            <p className={s["hh-subs-warn"]}>
              Недельный лимит исчерпан — чат с этой записью заблокирован.
            </p>
          )}
          <p className={s["muted"]}>Вызов списывается до ответа модели.</p>
          {p.kind !== "api" && active && connected && (
            <section aria-labelledby="hh-rates-h">
              <h3 id="hh-rates-h">Лимиты {KIND[p.kind]}</h3>
              <p className={s["muted"]}>
                {p.kind === "claude"
                  ? "Данные из недавних ответов Claude."
                  : "Данные об использовании подписки ChatGPT."}
              </p>
              <button
                className={`${s["btn"]} ${s["ghost"]}`}
                disabled={locked}
                onClick={() => void fetchRates()}
              >
                Показать лимиты
              </button>
              {ratesError && (
                <p role="alert" className={s["hh-subs-error"]}>
                  {ratesError}
                </p>
              )}
              {rates &&
                (rates.length === 0 ? (
                  <p className={s["muted"]}>Сервер не вернул окон лимитов.</p>
                ) : (
                  <ul>
                    {rates.map((w, i) => (
                      <li key={`${w.minutes}-${i}`}>
                        <span>
                          Окно {windowLabel(w.minutes)}: {w.percent}%
                        </span>{" "}
                        <meter
                          min={0}
                          max={100}
                          value={Math.min(100, Math.max(0, w.percent))}
                          aria-label={`Лимит ${KIND[p.kind]}, окно ${windowLabel(w.minutes)}: ${w.percent}%`}
                        >
                          {w.percent}%
                        </meter>
                        <br />
                        <span className={s["muted"]}>
                          {w.reset === null
                            ? "Время сброса не указано"
                            : `Сброс: ${resetAt(w.reset)}`}
                        </span>
                      </li>
                    ))}
                  </ul>
                ))}
            </section>
          )}
        </div>
      );
    if (tab === "machines")
      return (
        <div className={s["hh-subs-pane"]}>
          <p>Локальный Docker — этот компьютер</p>
          <p className={s["muted"]}>
            Данные входа хранятся только в отдельной папке CODEX_HOME этой
            записи.
          </p>
        </div>
      );
    return (
      <div className={`${s["hh-subs-pane"]} ${s["hh-subs-settings"]}`}>
        <label>
          Название
          <input
            value={names[p.id] ?? p.name}
            disabled={locked}
            onChange={(e) => setNames({ ...names, [p.id]: e.target.value })}
          />
        </label>
        <button
          className={`${s["btn"]} ${s["ghost"]}`}
          disabled={locked}
          onClick={() => rename(p)}
        >
          Переименовать
        </button>
        <label>
          Лимит вызовов в неделю (0 — без ограничений)
          <input
            type="number"
            min={0}
            step={1}
            value={limits[p.id] ?? String(p.limit)}
            disabled={locked}
            onChange={(e) => setLimits({ ...limits, [p.id]: e.target.value })}
          />
        </label>
        <button
          className={`${s["btn"]} ${s["ghost"]}`}
          disabled={locked}
          onClick={() => saveLimit(p)}
        >
          Сохранить лимит
        </button>
        {active && (
          <button
            className={`${s["btn"]} ${s["ghost"]}`}
            disabled={locked || !connected}
            onClick={() => void probe()}
          >
            Проверить связь (−1 вызов)
          </button>
        )}
        {active && (
          <button
            className={`${s["btn"]} ${s["ghost"]}`}
            disabled={locked || !connected}
            onClick={onDisconnect}
          >
            Отключить вход
          </button>
        )}
        {endpoint === localBase && p.id !== "main" && (
          <button
            className={`${s["btn"]} ${s["danger"]}`}
            disabled={locked}
            onClick={() => remove(p)}
          >
            Удалить запись
          </button>
        )}
      </div>
    );
  };

  const profiles = cat?.profiles ?? [];
  if (linkKind) {
    const close = () => {
      showLink(undefined);
      void load();
      void onRefresh();
    };
    return (
      <ProviderLink
        provider={providers[linkKind]}
        endpoint={endpoint}
        name={current?.kind === linkKind ? current.name : providers[linkKind]}
        onConnected={close}
        onCancel={close}
      />
    );
  }

  return (
    <section
      className={s["hh-subs"]}
      aria-labelledby="hh-subs-heading"
      aria-busy={pending !== "" || busy}
    >
      <div className={s["hh-subs-head"]}>
        <button
          className={`${s["btn"]} ${s["ghost"]}`}
          onClick={onBack}
          disabled={pending !== ""}
        >
          ← На мостик
        </button>
        <div>
          <h1 id="hh-subs-heading">Подписки и API</h1>

          <p className={s["hh-subs-status"]} role="status">
            Вход: {status || "неизвестно"}
          </p>
        </div>
        <div className={s["head-actions"]}>
          {cat &&
            (["claude","plan","kimi","glm","antigravity","custom_api","local_model"] as const)
              .filter((kind) => canCreateProfile(endpoint, cat, kind) || profiles.some((p) => matchesKind(kind, p.kind)))
              .map((kind) => (
                <button key={kind} className={`${s["btn"]} ${s["ghost"]}`} disabled={locked}
                  onClick={()=>showLink(kind)}>{providers[kind]}</button>
              ))}
        </div>
      </div>

      <p className={s["hh-subs-billing"]}>
        OpenAI API оплачивается отдельно от подписки ChatGPT.
      </p>
      {error && (
        <div role="alert" className={s["hh-subs-error"]}>
          <p>{error}</p>
          {!cat && (
            <button className={s["btn"]} onClick={() => void load()}>
              Повторить
            </button>
          )}
        </div>
      )}
      {notice && (
        <p role="status" className={s["hh-subs-notice"]}>
          {notice}
        </p>
      )}
      {pending && (
        <p role="status" className={s["busy"]}>
          Выполняется…
        </p>
      )}
      {waiting && <div className={`${s["hh-subs-device"]} ${s["panel"]}`}>{device}</div>}

      {cat && (
        <>
          {(current?.kind === "plan" ||
            (!profiles.length && endpoint === localBase)) &&
            status === "Не подключено" &&
            !waiting && (
              <div className="hh-subs-login">
                <button
                  className={s["btn"]}
                  disabled={locked}
                  onClick={() => onStart()}
                >
                  Войти через ChatGPT
                </button>
              </div>
            )}
          <label className={s["hh-subs-assign"]}>
            Мира работает через:
            <select
              value={cat.active}
              disabled={locked}
              onChange={(e) => void select(e.target.value)}
            >
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} · {KIND[p.kind]}
                </option>
              ))}
            </select>
          </label>
          <table className={s["hh-subs-table"]}>
            <thead>
              <tr>
                <th>Запись</th>
                <th>Вид</th>
                <th>Вызовы за неделю</th>
                <th>Статус</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {profiles.map((p) => {
                const active = p.id === cat.active;
                const expanded = open === p.id;
                return (
                  <Fragment key={p.id}>
                    <tr className={active ? s["is-active"] : undefined}>
                      <td>{p.name}</td>
                      <td>{KIND[p.kind]}</td>
                      <td>{usage(p)}</td>
                      <td>
                        {active
                          ? connected
                            ? "Активна"
                            : "Требуется вход"
                          : "В резерве"}
                        {exhausted(p) ? " · лимит исчерпан" : ""}
                      </td>
                      <td>
                        <button
                          className={`${s["btn"]} ${s["ghost"]}`}
                          aria-expanded={expanded}
                          onClick={() => {
                            setOpen(expanded ? null : p.id);
                            setTab("people");
                          }}
                        >
                          {expanded ? "Свернуть" : "Подробнее"}
                        </button>
                      </td>
                    </tr>
                    {expanded && (
                      <tr className={s["hh-subs-detail"]}>
                        <td colSpan={5}>
                          <CardTabs<Tab>
                            label={`Запись «${p.name}»`}
                            open={tab}
                            onOpen={setTab}
                            marked={(n) => `${n}, требует внимания`}
                            tabs={[
                              {
                                key: "people",
                                name: "Люди",
                                count: active ? 2 : 1,
                              },
                              {
                                key: "usage",
                                name: "Расход",
                                mark: exhausted(p),
                              },
                              { key: "machines", name: "Машины", count: 1 },
                              { key: "settings", name: "Настройки" },
                            ]}
                          >
                            {detail(p, active)}
                          </CardTabs>
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
        </>
      )}
      {!cat && !error && <p role="status">Загрузка…</p>}
    </section>
  );
}
