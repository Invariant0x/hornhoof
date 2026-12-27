import { READ_LIMIT_MS, api, bounded, isRecord, listOf } from "#api";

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

const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function admin(v: unknown): Admin | undefined {
  if (v === undefined) return undefined;
  if (!isRecord(v) || !isRecord(v.stuck)) throw new Error("bad_response");
  const w = v.stuck;
  return {
    people: Object.fromEntries(Object.entries(isRecord(v.people) ? v.people : {}).map(([id, x]) => [id, text(x) ? x : ""])),
    groups: listOf(v.groups, (x) =>
      text(x.chatId)
        ? {
            chatId: x.chatId,
            title: text(x.title) && x.title ? x.title : x.chatId,
            topics: num(x.topics) ? x.topics : 0,
            blocked: text(x.blocked) ? x.blocked : null,
          }
        : null,
    ),
    lacking: text(v.lacking) ? v.lacking : null,
    stillInGroup: Array.isArray(v.stillInGroup) ? v.stillInGroup.filter(text) : [],
    stuck: {
      incoming: num(w.incoming) ? w.incoming : 0,
      outgoing: num(w.outgoing) ? w.outgoing : 0,
    },
  };
}

/** Checks the answer of `GET /` before anything is shown. */
export function parseOverview(v: unknown): Overview {
  if (!isRecord(v) || !text(v.status)) throw new Error("bad_response");
  const bot = isRecord(v.bot) && text(v.bot.username) ? { username: v.bot.username } : null;
  return {
    me: text(v.me) ? v.me : "",
    nick: text(v.nick) ? v.nick : "",
    linked: v.linked === true,
    status: v.status,
    bot,
    admin: admin(v.admin),
  };
}

export function client(endpoint: string) {
  const call = (path: string, method = "GET", body?: unknown) =>
    api<unknown>(endpoint + path, {
      method,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: bounded(undefined, READ_LIMIT_MS),
    });
  return {
    overview: async (signal?: AbortSignal) => parseOverview(await api<unknown>(endpoint, { signal: bounded(signal, READ_LIMIT_MS) })),
    connect: (token: string) => call("/bot", "PUT", { token }),
    disconnect: () => call("/bot", "DELETE"),
    nick: (member: string, nick: string) => call(`/nick/${encodeURIComponent(member)}`, "PUT", { nick }),
  };
}
