import { READ_LIMIT_MS, api, bounded, isRecord, listOf } from "#api";
import type { Language } from "#locale";

export type LinkState =
  | { state: "none" }
  | { state: "pending"; slackId: string }
  | { state: "linked" };

export type Admin = {
  noFiles: boolean;
  privateStorage: boolean;
  links: { memberId: string; name: string }[];
  channels: { channelId: string; name: string; reason: string }[];
  stuck: { incoming: number; outgoing: number };
  unknown: { id: string; to: string; at: number; text: string | null }[];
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

export type Code = { instruction: string };

const text = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function link(v: unknown): LinkState {
  if (!isRecord(v)) throw new Error("bad_response");
  if (v.state === "none") return { state: "none" };
  if (v.state === "pending" && text(v.slackId)) return { state: "pending", slackId: v.slackId };
  if (v.state === "linked") return { state: "linked" };
  throw new Error("bad_response");
}

function admin(v: unknown): Admin | undefined {
  if (v === undefined) return undefined;
  if (!isRecord(v) || !isRecord(v.stuck)) throw new Error("bad_response");
  const w = v.stuck;
  return {
    noFiles: v.noFiles === true,
    privateStorage: v.privateStorage === true,
    links: listOf(v.links, (x) => (text(x.memberId) ? { memberId: x.memberId, name: text(x.name) ? x.name : x.memberId } : null)),
    channels: listOf(v.channels, (x) =>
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
    unknown: listOf(v.unknown, (x) => (text(x.id) && text(x.to) && num(x.at) ? { id: x.id, to: x.to, at: x.at, text: text(x.text) ? x.text : null } : null)),
    refused: listOf(v.refused, (x) => (text(x.name) && text(x.reason) ? { name: x.name, reason: x.reason } : null)),
  };
}

/** Checks the answer of `GET /` before anything is shown. */
export function parseOverview(v: unknown): Overview {
  if (!isRecord(v) || typeof v.ready !== "boolean" || !text(v.status)) throw new Error("bad_response");
  const app = isRecord(v.app) && text(v.app.team) && text(v.app.botName) ? { team: v.app.team, botName: v.app.botName, url: text(v.app.url) ? v.app.url : "" } : null;
  return { ready: v.ready, status: v.status, sending: v.sending === true, app, link: link(v.link), admin: admin(v.admin) };
}

export function parseCode(v: unknown): Code {
  if (!isRecord(v) || !text(v.instruction)) throw new Error("bad_response");
  return { instruction: v.instruction };
}

export function client(endpoint: string) {
  const send = (path: string, method: string, body?: unknown, signal?: AbortSignal) =>
    api<unknown>(endpoint + path, { method, body: body === undefined ? undefined : JSON.stringify(body), signal });
  const call = (path: string, method = "GET", body?: unknown) => send(path, method, body, bounded(undefined, READ_LIMIT_MS));
  return {
    overview: async (signal?: AbortSignal) => parseOverview(await api<unknown>(endpoint, { signal: bounded(signal, READ_LIMIT_MS) })),
    issue: async () => parseCode(await call("/link", "POST")),
    confirm: (slackId: string) => call("/link/confirm", "POST", { slackId }),
    unlink: () => call("/link", "DELETE"),
    connect: (token: string) => call("/app", "PUT", { token }),
    disconnect: () => call("/app", "DELETE"),
    revoke: (memberId: string) => call(`/links/${encodeURIComponent(memberId)}`, "DELETE"),
    /** The bot says its own lines in the language of the screen the press was made on. Making every channel takes
     * as long as Slack does. */
    repeat: (language: Language) => send("/repeat", "POST", { language }),
  };
}
