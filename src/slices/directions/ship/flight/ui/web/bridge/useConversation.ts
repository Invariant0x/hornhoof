import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Transcript } from "./communications";
import { visibleHistory, type Preview } from "./radioPreview";

const empty: Transcript = [];

type Source = {
  channel?: string;
  activeId?: string;
  visible: boolean;
  /** Changes when the talk has a line this log may lack. */
  fresh?: string;
  load?: (agentId: string) => Promise<Transcript>;
  preview?: Preview;
};

/** Read-only history, scoped to the account. A preview
 * can load a single contact, but only an open and visible dialog can mark it read. */
export function useConversation({ channel, activeId, visible, fresh, load, preview }: Source) {
  const [logs, update] = useState<Record<string, Transcript>>({});
  const current = useRef(logs);
  current.current = logs;
  // The saved history each log stands on; absent while one is asked for, and after one that could not be used.
  const applied = useRef<Record<string, Transcript | undefined>>({});
  const [again, setAgain] = useState(0);
  const loader = useRef(load);
  loader.current = load;
  const enabled = !!load;
  const incoming = preview?.agentId === activeId ? preview : undefined;

  useLayoutEffect(() => {
    current.current = {};
    applied.current = {};
    update({});
  }, [channel]);

  useEffect(() => {
    const read = loader.current;
    if (!visible || !read || !activeId) return;
    const before = current.current[activeId];
    delete applied.current[activeId];
    let stale = false;
    Promise.resolve()
      .then(() => read(activeId))
      .then((rows) => {
        if (stale || !Array.isArray(rows)) return;
        const history = visibleHistory(rows);
        // Keep local replies produced while an older request was in flight.
        update((old) => {
          if (old[activeId] !== before) return old;
          applied.current[activeId] = history;
          return { ...old, [activeId]: history };
        });
      })
      .catch(() => {
        /* An unavailable history never blocks the composer. */
      });
    return () => {
      stale = true;
    };
  }, [activeId, channel, enabled, visible, fresh, again]);

  const messages = (activeId && logs[activeId]) || empty;
  const pending = incoming && !messages.some((line) => line.who === "mira" && line.id === incoming.id);
  const add = (next: Transcript) => {
    if (activeId) update((old) => ({ ...old, [activeId]: next }));
  };
  // A log that does not stand on the history matches no earlier reading: it is read again once a letter is through.
  const reading = () => (enabled && activeId ? (applied.current[activeId] ?? {}) : undefined);
  const reread = () => setAgain((n) => n + 1);
  return { messages, add, reading, reread, preview: pending ? incoming.body : undefined };
}
