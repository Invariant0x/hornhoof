import { api, ApiError } from "#api";
import { copy } from "./copy";
import type { Session } from "@contract";

export const endpoint = "/api/shared/membership";
export type Pending = { id: string; email: string; expiresAt: number; login?: boolean };
export type Issued = { invitation: Pending; token: string };
export type Entry = "login" | "accept";

export function post<T>(
  action: "accept" | "setup" | "local" | "logout" | "invitations" | "revoke" | "remove" | "redeem" | "profile" | "password" | "login",
  body: object = {},
  signal?: AbortSignal,
) {
  return api<T>(endpoint + "/" + action, { method: "POST", body: JSON.stringify(body), signal });
}

/** F101: the captain takes a person's account out of the project. */
export const removePerson = (id: string) => post<void>("remove", { id });

export function problem(error: unknown, action?: Entry | "invite") {
  if (!(error instanceof ApiError)) return "unavailable";
  // Another window signed in meanwhile: the invitation waits until this browser signs out.
  if (error.code === "signed_in") return "leaveToAccept";
  switch (error.status) {
    case 401:
      return "expired";
    case 403:
      return action === "invite" ? "ownerOnly" : action === "login" ? "wrong" : "badLink";
    case 409:
      return action === "invite" ? "dup" : "unavailable";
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
export const registerOwner = (profile: { name: string; email: string; password: string }) =>
  post<Session>("setup", profile);
/** The signed-in person's new password; `current` is asked only of somebody signed in from outside who has one. */
export const setPassword = (password: string, current = "") => post<Session>("password", { password, current });
/** The signed-in person's name and address; `current` is asked for a new address as it is for a new password. */
export const updateProfile = (profile: { name: string; email: string; current?: string }) => post<Session>("profile", profile);
/** Whoever leaves comes back by password, so without one leaving is not offered. */
export const mayLeave = (session: Session) => !!session.password;
/** Signs the browser out. */
export const signOut = () => post("logout");
/** The one-time login ticket in the address, if any. */
export const loginTicket = (hash: string) => /^#login=(.+)$/.exec(hash)?.[1];
/** The invitation token in the address, if any. */
export const inviteToken = (hash: string) => /^#invite=(.+)$/.exec(hash)?.[1];
