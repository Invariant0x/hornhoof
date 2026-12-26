import { tr } from "./labels";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Globe, Pencil } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Card, CopyButton, Field, FieldRow, Loading, Notice } from "#controls";
import { api, ApiError } from "#api";
import styles from "./link.module.css";

const endpoint = "/api/shared/public-link";
export type Link = { state: "configured" | "active"; url: string; open: boolean };
type Props = Partial<Feature> & { onUrl?: (url?: string) => void };

const restore = () => api<Link>(endpoint + "/restore", { method: "POST", body: "{}" });

/** Takes the address if the ship has none and returns once it opens: what every action that needs it calls. */
export async function ensureAddress() {
  for (let asked = 0; ; asked++) {
    const link = await restore();
    if (link.open) return link;
    if (asked === 30) throw new Error("the address is not open");
    await new Promise((later) => setTimeout(later, 3000));
  }
}

export function validName(name: string) {
  return /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(name) && !name.includes("--");
}

function errorMessage(e: unknown) {
  return e instanceof ApiError ? e.message : tr("Не удалось проверить внешний доступ. Повторите попытку.");
}

function Address({ url }: { url: string }) {
  const [copied, set] = useState<boolean>();
  return (
    <>
      <FieldRow className={styles.address}>
        <Field label={tr("Адрес входа")} readOnly value={url} onFocus={(e) => e.currentTarget.select()} />
        <CopyButton value={url} title={tr("Скопировать адрес")} aria-label={tr("Скопировать адрес")}
          onResult={(ok, button) => {
            set(ok);
            const field = ok ? undefined : button.parentElement?.querySelector("input");
            field?.focus();
            field?.select();
          }} />
      </FieldRow>
      <Notice>{copied === false ? tr("Скопируйте выделенный адрес вручную.") : copied ? tr("Адрес скопирован") : ""}</Notice>
    </>
  );
}

export function Panel({ link, busy, issue, submit, refresh, take }: {
  /** `null`: the ship has no address yet. */
  link?: Link | null;
  busy: boolean;
  issue: string;
  submit: (name: string) => Promise<boolean>;
  refresh: () => void;
  take: () => void;
}) {
  const [name, edit] = useState<string>();
  const [invalid, mark] = useState(false);
  function rename(event: FormEvent) {
    event.preventDefault();
    if (busy || name === undefined) return;
    if (!validName(name)) return mark(true);
    void submit(name).then((ok) => { if (ok) edit(undefined); });
  }
  return (
    <Card
      className={styles.link}
      aria-labelledby="external-heading"
      aria-busy={busy}
      headingId="external-heading"
      icon={<Globe aria-hidden />}
      heading={tr("Адрес проекта")}
      action={link && link.state !== "configured" && name === undefined && (
        <Button variant="ghost" onClick={() => edit(new URL(link.url).hostname.split(".")[0])}>
          <Pencil />{tr("Изменить")}
        </Button>
      )}
    >
      {name !== undefined ? (
        <form onSubmit={rename} className={styles.form}>
          <div className={styles.domain}>
            <Field label={tr("Имя адреса")} autoComplete="off" autoCapitalize="none" required maxLength={63}
              value={name} aria-invalid={invalid} disabled={busy} autoFocus
              onChange={(e) => { edit(e.target.value.trim().toLowerCase()); mark(false); }} />
            <span>.hornhoof.org</span>
          </div>
          {invalid && <Notice error>{tr("Используйте латинские буквы, цифры и одиночные дефисы внутри имени.")}</Notice>}
          <div className={styles.buttons}>
            <Button type="submit" variant="primary" disabled={busy}>{busy ? tr("Сохраняем…") : tr("Сохранить")}</Button>
            <Button type="button" variant="ghost" disabled={busy} onClick={() => { edit(undefined); mark(false); refresh(); }}>{tr("Отмена")}</Button>
          </div>
        </form>
      ) : link ? (
        <>
          <Address key={link.url} url={link.url} />
          {!link.open && <Notice>{tr("Адрес ещё не открыт.")}</Notice>}
        </>
      ) : link === null ? (
        <Button variant="primary" disabled={busy} onClick={take}>{tr("Получить адрес")}</Button>
      ) : <Loading text={tr("Проверяем адрес…")} error={issue} onRetry={refresh} />}
      {link !== undefined && issue && <Notice error>{issue}</Notice>}
    </Card>
  );
}

type Ask = { name?: string; take?: boolean; quiet?: boolean };

export default function View({ onUrl }: Props) {
  const [link, setLink] = useState<Link | null>();
  const [busy, wait] = useState(false);
  const [issue, fail] = useState("");
  const revision = useRef(0);
  const load = useCallback(async ({ name, take, quiet }: Ask = {}) => {
    const request = ++revision.current;
    if (!quiet) {
      wait(true);
      fail("");
    }
    try {
      const has = take || name !== undefined || (await api<{ taken: boolean }>(endpoint)).taken;
      const next = !has ? null : name === undefined ? await restore()
        : await api<Link>(endpoint, { method: "POST", body: JSON.stringify({ name }) });
      if (request !== revision.current) return false;
      setLink(next);
      if (next) onUrl?.(next.url);
      return true;
    } catch (e) {
      if (request === revision.current && !quiet) fail(errorMessage(e));
      return false;
    } finally {
      if (request === revision.current) wait(false);
    }
  }, [onUrl]);
  useEffect(() => {
    void load();
    return () => { revision.current++; };
  }, [load]);
  // Another action may take the address, and its certificate comes a little later: look until it opens.
  useEffect(() => {
    if (busy || link === undefined || link?.open) return;
    // The next look comes after the answer to the last one: a slow answer is not overtaken.
    let over = false;
    let timer: ReturnType<typeof setTimeout>;
    const again = () => {
      timer = setTimeout(() => void load({ quiet: true }).then(() => { if (!over) again(); }), 3000);
    };
    again();
    return () => { over = true; clearTimeout(timer); };
  }, [busy, link, load]);
  return <Panel link={link} busy={busy} issue={issue} submit={(name) => load({ name })}
    refresh={() => void load()} take={() => void load({ take: true })} />;
}
