import { hasName } from "./catalog";
import { sameSubscription } from "./entries";
import { useCopy } from "#locale";
import { connectionCopy } from "./connectCopy";
import { useCrewCopy } from "./crewCopy";
import { useState, type FormEvent } from "react";
import { Check } from "lucide-react";
import type { Directory, Connection, Machine } from "@contract";
import { Button, Field, Notice } from "#controls";
import { put, itemName, type Item } from "./directory";
import styles from "./crew.module.css";
import { ProviderMark } from "./ProviderMark";

type EditorProps = {
  data: Directory;
  current: Connection | Machine;
  locked: boolean;
  cancel: () => void;
  save: (next: Directory, item: Item) => void;
};

// Editing only changes the display name. Provider, owner, online status and
// profile are controlled by the installation and its connection workflow.
export default function Editor({ data, current, locked, cancel, save }: EditorProps) {
  const words = useCrewCopy();
  const copy = useCopy(connectionCopy);
  const [name, setName] = useState(itemName(current));
  const [error, setError] = useState("");
  function submit(event: FormEvent) {
    event.preventDefault();
    if (locked) return;
    const label = name.trim();
    if (!label) return setError(words.enterName);
    if ("provider" in current) {
      // F100: the records of one subscription share its name.
      const subscriptions = data.subscriptions.filter((s) => !sameSubscription(s, current));
      if (hasName({ subscriptions }, label)) return setError(copy.duplicateName);
      const record = { ...current, name: label };
      save({ ...data, subscriptions: put(data.subscriptions, record) }, record);
    } else {
      const record = { ...current, name: label };
      save({ ...data, machines: put(data.machines, record) }, record);
    }
  }
  return (
    <form className={styles.editor} onSubmit={submit}>
      <header>
        {"provider" in current && <ProviderMark provider={current.provider} />}
        <h3>{itemName(current)}</h3>
      </header>
      <Field
        label={words.name}
        maxLength={60}
        autoComplete="off"
        value={name}
        disabled={locked}
        onChange={(e) => {
          setName(e.target.value);
          setError("");
        }}
      />
      <Notice error>{error}</Notice>
      <footer>
        <Button className={styles.button} onClick={cancel}>
          {words.cancel}
        </Button>
        <Button
          type="submit"
          variant="primary"
          className={styles.primary}
          disabled={locked || name.trim() === itemName(current)}
        >
          <Check />
          {words.save}
        </Button>
      </footer>
    </form>
  );
}
