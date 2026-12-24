import { useEffect, useState } from "react";
import { api, errorText, ifStill, say } from "#api";
import { Button, ConfirmInline, Notice, Loading } from "#controls";
import { useCopy, useLocale } from "#locale";
import { words } from "./copy";
import { EntryForm, path, type Entry } from "./entries";
import s from "./vault.module.css";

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
  | { mode: "log"; entry: Entry; lines: Line[] | null };

export function Log({ name, lines }: { name: string; lines: Line[] }) {
  const t = useCopy(words);
  const { language } = useLocale();
  return (
    <ul className={s.list}>
      {lines.map((line, i) => (
        <li key={i} className={s.entry}>
          <span>
            {line.agent ?? t.owner} · «{name}» · {line.reason ? say(line.reason, language) : t[line.kind]}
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
      setPanel(ifStill(panel, { mode: "list" }));
      await load();
    } catch (error) {
      failed(error);
    } finally {
      setBusy(false);
    }
  }
  function openLog(entry: Entry) {
    const asked: Panel = { mode: "log", entry, lines: null };
    show(asked);
    api<{ log: Line[] }>(`${path}/${entry.id}/log`).then(
      (r) => setPanel(ifStill<Panel>(asked, { mode: "log", entry, lines: r.log })),
      failed,
    );
  }

  return (
    <section className={s.root} aria-label={t.title}>
      <h2>{t.title}</h2>
      {failure && (entries || panel.mode !== "list") && <Notice error>{failure}</Notice>}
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
            <Loading text={t.loading} error={failure} onRetry={() => { setFailure(""); void load(); }} />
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
                  <div className={s.actions}>
                    <ConfirmInline question={t.removeAsk} confirm={t.remove} busy={busy} onConfirm={() => void send("DELETE", `/${entry.id}`)}>
                      {(ask) => (
                        <>
                          <Button variant="ghost" onClick={() => openLog(entry)}>
                            {t.log}
                          </Button>
                          <Button variant="ghost" onClick={() => show({ mode: "edit", entry })}>
                            {t.change}
                          </Button>
                          <Button
                            variant="ghost"
                            onClick={() => {
                              show({ mode: "list" });
                              ask();
                            }}
                          >
                            {t.remove}
                          </Button>
                        </>
                      )}
                    </ConfirmInline>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
