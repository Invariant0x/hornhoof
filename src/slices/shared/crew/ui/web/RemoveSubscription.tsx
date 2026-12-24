import { Button, ConfirmWindow, dialogStyles, Notice } from "#controls";
import { useRef, useState } from "react";
import { Trash2 } from "lucide-react";
import type { Connection, CrewPanelProps, Directory } from "@contract";
import { useCrewCopy } from "./crewCopy";
import { assignedTo, itemName, withoutSubscriptions } from "./directory";
import { withItsOthers } from "./entries";
import styles from "./crew.module.css";

type Props = {
  data: Directory;
  item: Connection;
  change: (next: Directory, notice: string) => unknown;
  locked: boolean;
  remove: NonNullable<CrewPanelProps["onDeleteSignIn"]>;
  done: () => void;
};

/** Takes the sign-ins off their computers, one after another, and tells which records may leave the list. */
export async function takeOff(data: Directory, records: Connection[], remove: Props["remove"]) {
  const gone: string[] = [];
  try {
    for (const record of records) {
      // A computer that is no longer listed has none.
      const there = data.machines.some((m) => m.id === record.machineId);
      if (there && record.profileId) await remove(record);
      gone.push(record.id);
    }
  } catch (failure) {
    return { gone, failure };
  }
  return { gone };
}

/** F100: «Удалить» of a subscription, on every computer it lives on. */
export function RemoveSubscription({ data, item, change, locked, remove, done }: Props) {
  const words = useCrewCopy();
  const [asked, ask] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const latest = useRef(data);
  latest.current = data;
  const records = withItsOthers(data.subscriptions, item);
  const left = records.reduce((sum, s) => sum + assignedTo(data, s.id).length, 0);
  async function confirm() {
    setBusy(true);
    setError("");
    const { gone, failure } = await takeOff(latest.current, records, remove);
    if (failure) setError(failure instanceof Error ? failure.message : words.notSaved);
    // What was taken off its computer leaves the list even when a later one was refused.
    const written = !gone.length || (await change(withoutSubscriptions(latest.current, gone), words.saved));
    setBusy(false);
    if (gone.length === records.length && written) done();
  }
  return (
    <>
      <Button className={styles.button} disabled={locked} onClick={() => ask(true)}>
        <Trash2 />
        {words.removeSub}
      </Button>
      {asked && (
        <ConfirmWindow
          title={words.removeTitle.replace("{name}", itemName(item))}
          confirm={words.removeSub}
          busy={busy}
          onCancel={() => ask(false)}
          onConfirm={() => void confirm()}
        >
          {left > 0 && <p className={dialogStyles.consentText}>{words.removeLeaves.replace("{n}", String(left))}</p>}
          {error && <Notice error>{error}</Notice>}
        </ConfirmWindow>
      )}
    </>
  );
}
