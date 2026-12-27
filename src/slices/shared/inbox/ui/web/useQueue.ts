import { useEffect, useState } from "react";
import type { InboxController, InboxPage } from "./delivery";

/** The newest page of a member's mailbox, refreshed when it changes; null with no inbox and until the first read. */
export function useQueue(inbox: InboxController | undefined, memberId: string): InboxPage | null {
  const [queue, setQueue] = useState<InboxPage | null>(null);
  useEffect(() => {
    if (!inbox) {
      setQueue(null);
      return;
    }
    let active = true;
    let asked = 0;
    const refresh = () => {
      const ask = ++asked;
      void inbox
        .page(memberId, { limit: 1, queue: true })
        .then((page) => {
          if (active && ask === asked) setQueue(page);
        })
        .catch(() => {
          /* Never invent queue stats if status cannot be read. */
        });
    };
    refresh();
    const unsubscribe = inbox.subscribe((changedId) => {
      if (changedId === memberId) refresh();
    });
    return () => {
      active = false;
      unsubscribe();
    };
  }, [inbox, memberId]);
  return queue;
}
