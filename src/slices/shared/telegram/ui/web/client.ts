import { api, isRecord, listOf } from "#api";

/** What a card shows of one person's field. */
export type Person = { nick: string; linked: boolean };

export type Group = { chatId: string; title: string; topics: number; blocked: string | null };

export type Admin = {
  tokenStored: boolean;
  people: Record<string, Person>;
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
  ready: boolean;
  status: string;
  bot: { username: string } | null;
  admin?: Admin;
};

const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function person(v: unknown): Person {
  return { nick: isRecord(v) && text(v.nick) ? v.nick : "", linked: isRecord(v) && v.linked === true };
}

function admin(v: unknown): Admin | undefined {
  if (v === undefined) return undefined;
  if (!isRecord(v) || !isRecord(v.stuck)) throw new Error("bad_response");
  const w = v.stuck;
  return {
    tokenStored: v.tokenStored === true,
    people: Object.fromEntries(Object.entries(isRecord(v.people) ? v.people : {}).map(([id, x]) => [id, person(x)])),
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
  if (!isRecord(v) || typeof v.ready !== "boolean" || !text(v.status)) throw new Error("bad_response");
  const bot = isRecord(v.bot) && text(v.bot.username) ? { username: v.bot.username } : null;
  return {
    me: text(v.me) ? v.me : "",
    ...person(v),
    ready: v.ready,
    status: v.status,
    bot,
    admin: admin(v.admin),
  };
}

export function client(endpoint: string) {
  const call = (path: string, method = "GET", body?: unknown) =>
    api<unknown>(endpoint + path, { method, body: body === undefined ? undefined : JSON.stringify(body) });
  return {
    overview: async (signal?: AbortSignal) => parseOverview(await api<unknown>(endpoint, { signal })),
    connect: (token: string) => call("/bot", "PUT", { token }),
    disconnect: () => call("/bot", "DELETE"),
    nick: (member: string, nick: string) => call(`/nick/${encodeURIComponent(member)}`, "PUT", { nick }),
  };
}
