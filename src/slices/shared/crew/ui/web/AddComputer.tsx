import { Button } from "#controls";
import { useState } from "react";
import { Plus } from "lucide-react";
import type { Connection, Directory } from "@contract";
import { displayName } from "./catalog";
import { onlineInstallations, readerOf, standsOn } from "./connectionFlow";
import { useCrewCopy } from "./crewCopy";
import { machinesFor } from "./directory";
import type { Entry } from "./entries";
import { Chooser } from "./Transfers";
import css from "./flow.module.css";

export type AddTo = (record: Connection, computer: string) => void;

/** F100: the «+» of a subscription's row: the computers of the project it is not on yet. */
export function AddComputer({ data, entry, item, add, viewer }: {
  data: Directory;
  entry: Entry;
  item: Connection;
  add: AddTo;
  viewer?: string;
}) {
  const words = useCrewCopy();
  const [open, show] = useState(false);
  // The sign-in is taken from a computer that answers and is signed in.
  const source = entry.records.find(
    (r) => r.profileId && r.limitsState !== "signed-out" && machinesFor(data, r).some((pc) => pc.online),
  );
  const taken = entry.records.flatMap((record) => machinesFor(data, record).map((pc) => pc.id));
  const targets = onlineInstallations(data)
    .filter((pc) => source && !taken.includes(pc.id) && standsOn(data, item.ownerId, pc.id))
    .map((pc) => ({ id: pc.id, title: pc.name }));
  // F98: another person's sign-in is not carried, so their row has no «+».
  if (item.ownerId !== readerOf(data, viewer)) return null;
  return (
    <>
      <Button variant="ghost" className={css.add} aria-label={words.addComputer} title={words.addComputer} disabled={!targets.length}
        // One computer left: there is nothing to choose.
        onClick={() => (targets.length === 1 ? add(source!, targets[0]!.id) : show(true))}>
        <Plus aria-hidden />
      </Button>
      {open && (
        <Chooser
          title={words.addComputer}
          name={displayName(item)}
          current=""
          targets={targets}
          unavailable={words.offline}
          cancel={() => show(false)}
          choose={(computer) => {
            show(false);
            add(source!, computer);
          }}
        />
      )}
    </>
  );
}
