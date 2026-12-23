import { useEffect, useState, type FormEvent } from "react";
import { api, errorText } from "#api";
import { Button, Field, Notice, Loading } from "#controls";
import { useCopy, useLocale } from "#locale";
import { words } from "./copy";
import s from "./vault.module.css";

export type Entry = { id: string; name: string; site: string; login: string };
export type Line = {
  at: number;
  kind: "created" | "changed" | "removed" | "taken";
  agent?: string;
  task?: string;
  reason?: string;
};
type Panel =
  | { mode: "list" }
  | { mode: "add" }
  | { mode: "edit"; entry: Entry }
  | { mode: "remove"; entry: Entry }
  | { mode: "log"; entry: Entry; lines: Line[] | null };

const path = "/api/shared/vault";

/** A new entry, or the change of one, where an empty secret keeps the one kept. */
export function EntryForm(props: {
  entry?: Entry;
  busy: boolean;
  onSave: (written: Record<string, FormDataEntryValue>) => void;
  onCancel: () => void;
}) {
  const t = useCopy(words);
  const { entry } = props;
  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    props.onSave(Object.fromEntries(new FormData(event.currentTarget)));
  }
  const plain = { autoComplete: "off", spellCheck: false };
  return (
    <form className={s.form} onSubmit={save}>
      <Field {...plain} name="name" label={t.name} hint={t.nameHint} defaultValue={entry?.name} maxLength={80} required />
      <Field {...plain} name="site" label={t.site} defaultValue={entry?.site} maxLength={2048} required />
      <Field {...plain} name="login" label={t.login} defaultValue={entry?.login} maxLength={320} />
      {/* Several lines and unmasked: a key of an app store, of SSH or of Google is a whole file. */}
      <Field
        {...plain}
        multiline
        rows={4}
        name="secret"
        label={t.secret}
        hint={entry && t.keep}
        maxLength={32768}
        required={!entry}
      />
      <div className={s.actions}>
        <Button type="submit" variant="primary" disabled={props.busy}>
          {t.save}
        </Button>
        <Button onClick={props.onCancel}>{t.cancel}</Button>
      </div>
    </form>
  );
}

export function Log({ name, lines }: { name: string; lines: Line[] }) {
  const t = useCopy(words);
  const { language } = useLocale();
  return (
    <ul className={s.list}>
      {lines.map((line, i) => (
        <li key={i} className={s.entry}>
          <span>
            {line.agent ?? t.owner} · «{name}» · {line.reason ?? t[line.kind]}
            {line.task && ` · ${t.task} ${line.task}`}
          </span>
          <small>{new Date(line.at * 1000).toLocaleString(language)}</small>
        </li>
      ))}
    </ul>
  );
}

export default function View() {
  const t = useCopy(words);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [panel, setPanel] = useState<Panel>({ mode: "list" });
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const failed = (error: unknown) => setFailure(errorText(error, {}, t.failed));
  const load = () => api<{ entries: Entry[] }>(path).then((r) => setEntries(r.entries), failed);
  useEffect(() => {
    void load();
  }, []);

  function show(next: Panel) {
    setFailure("");
    setPanel(next);
  }
  async function send(method: "POST" | "PUT" | "DELETE", tail: string, written?: object) {
    setBusy(true);
    setFailure("");
    try {
      await api(path + tail, { method, body: written && JSON.stringify(written) });
      setPanel({ mode: "list" });
      await load();
    } catch (error) {
      failed(error);
    } finally {
      setBusy(false);
    }
  }
  function openLog(entry: Entry) {
    show({ mode: "log", entry, lines: null });
    api<{ log: Line[] }>(`${path}/${entry.id}/log`).then(
      (r) => setPanel({ mode: "log", entry, lines: r.log }),
      failed,
    );
  }

  return (
    <section className={s.root} aria-label={t.title}>
      <h2>{t.title}</h2>
      {failure && <Notice error>{failure}</Notice>}
      {panel.mode === "add" || panel.mode === "edit" ? (
        <EntryForm
          entry={panel.mode === "edit" ? panel.entry : undefined}
          busy={busy}
          onSave={(written) =>
            void (panel.mode === "edit" ? send("PUT", `/${panel.entry.id}`, written) : send("POST", "", written))
          }
          onCancel={() => show({ mode: "list" })}
        />
      ) : panel.mode === "log" ? (
        <>
          <h3>{panel.entry.name}</h3>
          {panel.lines ? <Log name={panel.entry.name} lines={panel.lines} /> : <Loading text={t.loading} />}
          <div className={s.actions}>
            <Button onClick={() => show({ mode: "list" })}>{t.back}</Button>
          </div>
        </>
      ) : (
        <>
          <p>{t.intro}</p>
          <div className={s.actions}>
            <Button variant="primary" onClick={() => show({ mode: "add" })}>
              {t.add}
            </Button>
          </div>
          {!entries ? (
            !failure && <Loading text={t.loading} />
          ) : !entries.length ? (
            <p>{t.none}</p>
          ) : (
            <ul className={s.list}>
              {entries.map((entry) => (
                <li key={entry.id} className={s.entry}>
                  <strong>{entry.name}</strong>
                  <small>
                    {entry.site}
                    {entry.login && `, ${entry.login}`}
                  </small>
                  {panel.mode === "remove" && panel.entry.id === entry.id ? (
                    <div className={s.actions}>
                      <span>{t.removeAsk}</span>
                      <Button variant="danger" disabled={busy} onClick={() => void send("DELETE", `/${entry.id}`)}>
                        {t.remove}
                      </Button>
                      <Button onClick={() => show({ mode: "list" })}>{t.cancel}</Button>
                    </div>
                  ) : (
                    <div className={s.actions}>
                      <Button variant="ghost" onClick={() => openLog(entry)}>
                        {t.log}
                      </Button>
                      <Button variant="ghost" onClick={() => show({ mode: "edit", entry })}>
                        {t.change}
                      </Button>
                      <Button variant="ghost" onClick={() => show({ mode: "remove", entry })}>
                        {t.remove}
                      </Button>
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}

export const listEntries = () => api<{ entries: Entry[] }>(path).then((r) => r.entries);

/** The vault's own form of a new entry, for another screen that needs one on the spot. */
export function AddEntry(props: { onAdded: (entry: Entry) => void; onCancel: () => void }) {
  const t = useCopy(words);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  async function save(written: Record<string, FormDataEntryValue>) {
    setBusy(true);
    setFailure("");
    try {
      props.onAdded(await api<Entry>(path, { method: "POST", body: JSON.stringify(written) }));
    } catch (error) {
      setFailure(errorText(error, {}, t.failed));
      setBusy(false);
    }
  }
  return (
    <>
      {failure && <Notice error>{failure}</Notice>}
      <EntryForm busy={busy} onSave={(written) => void save(written)} onCancel={props.onCancel} />
    </>
  );
}
