import { useRef, useState, type ReactNode } from "react";
import type { Directory } from "@contract";
import { exclude } from "./client";
import { ExcludeDialog } from "./ExcludeDialog";
import { useCrewCopy } from "./crewCopy";
import { agentsOnMachine } from "./directory";
import { leaving, removePerson, type PersonPorts } from "./leaving";

/**
 * F76: one exclusion for the card and the personal chat. Only the owner asks; one confirmation; the server
 * decides and records it for every device. A second request for the same member reuses its request id.
 */
export function useExclusion({
  directory,
  owner,
  server,
  newRequestId,
  excluded,
  person,
}: {
  directory: Directory;
  owner: boolean;
  server?: { refresh(): Promise<void> };
  /** A fresh request id for excluding this member (the first one is kept for a retry). */
  newRequestId: (id: string) => string;
  /** After the server has recorded the exclusion. */
  excluded: (id: string) => void;
  /** F101: how a person is taken out, and who is working now. */
  person?: PersonPorts & { working: ReadonlySet<string> };
}): { request: (id: string) => void; dialog: ReactNode } {
  const [excluding, setExcluding] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const requests = useRef(new Map<string, string>());
  const words = useCrewCopy();
  const request = (id: string) => {
    const member = directory.members.find((m) => m.id === id);
    if (!owner || !server || !member || member.excluded) return;
    if (member.kind === "human" && (!person || id === "captain")) return;
    setError("");
    setExcluding(id);
  };
  const confirm = async () => {
    const id = excluding;
    if (!id || busy || !server) return;
    const requestId = requests.current.get(id) ?? newRequestId(id);
    requests.current.set(id, requestId);
    setBusy(true);
    try {
      if (person && directory.members.find((m) => m.id === id)?.kind === "human")
        await removePerson(directory, id, person, words.notSaved);
      else await exclude(id, requestId);
      await server.refresh();
      setExcluding(undefined);
      excluded(id);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };
  const goes = () => {
    if (!excluding || !person || directory.members.find((m) => m.id === excluding)?.kind !== "human") return;
    const { computers, subscriptions } = leaving(directory, excluding);
    const busyThere = computers.flatMap((c) => agentsOnMachine(directory, c)).filter((m) => person.working.has(m.id));
    return { computers: computers.length, subscriptions: subscriptions.length, working: busyThere.length };
  };
  const dialog = excluding ? (
    <ExcludeDialog
      name={directory.members.find((m) => m.id === excluding)?.name ?? excluding}
      person={goes()}
      busy={busy}
      error={error}
      onCancel={() => {
        if (busy) return;
        setExcluding(undefined);
        setError("");
      }}
      onConfirm={() => void confirm()}
    />
  ) : null;
  return { request, dialog };
}
