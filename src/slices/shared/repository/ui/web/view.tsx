import { useEffect, useState, type FormEvent } from "react";
import { api, errorText, ifStill, say } from "#api";
import { Button, Field, Notice, Select } from "#controls";
import { useCopy, useLocale, type Copy } from "#locale";
import { AddEntry, listEntries, type Entry } from "../../../vault/ui/web";
import s from "./repository.module.css";

type Record = { url: string; branch: string; entry: string; aside?: string; refused?: string };

const en = {
  title: "Repository",
  url: "Link",
  branch: "Branch",
  key: "Key from the vault",
  choose: "Choose an entry",
  add: "New key",
  save: "Save",
  saving: "Asking the repository…",
  saved: "The repository answered. Saved.",
  failed: "That did not work. Try again.",
  aside: "The repository would not take the ship's main branch into its own, it is there as a separate branch",
  refused: "The repository does not take what the ship has kept:",
};

export const words: Copy<typeof en> = {
  en,
  ru: {
    title: "Репозиторий",
    url: "Ссылка",
    branch: "Ветка",
    key: "Ключ из хранилища",
    choose: "Выберите запись",
    add: "Новый ключ",
    save: "Сохранить",
    saving: "Спрашиваю репозиторий…",
    saved: "Репозиторий ответил. Сохранено.",
    failed: "Не получилось. Попробуйте ещё раз.",
    aside: "Репозиторий не принял основную ветку корабля в свою, она лежит там отдельной веткой",
    refused: "Репозиторий не принимает накопленное кораблём:",
  },
  "pt-BR": {
    title: "Repositório",
    url: "Link",
    branch: "Ramo",
    key: "Chave do cofre",
    choose: "Escolha um item",
    add: "Nova chave",
    save: "Salvar",
    saving: "Perguntando ao repositório…",
    saved: "O repositório respondeu. Salvo.",
    failed: "Não deu certo. Tente de novo.",
    aside: "O repositório não aceitou o ramo principal da nave no dele, ele está lá no ramo separado",
    refused: "O repositório não aceita o que a nave guardou:",
  },
};

const path = "/api/shared/repository";

/** The ship's repository as the owner named it; only the owner is answered. */
export const readRepository = (signal?: AbortSignal) => api<Partial<Record>>(path, { signal });

const blank: Record = { url: "", branch: "main", entry: "" };

export default function Repository() {
  const t = useCopy(words);
  const { language } = useLocale();
  const [record, setRecord] = useState(blank);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ text: string; error: boolean }>();

  const failed = (error: unknown) => setSaid({ text: errorText(error, {}, t.failed), error: true });
  useEffect(() => {
    readRepository().then((saved) => setRecord(ifStill(blank, { ...blank, ...saved })), failed);
    listEntries().then(setEntries, failed);
  }, []);

  const change = (part: Partial<Record>) => {
    setSaid(undefined);
    setRecord((old) => ({ ...old, ...part }));
  };
  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setSaid(undefined);
    try {
      const saved = await api<Record>(path, { method: "PUT", body: JSON.stringify(record) });
      setRecord(ifStill(record, saved));
      setSaid({ text: t.saved, error: false });
    } catch (error) {
      failed(error);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className={s.root} aria-label={t.title}>
      <h3>{t.title}</h3>
      {adding ? (
        <AddEntry
          onCancel={() => setAdding(false)}
          onAdded={(entry) => {
            setEntries((old) => [...old, entry]);
            change({ entry: entry.id });
            setAdding(false);
          }}
        />
      ) : (
        <form className={s.form} onSubmit={save}>
          <Field label={t.url} value={record.url} onChange={(e) => change({ url: e.target.value })} required />
          <Field label={t.branch} value={record.branch} onChange={(e) => change({ branch: e.target.value })} required />
          <Select
            aria-label={t.key}
            value={record.entry}
            onChange={(entry) => change({ entry })}
            options={[
              { value: "", label: t.choose },
              ...entries.map((e) => ({ value: e.id, label: e.name })),
            ]}
          />
          <Button onClick={() => setAdding(true)}>{t.add}</Button>
          {record.aside && (
            <Notice>
              {t.aside} {record.aside}
            </Notice>
          )}
          {record.refused && (
            <Notice error>
              {t.refused} {say(record.refused, language)}
            </Notice>
          )}
          {said && <Notice error={said.error}>{said.text}</Notice>}
          <Button type="submit" variant="primary" disabled={busy || !record.entry}>
            {busy ? t.saving : t.save}
          </Button>
        </form>
      )}
    </section>
  );
}
