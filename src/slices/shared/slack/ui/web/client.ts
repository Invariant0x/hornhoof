import { api } from "#api";
import type { Language } from "#locale";

export type LinkState =
  | { state: "none" }
  | { state: "pending"; slackId: string; slackName: string; expiresAt: number }
  | { state: "linked"; slackId: string; linkedAt: number; threads: number };

export type Channel = { channelId: string; name: string; reason: string };

export type Admin = {
  tokenStored: boolean;
  privateStorage: boolean;
  links: { memberId: string; name: string; slackId: string; linkedAt: number }[];
  channels: Channel[];
  stuck: { incoming: number; outgoing: number };
  refused: { name: string; reason: string }[];
};

export type Overview = {
  ready: boolean;
  status: string;
  sending: boolean;
  app: { team: string; botName: string; url: string } | null;
  link: LinkState;
  admin?: Admin;
};

export type Code = { code: string; expiresAt: number; instruction: string };

const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function link(v: unknown): LinkState {
  if (!record(v)) throw new Error("bad_response");
  if (v.state === "none") return { state: "none" };
  if (v.state === "pending" && text(v.slackId) && text(v.slackName) && num(v.expiresAt))
    return { state: "pending", slackId: v.slackId, slackName: v.slackName, expiresAt: v.expiresAt };
  if (v.state === "linked" && text(v.slackId) && num(v.linkedAt))
    return { state: "linked", slackId: v.slackId, linkedAt: v.linkedAt, threads: num(v.threads) ? v.threads : 0 };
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
    privateStorage: v.privateStorage === true,
    links: list(v.links, (x) =>
      text(x.memberId) && text(x.slackId)
        ? { memberId: x.memberId, name: text(x.name) ? x.name : x.memberId, slackId: x.slackId, linkedAt: num(x.linkedAt) ? x.linkedAt : 0 }
        : null,
    ),
    channels: list(v.channels, (x) =>
      text(x.channelId)
        ? {
            channelId: x.channelId,
            name: text(x.name) ? x.name : x.channelId,
            reason: text(x.reason) ? x.reason : "",
          }
        : null,
    ),
    stuck: {
      incoming: num(w.incoming) ? w.incoming : 0,
      outgoing: num(w.outgoing) ? w.outgoing : 0,
    },
    refused: list(v.refused, (x) => (text(x.name) && text(x.reason) ? { name: x.name, reason: x.reason } : null)),
  };
}

/** Checks the answer of `GET /` before anything is shown. */
export function parseOverview(v: unknown): Overview {
  if (!record(v) || typeof v.ready !== "boolean" || !text(v.status)) throw new Error("bad_response");
  const app = record(v.app) && text(v.app.team) && text(v.app.botName) ? { team: v.app.team, botName: v.app.botName, url: text(v.app.url) ? v.app.url : "" } : null;
  return { ready: v.ready, status: v.status, sending: v.sending === true, app, link: link(v.link), admin: admin(v.admin) };
}

export function parseCode(v: unknown): Code {
  if (!record(v) || !text(v.code) || !num(v.expiresAt) || !text(v.instruction)) throw new Error("bad_response");
  return { code: v.code, expiresAt: v.expiresAt, instruction: v.instruction };
}

export function client(endpoint: string) {
  const call = (path: string, method = "GET", body?: unknown) =>
    api<unknown>(endpoint + path, { method, body: body === undefined ? undefined : JSON.stringify(body) });
  return {
    overview: async () => parseOverview(await call("")),
    issue: async () => parseCode(await call("/link", "POST")),
    confirm: (slackId: string) => call("/link/confirm", "POST", { slackId }),
    unlink: () => call("/link", "DELETE"),
    connect: (token: string) => call("/app", "PUT", { token }),
    disconnect: () => call("/app", "DELETE"),
    revoke: (memberId: string) => call(`/links/${encodeURIComponent(memberId)}`, "DELETE"),
    /** The bot says its own lines in the language of the screen the press was made on. */
    repeat: (language: Language) => call("/repeat", "POST", { language }),
  };
}
