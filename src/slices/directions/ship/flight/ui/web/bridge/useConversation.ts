import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Transcript } from "./communications";
import { visibleHistory, type Preview } from "./radioPreview";

const empty: Transcript = [];

type Source = {
  channel?: string;
  activeId?: string;
  leadId?: string;
  serial?: number;
  revision?: string;
  visible: boolean;
  load?: (agentId: string) => Promise<Transcript>;
  preview?: Preview;
};

/** Read-only history, scoped to the account and current officer thread. A preview
 * can load a single contact, but only an open and visible dialog can mark it read. */
export function useConversation({ channel, activeId, leadId, serial, revision, visible, load, preview }: Source) {
  const [logs, update] = useState<Record<string, Transcript>>({});
  const current = useRef(logs);
  current.current = logs;
  const loader = useRef(load);
  loader.current = load;
  const enabled = !!load;
  const incoming = preview?.agentId === activeId ? preview : undefined;
  const refresh = activeId === leadId ? revision ?? serial : undefined;

  useLayoutEffect(() => {
    current.current = {};
    update({});
  }, [channel]);
  useLayoutEffect(() => {
    if (!serial || !leadId) return;
    current.current = { ...current.current, [leadId]: [] };
    update(current.current);
  }, [serial, leadId]);

  useEffect(() => {
    const read = loader.current;
    if (!visible || !read || !activeId) return;
    const before = current.current[activeId];
    let stale = false;
    Promise.resolve()
      .then(() => read(activeId))
      .then((rows) => {
        if (stale || !Array.isArray(rows)) return;
        const history = visibleHistory(rows);
        // Keep local replies produced while an older request was in flight.
        update((old) => old[activeId] === before ? { ...old, [activeId]: history } : old);
      })
      .catch(() => {
        /* An unavailable history never blocks the composer. */
      });
    return () => {
      stale = true;
    };
  }, [activeId, channel, refresh, enabled, visible, incoming?.id]);

  const messages = (activeId && logs[activeId]) || empty;
  const pending = incoming && !messages.some((line) => line.who === "mira" && line.id === incoming.id);
  const add = (next: Transcript) => {
    if (activeId) update((old) => ({ ...old, [activeId]: next }));
  };
  return { messages, add, preview: pending ? incoming.body : undefined };
}
