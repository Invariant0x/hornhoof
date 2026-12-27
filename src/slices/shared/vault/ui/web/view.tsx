import { useEffect, useState } from "react";
import { api, errorText, ifStill, say } from "#api";
import { Button, Card, ConfirmInline, CutFrame, LogList, Notice, Loading, dashedFrame } from "#controls";
import { ArrowLeft, History, KeyRound, Pencil, Plus, Trash2 } from "lucide-react";
import { useCopy, useLocale } from "#locale";
import { words } from "./copy";
import { EntryForm, listEntries, path, type Entry } from "./entries";
import s from "./vault.module.css";

type Line = {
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

/** Who took or wrote the entry, why, and when. The entry's name heads the list and is not repeated in its lines. */
export function Log({ lines }: { lines: Line[] }) {
  const t = useCopy(words);
  const { language } = useLocale();
  return (
    <LogList
      lines={lines.map((line) => ({
        who: line.agent ?? t.owner,
        what: (line.reason ? say(line.reason, language) : t[line.kind]) + (line.task ? ` · ${t.task} ${line.task}` : ""),
        at: line.at,
      }))}
    />
  );
}

export default function View() {
  const t = useCopy(words);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [panel, setPanel] = useState<Panel>({ mode: "list" });
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const failed = (error: unknown) => setFailure(errorText(error, {}, t.failed));
  const load = () => listEntries().then(setEntries, failed);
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
      // The answer may be lost and the write kept, or another window was first: the list says how it is.
      void load();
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

  const back = (
    <Button variant="ghost" onClick={() => show({ mode: "list" })}>
      <ArrowLeft aria-hidden />
      {t.back}
    </Button>
  );

  return (
    <section className={s.root} aria-label={t.title}>
      {failure && (panel.mode === "log" ? panel.lines : entries || panel.mode !== "list") && <Notice error>{failure}</Notice>}
      {panel.mode === "add" || panel.mode === "edit" ? (
        <Card className={s.page} icon={<KeyRound aria-hidden />} heading={panel.mode === "edit" ? panel.entry.name : t.add}>
          <EntryForm
            entry={panel.mode === "edit" ? panel.entry : undefined}
            busy={busy}
            onSave={(written) =>
              void (panel.mode === "edit" ? send("PUT", `/${panel.entry.id}`, written) : send("POST", "", written))
            }
            onCancel={() => show({ mode: "list" })}
          />
        </Card>
      ) : panel.mode === "log" ? (
        <Card className={s.page} icon={<History aria-hidden />} heading={panel.entry.name} action={back}>
          {panel.lines ? <Log lines={panel.lines} /> : <Loading text={t.loading} error={failure} onRetry={() => openLog(panel.entry)} />}
        </Card>
      ) : (
        <>
          <div className={s.head}>
            <p>{t.intro}</p>
            <Button variant="primary" onClick={() => show({ mode: "add" })}>
              <Plus aria-hidden />
              {t.add}
            </Button>
          </div>
          {!entries ? (
            <Loading text={t.loading} error={failure} onRetry={() => { setFailure(""); void load(); }} />
          ) : !entries.length ? (
            <div className={s.empty + " " + dashedFrame}>
              <KeyRound aria-hidden />
              <p>{t.none}</p>
            </div>
          ) : (
            <ul className={s.list}>
              {entries.map((entry) => (
                <li key={entry.id}>
                  <CutFrame as="article" className={s.record}>
                    <KeyRound className={s.sign} aria-hidden />
                    <div className={s.about}>
                      <strong>{entry.name}</strong>
                      <span>{entry.site}</span>
                      {entry.login && <small>{entry.login}</small>}
                    </div>
                    <div className={s.actions}>
                      <ConfirmInline question={t.removeAsk} confirm={t.remove} busy={busy} onConfirm={() => void send("DELETE", `/${entry.id}`)}>
                        {(ask) => (
                          <>
                            <Button variant="ghost" aria-label={t.log} title={t.log} onClick={() => openLog(entry)}>
                              <History aria-hidden />
                            </Button>
                            <Button variant="ghost" aria-label={t.change} title={t.change} onClick={() => show({ mode: "edit", entry })}>
                              <Pencil aria-hidden />
                            </Button>
                            <Button
                              variant="ghost"
                              aria-label={t.remove}
                              title={t.remove}
                              onClick={() => {
                                show({ mode: "list" });
                                ask();
                              }}
                            >
                              <Trash2 aria-hidden />
                            </Button>
                          </>
                        )}
                      </ConfirmInline>
                    </div>
                  </CutFrame>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
