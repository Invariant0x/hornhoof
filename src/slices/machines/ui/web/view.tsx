import { useEffect, useRef, useState } from "react";
import { Check, Copy, Link2, Share2, Unlink, Cable } from "lucide-react";
import type { MachinesProps } from "@contract";
import { Button, Field, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import { ApiError } from "#api";
import { command, directory, type MachineDirectory } from "./client";
import { copy } from "./copy";
import css from "./machines.module.css";

type Tab = "pair" | "share" | "manage";
type Message = keyof typeof copy.en;
type Issued = { link: string; expiresAt: number };

function errorFor(e: unknown): Message {
  if (!(e instanceof ApiError)) return "failed";
  switch (e.status) {
    case 400:
      return "invalid";
    case 403:
      return "owner";
    case 409:
      return "conflict";
    case 429:
      return "limit";
    case 503:
      return "storage";
    default:
      return "failed";
  }
}

function useDirectory(onChange: MachinesProps["onChange"], expanded: boolean) {
  const [data, setData] = useState<MachineDirectory>();
  const [error, setError] = useState<Message>();
  const [version, refresh] = useState(0);
  const last = useRef("");
  const callback = useRef(onChange);
  useEffect(() => {
    callback.current = onChange;
  }, [onChange]);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let pending = false;
    async function read() {
      if (pending) return;
      pending = true;
      try {
        const next = await directory(signal);
        if (signal.aborted) return;
        setData(next);
        setError(next.ready ? undefined : "storage");
        const key = JSON.stringify(next.remotes);
        if (next.ready && key !== last.current) {
          last.current = key;
          callback.current?.(next.remotes);
        }
      } catch (e) {
        if (!signal.aborted) setError(e instanceof ApiError && e.status === 403 ? "owner" : "unavailable");
      } finally {
        pending = false;
      }
    }
    void read();
    const timer = window.setInterval(read, expanded ? 5000 : 20000);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [expanded, version]);
  return { data, error, refresh: () => refresh((v) => v + 1) };
}

export default function View({ local, publication, onChange }: MachinesProps) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const [panel, setPanel] = useState<Tab>();
  const { data, error, refresh } = useDirectory(onChange, !!panel);
  const [name, setName] = useState(local?.name || "Hornhoof");
  const [link, setLink] = useState("");
  const [issued, setIssued] = useState<Issued>();
  const [profiles, setProfiles] = useState<string[]>([]);
  const [allowNew, setAllowNew] = useState(false);
  const [allowLocalModels, setAllowLocalModels] = useState(false);
  const [consent, setConsent] = useState(false);
  const [target, setTarget] = useState("");
  const [confirm, setConfirm] = useState("");
  const [notice, setNotice] = useState<Message>();
  const [warning, setWarning] = useState<Message>();
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const connections = [
    ...(data?.remotes ?? []).map((m) => ({ ...m, side: "remote" as const })),
    ...(data?.peers ?? []).map((m) => ({ ...m, side: "peer" as const })),
  ].map((item) => ({ ...item, key: item.side + ":" + item.id }));
  const selected = connections.find((m) => m.key === target) ?? connections[0];
  const valid = profiles.filter((id) => data?.profiles?.some((p) => p.id === id));
  const disabled = busy || !!error || !data?.ready;
  const expiresAt = issued?.expiresAt ?? data?.expiresAt;
  const expiry = expiresAt
    ? new Date(expiresAt * 1000).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" })
    : "";

  useEffect(() => {
    if (data) setIssued((current) => (current?.expiresAt === data.expiresAt ? current : undefined));
  }, [data]);

  function open(next?: Tab) {
    setPanel(next === panel ? undefined : next);
    setWarning(undefined);
    setNotice(undefined);
    setConfirm("");
    setConsent(false);
    setLink("");
    setAllowNew(false);
    setAllowLocalModels(false);
    setProfiles([]);
  }
  async function run(action: () => Promise<void>) {
    if (running.current || disabled) return;
    running.current = true;
    setBusy(true);
    setWarning(undefined);
    setNotice(undefined);
    try {
      await action();
    } catch (e) {
      setWarning(errorFor(e));
    } finally {
      refresh();
      running.current = false;
      setBusy(false);
    }
  }
  async function copyLink() {
    if (!issued) return;
    try {
      await navigator.clipboard.writeText(issued.link);
      setNotice("copied");
      setWarning(undefined);
    } catch {
      setWarning("manual");
    }
  }
  const nameField = (
    <Field
      label={t.name}
      autoComplete="off"
      maxLength={64}
      required
      value={name}
      onChange={(e) => setName(e.target.value)}
    />
  );
  const pending = !!expiresAt;
  const canIssue = !!name.trim() && (valid.length > 0 || allowNew) && consent;
  return (
    <section className={css.panel} aria-label={t.manage}>
      <div className={css.row}>
        <Button
          variant={panel === "pair" ? "primary" : "secondary"}
          aria-expanded={panel === "pair"}
          disabled={busy}
          onClick={() => open("pair")}
        >
          <Link2 />
          {t.pair}
        </Button>
        <Button
          variant={panel === "share" ? "primary" : "secondary"}
          aria-expanded={panel === "share"}
          disabled={busy}
          onClick={() => open("share")}
        >
          <Share2 />
          {t.share}
        </Button>
        {selected && (
          <Button
            variant={panel === "manage" ? "secondary" : "ghost"}
            aria-expanded={panel === "manage"}
            disabled={busy}
            onClick={() => open("manage")}
          >
            <Cable />
            {t.manage} · {connections.length}
          </Button>
        )}
      </div>
      {panel === "pair" && (
        <form
          className={css.body}
          onSubmit={(e) => {
            e.preventDefault();
            void run(async () => {
              await command("pair", { link: link.trim(), name: name.trim() });
              open();
              setNotice("connected");
            });
          }}
        >
          <p>{t.hint}</p>
          <div className={css.fields}>
            {nameField}
            <Field
              label={t.paste}
              required
              spellCheck={false}
              autoComplete="off"
              maxLength={2048}
              placeholder="https://…/#machine=…"
              value={link}
              onChange={(e) => setLink(e.target.value)}
            />
            <Button type="submit" variant="primary" disabled={disabled || !name.trim() || !link.trim()}>
              {t.confirmPair}
            </Button>
          </div>
        </form>
      )}
      {panel === "share" && (
        <div className={css.body}>
          {publication}
          {!data?.origin ? (
            <p>{t.address}</p>
          ) : pending ? (
            <div className={css.body}>
              <p>
                {issued ? t.issued : t.pending}{" "}
                <strong>
                  {t.expires} {expiry}
                </strong>
              </p>
              <div className={css.row}>
                {issued && (
                  <>
                    <input
                      readOnly
                      aria-label={t.paste}
                      className={css.link}
                      value={issued.link}
                      onFocus={(e) => e.currentTarget.select()}
                    />
                    <Button onClick={copyLink}>
                      {notice === "copied" ? <Check /> : <Copy />}
                      {notice === "copied" ? t.copied : t.copy}
                    </Button>
                  </>
                )}
                <Button
                  variant="ghost"
                  disabled={disabled}
                  onClick={() =>
                    void run(async () => {
                      await command("cancel");
                      setIssued(undefined);
                    })
                  }
                >
                  {t.cancelLink}
                </Button>
              </div>
            </div>
          ) : (
            <form
              className={css.body}
              onSubmit={(e) => {
                e.preventDefault();
                if (canIssue)
                  void run(async () => {
                    const response = await command<Issued>("issue", {
                      name: name.trim(),
                      profiles: valid,
                      allowNew,
                      allowLocalModels: allowNew && allowLocalModels,
                      consent,
                    });
                    setIssued(response);
                    setConsent(false);
                    setAllowNew(false);
                    setAllowLocalModels(false);
                    setProfiles([]);
                  });
              }}
            >
              <div className={css.access}>
                {nameField}
                <fieldset className={css.profiles}>
                  <legend>{t.selected}</legend>
                  {data.profiles?.map((p) => (
                    <label key={p.id} className={css.choice}>
                      <input
                        type="checkbox"
                        checked={valid.includes(p.id)}
                        onChange={(e) => {
                          setProfiles(
                            e.target.checked ? [...valid, p.id] : valid.filter((id) => id !== p.id),
                          );
                          setConsent(false);
                        }}
                      />
                      <span>{p.name}</span>
                      <small>
                        {{
                          api: "OpenAI API",
                          plan: "Codex",
                          claude: "Claude",
                          kimi: "Kimi",
                          antigravity: "Antigravity",
                          glm: "GLM",
                          custom_api: "API",
                          local_model: t.localModel,
                        }[p.kind] ?? p.kind}
                      </small>
                    </label>
                  ))}
                  {!data.profiles && <p>{t.unavailable}</p>}
                </fieldset>
              </div>
              <label className={css.check}>
                <input
                  type="checkbox"
                  checked={allowNew}
                  onChange={(e) => {
                    setAllowNew(e.target.checked);
                    setAllowLocalModels(false);
                    setConsent(false);
                  }}
                />
                {t.newProfiles}
              </label>
              {allowNew && (
                <label className={css.check}>
                  <input
                    type="checkbox"
                    checked={allowLocalModels}
                    onChange={(e) => {
                      setAllowLocalModels(e.target.checked);
                      setConsent(false);
                    }}
                  />
                  {t.allowLocalModels}
                </label>
              )}
              <div className={css.row}>
                <label className={css.check}>
                  <input
                    type="checkbox"
                    checked={consent}
                    disabled={!allowNew && !valid.length}
                    onChange={(e) => setConsent(e.target.checked)}
                  />
                  {t.consent}
                </label>
                <Button variant="primary" type="submit" disabled={disabled || !canIssue}>
                  {t.issue}
                </Button>
              </div>
            </form>
          )}
        </div>
      )}
      {panel === "manage" && selected && (
        <div className={css.body}>
          <div className={css.row}>
            <select
              aria-label={t.manage}
              value={selected.key}
              onChange={(e) => {
                setTarget(e.target.value);
                setConfirm("");
              }}
            >
              {connections.map((item) => (
                <option key={item.key} value={item.key}>
                  {t[item.side]} · {item.name} · {item.id.slice(0, 8)}
                </option>
              ))}
            </select>
            <span className={css.status} data-active={selected.online}>
              {selected.online ? t.online : t.offline}
            </span>
            {confirm === selected.key ? (
              <>
                <Button
                  variant="danger"
                  disabled={disabled}
                  onClick={() =>
                    void run(async () => {
                      await command("revoke", { side: selected.side, id: selected.id });
                      open();
                      setNotice("removed");
                    })
                  }
                >
                  {t.confirm}
                </Button>
                <Button variant="ghost" disabled={busy} onClick={() => setConfirm("")}>
                  {t.back}
                </Button>
              </>
            ) : (
              <Button disabled={disabled} onClick={() => setConfirm(selected.key)}>
                <Unlink />
                {selected.side === "peer" ? t.revoke : t.detach}
              </Button>
            )}
          </div>
          {selected.side === "peer" && (
            <p>
              {t.existing} ·{" "}
              {selected.profiles
                .map((id) => data?.profiles?.find((p) => p.id === id)?.name ?? id)
                .join(", ") || "—"}
              {selected.allowNew && " · " + t.newProfiles}
              {selected.allowLocalModels && " · " + t.allowLocalModels}
            </p>
          )}
        </div>
      )}
      <Notice error>{error ? t[error] : warning ? t[warning] : null}</Notice>
      <Notice>{busy ? t.busy : notice && notice !== "copied" ? t[notice] : null}</Notice>
    </section>
  );
}
