import { useEffect, useRef, type RefObject } from "react";
import { isHumanContact, type Contact, type Transcript } from "./communications";

export type Preview = { agentId: string; id: string; body: string; unread: boolean };
export type InboxSummary = { unread: number; latest?: Preview };

export function availablePreview(latest: Preview | undefined, contacts: Record<string, Contact>) {
  const id = latest?.agentId;
  if (id && latest.id && latest.body.trim() && Object.hasOwn(contacts, id) && !isHumanContact(id, contacts[id])) {
    return latest;
  }
}

/** Use the last turn as-is. Chat and card share one message. */
export function latestReply(messages: Transcript) {
  const last = messages.at(-1);
  return last?.who === "mira" ? last.body : "";
}

export function unreadCount(value?: number) {
  return value && Number.isSafeInteger(value) && value > 0 ? value : 0;
}

export function visibleHistory(rows: Transcript) {
  return rows
    .filter((row) => (row?.who === "me" || row?.who === "mira") && typeof row.body === "string")
    .slice(-60);
}

export function readThrough(messages: Transcript) {
  for (let i = messages.length - 1; i >= 0; i--) {
    const line = messages[i]!;
    if (line.who === "mira" && line.id) return line.id;
  }
}

/** A collapsed preview, a scrolled-up history and a background tab never consume messages. */
export function useReadThrough(
  log: RefObject<HTMLDivElement | null>,
  through: string | undefined,
  onRead?: (id: string) => void,
) {
  const report = useRef(onRead);
  report.current = onRead;
  const enabled = !!onRead;
  useEffect(() => {
    const el = log.current;
    if (!through || !enabled || !el || typeof IntersectionObserver === "undefined") return;
    let sent = false;
    let visible = false;
    const check = () => {
      if (sent || !visible || document.visibilityState !== "visible" || !document.hasFocus()) return;
      if (el.scrollHeight - el.clientHeight - el.scrollTop > 2) return;
      if (el.checkVisibility && !el.checkVisibility({ visibilityProperty: true })) return;
      sent = true;
      report.current?.(through);
    };
    const observer = new IntersectionObserver(([entry]) => {
      visible = !!entry?.isIntersecting;
      check();
    });
    observer.observe(el);
    el.addEventListener("scroll", check);
    document.addEventListener("visibilitychange", check);
    window.addEventListener("focus", check);
    return () => {
      sent = true;
      observer.disconnect();
      el.removeEventListener("scroll", check);
      document.removeEventListener("visibilitychange", check);
      window.removeEventListener("focus", check);
    };
  }, [log, through, enabled]);
}
