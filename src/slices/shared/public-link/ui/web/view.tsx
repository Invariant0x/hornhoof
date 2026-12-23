import { tr } from "./labels";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Globe, Copy, Check, Pencil, RefreshCw } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Card, Field, FieldRow, Notice } from "#controls";
import { api, ApiError } from "#api";
import styles from "./link.module.css";

const endpoint = "/api/shared/public-link";
export type Link = { state: "configured" | "active" | "off" | "saved" | "lost" | "unavailable"; url?: string; name?: string; message?: string };
type Props = Partial<Feature> & { onUrl?: (url?: string) => void };

export function ensureAddress() {
  return api<Link>(endpoint + "/restore", { method: "POST", body: "{}" });
}

export function validName(name: string) {
  return /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(name) && !name.includes("--");
}

function errorMessage(e: unknown) {
  return e instanceof ApiError ? e.message : tr("Не удалось проверить внешний доступ. Повторите попытку.");
}

function Address({ url }: { url: string }) {
  const [copied, setCopied] = useState(false);
  const [manual, show] = useState(false);
  async function copy(button: HTMLButtonElement) {
    try {
      await navigator.clipboard.writeText(url);
      show(false);
      setCopied(true);
    } catch {
      const field = button.parentElement?.querySelector("input");
      field?.focus();
      field?.select();
      show(true);
    }
  }
  return (
    <>
      <FieldRow className={styles.address}>
        <Field label={tr("Адрес входа")} readOnly value={url} onFocus={(e) => e.currentTarget.select()} />
        <Button onClick={(e) => void copy(e.currentTarget)} title={tr("Скопировать адрес")} aria-label={tr("Скопировать адрес")}>
          {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
        </Button>
      </FieldRow>
      <Notice>
        {manual ? tr("Скопируйте выделенный адрес вручную.") : copied ? tr("Адрес скопирован") : ""}
      </Notice>
    </>
  );
}

export function Panel({ link, busy, issue, submit, refresh }: {
  link?: Link;
  busy: boolean;
  issue: string;
  submit: (name: string) => Promise<boolean>;
  refresh: () => void;
}) {
  const [name, edit] = useState<string>();
  const [invalid, mark] = useState(false);
  function rename(event: FormEvent) {
    event.preventDefault();
    if (busy || name === undefined) return;
    if (!validName(name)) return mark(true);
    void submit(name).then((ok) => { if (ok) edit(undefined); });
  }
  const error = issue || link?.message;
  return (
    <Card
      className={styles.link}
      aria-labelledby="external-heading"
      aria-busy={busy}
      headingId="external-heading"
      icon={<Globe aria-hidden />}
      heading={tr("Адрес проекта")}
      action={link?.url && link.state !== "configured" && name === undefined && (
        <Button variant="ghost" onClick={() => edit(new URL(link.url!).hostname.split(".")[0])}>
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
      ) : link?.url ? (
        <Address key={link.url} url={link.url} />
      ) : !error && <p role="status">{tr("Проверяем адрес…")}</p>}
      {error && <Notice error>{tr(error)}</Notice>}
      {error && !link?.url && <Button disabled={busy} onClick={refresh}><RefreshCw/>{tr("Повторить")}</Button>}
    </Card>
  );
}

export default function View({ onUrl }: Props) {
  const [link, setLink] = useState<Link>();
  const [busy, wait] = useState(false);
  const [issue, fail] = useState("");
  const revision = useRef(0);
  const load = useCallback(async (name?: string) => {
    const request = ++revision.current;
    wait(true);
    fail("");
    try {
      const next = name === undefined ? await ensureAddress()
        : await api<Link>(endpoint, { method: "POST", body: JSON.stringify({ name }) });
      if (request !== revision.current) return false;
      setLink(next);
      onUrl?.(next.url);
      return true;
    } catch (e) {
      if (request === revision.current) fail(errorMessage(e));
      return false;
    } finally {
      if (request === revision.current) wait(false);
    }
  }, [onUrl]);
  useEffect(() => {
    void load();
    return () => { revision.current++; };
  }, [load]);
  return <Panel link={link} busy={busy} issue={issue} submit={load} refresh={() => void load()} />;
}
