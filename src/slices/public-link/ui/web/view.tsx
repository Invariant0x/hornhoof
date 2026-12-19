import { tr } from "./labels";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Globe, Copy, Check, Power, RefreshCw } from "lucide-react";
import type { Feature } from "@contract";
import { Badge, Button, Field, Notice } from "#controls";
import { api, ApiError } from "#api";
import styles from "./link.module.css";

const endpoint = "/api/workspace/public-link";
const states = {
  configured: tr("Назначен"),
  active: tr("Включён"),
  off: tr("Выключен"),
  saved: tr("Остановлен"),
  lost: tr("Связь потеряна"),
  unavailable: tr("Недоступен"),
};
export type Link = { state: keyof typeof states; url?: string; name?: string; message?: string };
type Props = Partial<Feature> & { onUrl?: (url?: string) => void };
type Action = "open" | "restore" | "disable";

export function validName(name: string) {
  return /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(name) && !name.includes("--");
}

function errorMessage(e: unknown) {
  return e instanceof ApiError ? e.message : tr("Не удалось проверить внешний доступ. Повторите попытку.");
}

function Address({ url }: { url: string }) {
  const [copied, setCopied] = useState(false);
  const [manual, show] = useState(false);
  const row = useRef<HTMLDivElement>(null);
  async function copy() {
    try {
      await navigator.clipboard.writeText(url);
      show(false);
      setCopied(true);
    } catch {
      const field = row.current?.querySelector("input");
      field?.focus();
      field?.select();
      show(true);
    }
  }
  return (
    <>
      <div className={styles.address} ref={row}>
        <Field label={tr("Адрес входа")} readOnly value={url} onFocus={(e) => e.currentTarget.select()} />
        <Button onClick={copy} title={tr("Скопировать адрес")} aria-label={tr("Скопировать адрес")}>
          {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
        </Button>
      </div>
      <Notice>
        {manual ? tr("Скопируйте выделенный адрес вручную.") : copied ? tr("Адрес скопирован") : ""}
      </Notice>
    </>
  );
}

export function Panel({
  link,
  busy,
  issue,
  submit,
  refresh,
}: {
  link?: Link;
  busy: boolean;
  issue: string;
  submit: (action: Action, name?: string) => void;
  refresh: () => void;
}) {
  const [confirm, ask] = useState(false);
  const [name, type] = useState("");
  const [invalid, mark] = useState(false);
  function enable(e: FormEvent) {
    e.preventDefault();
    if (!validName(name)) {
      mark(true);
      return;
    }
    submit("open", name);
  }
  return (
    <section className={styles.link} aria-labelledby="external-heading" aria-busy={busy}>
      <div className={styles.header}>
        <h2 id="external-heading">
          <Globe aria-hidden />
          {tr("Внешний доступ")}
        </h2>
        {link && <Badge>{states[link.state]}</Badge>}
      </div>
      {!link && !issue && <Notice>{tr("Проверяем адрес…")}</Notice>}
      {link?.state === "off" && (
        <form method="post" onSubmit={enable} className={styles.form}>
          <p>{tr("Подключите адрес Hornhoof для входа в команду из другой сети.")}</p>
          <div className={styles.domain}>
            <Field
              label={tr("Имя адреса")}
              placeholder="my-team"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              required
              maxLength={63}
              value={name}
              aria-invalid={invalid}
              onChange={(e) => {
                type(e.target.value.trim().toLowerCase());
                mark(false);
              }}
              disabled={busy}
            />
            <span>.hornhoof.org</span>
          </div>
          <Notice error>
            {invalid ? tr("Используйте латинские буквы, цифры и одиночные дефисы внутри имени.") : ""}
          </Notice>
          <Button type="submit" variant="primary" disabled={busy}>
            <Power aria-hidden />
            {busy ? tr("Подключаем…") : tr("Подключить")}
          </Button>
        </form>
      )}
      {link?.state === "configured" && <p>{tr("Адрес назначен администратором сервера.")}</p>}
      {link?.state === "active" && (
        <p>{tr("Для приглашений используется этот адрес. Вход по почте и паролю.")}</p>
      )}
      {link?.url && <Address key={link.url} url={link.url} />}
      {link?.state === "saved" && (
        <p>
          {tr("Имя")} <b>{link.name}.hornhoof.org</b> {tr("сохранено. Внешний вход закрыт.")}
        </p>
      )}
      {link?.state === "lost" && (
        <p>
          {tr("Имя")} <b>{link.name}.hornhoof.org</b>{" "}
          {tr("Связь потеряна. Внешний вход закрыт. Нажмите «Восстановить».")}
        </p>
      )}
      <Notice error>{issue || link?.message || ""}</Notice>
      {(link?.state === "active" || link?.state === "saved" || link?.state === "lost") &&
        (confirm ? (
          <>
            <p className={styles.warning}>
              {tr("При отключении ссылки перестанут работать. Имя сможет занять другая команда.")}
            </p>
            <div className={styles.buttons}>
              <Button variant="ghost" disabled={busy} onClick={() => ask(false)}>
                {tr("Отмена")}
              </Button>
              <Button
                variant="danger"
                disabled={busy}
                onClick={() => {
                  ask(false);
                  submit("disable");
                }}
              >
                {tr("Освободить адрес")}
              </Button>
            </div>
          </>
        ) : (
          <div className={styles.buttons}>
            {(link.state === "saved" || link.state === "lost") && (
              <Button variant="primary" disabled={busy || !!link.message} onClick={() => submit("restore")}>
                <RefreshCw aria-hidden />
                {tr("Восстановить")}
              </Button>
            )}
            <Button disabled={busy} onClick={() => ask(true)}>
              <Power aria-hidden />
              {link.state === "active" ? tr("Отключить") : tr("Освободить")}
            </Button>
          </div>
        ))}
      {((!link && issue) || link?.state === "unavailable") && (
        <Button disabled={busy} onClick={refresh}>
          <RefreshCw aria-hidden />
          {tr("Проверить снова")}
        </Button>
      )}
    </section>
  );
}

export default function View({ onUrl }: Props) {
  const [link, setLink] = useState<Link>();
  const [busy, wait] = useState(false);
  const [issue, fail] = useState("");
  const latest = useRef(onUrl);
  latest.current = onUrl;
  const revision = useRef(0);

  const load = useCallback(async (action?: Action, name?: string) => {
    const request = ++revision.current;
    const active = () => request === revision.current;
    function apply(next?: Link) {
      if (!active()) return;
      setLink(next);
      latest.current?.(next?.url);
    }
    if (action) {
      wait(true);
      if (action === "disable") latest.current?.();
    }
    fail("");
    try {
      const path = action === "restore" ? endpoint + "/restore" : endpoint;
      const params =
        action === "disable"
          ? { method: "DELETE" }
          : action
            ? { method: "POST", body: JSON.stringify(action === "open" ? { name } : {}) }
            : {};
      apply(await api<Link>(path, params));
    } catch (e) {
      if (!active()) return;
      fail(errorMessage(e));
      // A failed start may have saved the reservation. Re-read only this
      // installation; never silently reissue a remote registration.
      if (action) apply(await api<Link>(endpoint).catch(() => undefined));
      else apply();
    } finally {
      if (active()) wait(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      revision.current++;
    };
  }, [load]);
  useEffect(() => {
    if (link?.state !== "active" || busy) return;
    const refresh = () => {
      if (!document.hidden) void load();
    };
    const id = window.setInterval(refresh, 20000);
    window.addEventListener("focus", refresh);
    return () => {
      window.clearInterval(id);
      window.removeEventListener("focus", refresh);
    };
  }, [link?.state, busy, load]);

  return (
    <Panel
      key={link?.state}
      link={link}
      busy={busy}
      issue={issue}
      submit={(action, name) => void load(action, name)}
      refresh={() => void load()}
    />
  );
}
