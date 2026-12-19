import type { InboxPage } from "./delivery";

/** The words an inbox badge can show; the caller supplies them in its language. */
export type BadgeWords = {
  open: string;
  busy: string;
  blocked: string;
  queued: (n: number) => string;
  unread: (n: number) => string;
};

/** The badge of a mailbox: blocked first, then queued letters, busy, unread, else open; none before the first page. */
export function inboxBadgeText(page: InboxPage | null, t: BadgeWords): string | undefined {
  if (!page) return undefined;
  if (page.status === "blocked") return t.blocked;
  if (page.pendingCount > 0) return t.queued(page.pendingCount);
  if (page.status === "busy") return t.busy;
  if (page.unreadCount > 0) return t.unread(page.unreadCount);
  return t.open;
}
