import { api, ApiError } from "#api";
import type { Language } from "#locale";
import { copy } from "./copy";
import type { Session } from "@contract";

export const endpoint = "/api/shared/membership";
export type Pending = { id: string; email: string; expiresAt: number; login?: boolean };
export type Issued = { invitation: Pending; token: string };
export type Entry = "login" | "accept" | "setup";

export function post<T>(
  action: Entry | "local" | "logout" | "invitations" | "revoke" | "remove" | "redeem" | "profile" | "email",
  body: object = {},
  signal?: AbortSignal,
) {
  return api<T>(endpoint + "/" + action, { method: "POST", body: JSON.stringify(body), signal });
}

/** F101: the captain takes a person's account out of the project. */
export const removePerson = (id: string) => post<void>("remove", { id });

export function problem(error: unknown, action?: Entry | "invite") {
  if (!(error instanceof ApiError)) return "unavailable";
  switch (error.status) {
    case 401:
      return "expired";
    case 403:
      return action === "invite" ? "ownerOnly" : "badLink";
    case 409:
      return action === "invite" ? "dup" : "conflict";
    case 421:
      return "elsewhere";
    case 422:
      return action === "login" || action === "invite" ? "emailError" : "invalid";
    case 429:
      return "slow";
    case 507:
      return "storage";
    default:
      return "unavailable";
  }
}
export type Problem = ReturnType<typeof problem>;
export function message(error: unknown, language: Language = "en") {
  return copy[language][problem(error)];
}

export function origin(local: string, publicUrl?: string) {
  if (publicUrl) {
    try {
      const url = new URL(publicUrl);
      if (url.protocol === "https:" && !url.username && !url.password)
        return { value: url.origin, local: false };
    } catch {
      /* Invalid external addresses never receive an invitation. */
    }
  }
  return { value: local, local: true };
}

export function invitation(base: string, token: string, login = false) {
  if (!/^[-_a-zA-Z0-9]{43}$/.test(token)) throw Error(copy.en.badLink);
  return new URL((login ? "/#login=" : "/#invite=") + token, base).href;
}

export function entry(session: Session, token?: string): Entry {
  return token ? "accept" : session.setup ? "setup" : "login";
}

/** The local desktop opens its existing project in this tab. Explicit invitations keep their own flow. */
export async function currentSession(signal?: AbortSignal, invitation = false) {
  const session = await api<Session>(endpoint, { signal });
  if (invitation || session.user || session.setup || session.external || session.closed)
    return session;
  return post<Session>("local", {}, signal);
}

/** A session from a one-time login ticket. */
export const redeemLogin = (token: string, signal?: AbortSignal) => post<Session>("redeem", { token }, signal);
/** The first owner of an installation. */
export const registerOwner = (profile: { name: string; email: string }) => post<Session>("setup", profile);
/** Rename the signed-in user. A different address requires a confirmation link. */
export const updateProfile = (profile: { name: string; email: string }) => post<Session>("profile", profile);
/** Whoever leaves comes back by mail, so without it leaving is not offered. */
export const mayLeave = (session: Session) => !!session.mailReady;
/** Signs the browser out. */
export const signOut = () => post("logout");
/** The one-time login ticket in the address, if any. */
export const loginTicket = (hash: string) => /^#login=(.+)$/.exec(hash)?.[1];
/** The invitation token in the address, if any. */
export const inviteToken = (hash: string) => /^#invite=(.+)$/.exec(hash)?.[1];
