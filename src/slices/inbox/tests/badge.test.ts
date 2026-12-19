import { expect, test } from "vitest";
import { inboxBadgeText } from "../ui/web/badge";
import type { InboxPage } from "../ui/web/delivery";

const t = { open: "open", busy: "busy", blocked: "blocked", queued: (n: number) => `q${n}`, unread: (n: number) => `u${n}` };
const page = (patch: Partial<InboxPage>) => ({ status: "open", pendingCount: 0, unreadCount: 0, ...patch }) as InboxPage;

test("no page, no badge", () => expect(inboxBadgeText(null, t)).toBeUndefined());

test("the badge goes blocked, queued, busy, unread, open", () => {
  expect(inboxBadgeText(page({ status: "blocked", pendingCount: 2 }), t)).toBe("blocked");
  expect(inboxBadgeText(page({ pendingCount: 2, status: "busy" }), t)).toBe("q2");
  expect(inboxBadgeText(page({ status: "busy", unreadCount: 3 }), t)).toBe("busy");
  expect(inboxBadgeText(page({ unreadCount: 3 }), t)).toBe("u3");
  expect(inboxBadgeText(page({}), t)).toBe("open");
});
