import { useRef, useState, type ReactNode } from "react";
import type { Directory } from "@contract";
import { exclude } from "./client";
import { ExcludeDialog } from "./ExcludeDialog";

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
}: {
  directory: Directory;
  owner: boolean;
  server?: { refresh(): Promise<void> };
  /** A fresh request id for excluding this member (the first one is kept for a retry). */
  newRequestId: (id: string) => string;
  /** After the server has recorded the exclusion. */
  excluded: (id: string) => void;
}): { request: (id: string) => void; dialog: ReactNode } {
  const [excluding, setExcluding] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const requests = useRef(new Map<string, string>());
  const request = (id: string) => {
    const member = directory.members.find((m) => m.id === id);
    if (!owner || !server || member?.kind !== "agent" || member.excluded) return;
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
      await exclude(id, requestId);
      await server.refresh();
      setExcluding(undefined);
      excluded(id);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };
  const dialog = excluding ? (
    <ExcludeDialog
      name={directory.members.find((m) => m.id === excluding)?.name ?? excluding}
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
