import { useState, type FormEvent } from "react";
import { api, errorText } from "#api";
import { Button, Field, Notice } from "#controls";
import { useCopy } from "#locale";
import { words } from "./copy";
import s from "./vault.module.css";

// What other screens take of the vault: its own file, so that they do not carry its page along.
export type Entry = { id: string; name: string; site: string; login: string };
export const path = "/api/shared/vault";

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
