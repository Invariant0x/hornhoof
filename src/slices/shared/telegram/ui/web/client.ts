import { api } from "#api";

export type LinkState =
  | { state: "none" }
  | { state: "pending"; telegramId: number; telegramName: string; telegramUsername: string; expiresAt: number }
  | { state: "linked"; telegramId: number; telegramName: string; linkedAt: number; topics: number };

export type Group = { chatId: string; title: string; topics: number; blocked: string | null };

export type Admin = {
  tokenStored: boolean;
  links: { memberId: string; name: string; account: string; telegramId: number; linkedAt: number }[];
  groups: Group[];
  moved: boolean;
  /** What the owner still has to do before the move can go on. */
  lacking: string | null;
  stuck: { incoming: number; outgoing: number };
};

export type Overview = {
  ready: boolean;
  status: string;
  bot: { username: string } | null;
  link: LinkState;
  admin?: Admin;
};

export type Code = { code: string; expiresAt: number; deepLink: string };

const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function link(v: unknown): LinkState {
  if (!record(v)) throw new Error("bad_response");
  if (v.state === "none") return { state: "none" };
  if (v.state === "pending" && num(v.telegramId) && text(v.telegramName) && num(v.expiresAt))
    return { state: "pending", telegramId: v.telegramId, telegramName: v.telegramName, telegramUsername: text(v.telegramUsername) ? v.telegramUsername : "", expiresAt: v.expiresAt };
  if (v.state === "linked" && num(v.telegramId) && num(v.linkedAt))
    return { state: "linked", telegramId: v.telegramId, telegramName: text(v.telegramName) ? v.telegramName : "", linkedAt: v.linkedAt, topics: num(v.topics) ? v.topics : 0 };
  throw new Error("bad_response");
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
    links: list(v.links, (x) =>
      text(x.memberId) && num(x.telegramId)
        ? { memberId: x.memberId, name: text(x.name) ? x.name : x.memberId, account: text(x.account) ? x.account : "", telegramId: x.telegramId, linkedAt: num(x.linkedAt) ? x.linkedAt : 0 }
        : null,
    ),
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
    moved: v.moved === true,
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
  return { ready: v.ready, status: v.status, bot, link: link(v.link), admin: admin(v.admin) };
}

/** A deep link only to t.me, so a changed answer cannot send the person elsewhere. */
export function parseCode(v: unknown): Code {
  if (!record(v) || !text(v.code) || !num(v.expiresAt) || !text(v.deepLink)) throw new Error("bad_response");
  const url = new URL(v.deepLink);
  if (url.protocol !== "https:" || url.hostname !== "t.me") throw new Error("bad_response");
  return { code: v.code, expiresAt: v.expiresAt, deepLink: url.toString() };
}

export function client(endpoint: string) {
  const call = (path: string, method = "GET", body?: unknown) =>
    api<unknown>(endpoint + path, { method, body: body === undefined ? undefined : JSON.stringify(body) });
  return {
    overview: async () => parseOverview(await call("")),
    issue: async () => parseCode(await call("/link", "POST")),
    confirm: (telegramId: number) => call("/link/confirm", "POST", { telegramId }),
    unlink: () => call("/link", "DELETE"),
    connect: (token: string) => call("/bot", "PUT", { token }),
    disconnect: () => call("/bot", "DELETE"),
    revoke: (memberId: string) => call(`/links/${encodeURIComponent(memberId)}`, "DELETE"),
    repeat: () => call("/repeat", "POST"),
  };
}
