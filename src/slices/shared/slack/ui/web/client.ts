import { READ_LIMIT_MS, api, bounded } from "#api";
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

const ROOT = "/api/shared/slack";

const send = <T>(path: string, method: string, body?: unknown, signal?: AbortSignal) =>
  api<T>(ROOT + path, { method, body: JSON.stringify(body), signal });
const call = <T>(path: string, method: string, body?: unknown) => send<T>(path, method, body, bounded(undefined, READ_LIMIT_MS));

export const slack = {
  overview: (signal?: AbortSignal) => api<Overview>(ROOT, { signal: bounded(signal, READ_LIMIT_MS) }),
  issue: () => call<Code>("/link", "POST"),
  confirm: (slackId: string) => call("/link/confirm", "POST", { slackId }),
  unlink: () => call("/link", "DELETE"),
  connect: (token: string) => call("/app", "PUT", { token }),
  disconnect: () => call("/app", "DELETE"),
  revoke: (memberId: string) => call(`/links/${encodeURIComponent(memberId)}`, "DELETE"),
  /** The bot says its own lines in the language of the screen the press was made on. Making every channel takes
   * as long as Slack does. */
  repeat: (language: Language) => send("/repeat", "POST", { language }),
};
