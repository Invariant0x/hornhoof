import { READ_LIMIT_MS, api, bounded } from "#api";

export type Group = { chatId: string; title: string; topics: number; blocked: string | null };

export type Admin = {
  /** Each person's nick, for their card. */
  people: Record<string, string>;
  groups: Group[];
  /** What the owner still has to do before the topics can be made. */
  lacking: string | null;
  /** Who left the project and is still in the Telegram group, by name. */
  stillInGroup: string[];
  stuck: { incoming: number; outgoing: number };
};

export type Overview = {
  /** Who looks. */
  me: string;
  nick: string;
  linked: boolean;
  status: string;
  bot: { username: string } | null;
  admin?: Admin;
};

const ROOT = "/api/shared/telegram";

const call = (path: string, method: string, body?: unknown) =>
  api(ROOT + path, { method, body: JSON.stringify(body), signal: bounded(undefined, READ_LIMIT_MS) });

export const telegram = {
  overview: (signal?: AbortSignal) => api<Overview>(ROOT, { signal: bounded(signal, READ_LIMIT_MS) }),
  connect: (token: string) => call("/bot", "PUT", { token }),
  disconnect: () => call("/bot", "DELETE"),
  nick: (member: string, nick: string) => call(`/nick/${encodeURIComponent(member)}`, "PUT", { nick }),
};
