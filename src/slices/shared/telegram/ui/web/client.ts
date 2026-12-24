import { api } from "#api";

/** What a card shows of one person's field. */
export type Person = { nick: string; linked: boolean };

export type Group = { chatId: string; title: string; topics: number; blocked: string | null };

export type Admin = {
  tokenStored: boolean;
  people: Record<string, Person>;
  groups: Group[];
  /** What the owner still has to do before the topics can be made. */
  lacking: string | null;
  stuck: { incoming: number; outgoing: number };
};

export type Overview = {
  /** Who looks. */
  me: string;
  /** Whether they may write their field from here: the owner only on the local address. */
  writes: boolean;
  nick: string;
  linked: boolean;
  ready: boolean;
  status: string;
  bot: { username: string } | null;
  admin?: Admin;
};

const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function person(v: unknown): Person {
  return { nick: record(v) && text(v.nick) ? v.nick : "", linked: record(v) && v.linked === true };
}

function list<T>(v: unknown, item: (x: Record<string, unknown>) => T | null): T[] {
  if (!Array.isArray(v)) throw new Error("bad_response");
  return v.flatMap((x) => {
    const out = record(x) ? item(x) : null;
    return out === null ? [] : [out];
  });
}

function admin(v: unknown): Admin | undefined {
  if (v === undefined) return undefined;
  if (!record(v) || !record(v.stuck)) throw new Error("bad_response");
  const w = v.stuck;
  return {
    tokenStored: v.tokenStored === true,
    people: Object.fromEntries(Object.entries(record(v.people) ? v.people : {}).map(([id, x]) => [id, person(x)])),
    groups: list(v.groups, (x) =>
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
    stuck: {
      incoming: num(w.incoming) ? w.incoming : 0,
      outgoing: num(w.outgoing) ? w.outgoing : 0,
    },
  };
}

/** Checks the answer of `GET /` before anything is shown. */
export function parseOverview(v: unknown): Overview {
  if (!record(v) || typeof v.ready !== "boolean" || !text(v.status)) throw new Error("bad_response");
  const bot = record(v.bot) && text(v.bot.username) ? { username: v.bot.username } : null;
  return {
    me: text(v.me) ? v.me : "",
    writes: v.writes === true,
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
    overview: async () => parseOverview(await call("")),
    connect: (token: string) => call("/bot", "PUT", { token }),
    disconnect: () => call("/bot", "DELETE"),
    nick: (member: string, nick: string) => call(`/nick/${encodeURIComponent(member)}`, "PUT", { nick }),
  };
}
