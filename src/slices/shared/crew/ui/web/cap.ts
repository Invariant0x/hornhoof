import type { Connection, Directory, UsageLimits } from "@contract";
import { displayName, displayProvider } from "./catalog";
import { crewCopyFor } from "./crewCopy";
import { sameSubscription } from "./entries";

// F45: the share of a subscription this project may use, and where its agents go past it.

/** Whole percent 1..100; anything else, and an absent value, is no cap. */
export const capOf = ({ cap }: Connection) =>
  cap !== undefined && Number.isInteger(cap) && cap >= 1 && cap < 100 ? cap : 100;

export const measured = (limits: UsageLimits) => Number.isFinite(limits.window) || Number.isFinite(limits.week);

/** The group whose figures stand for the subscription: the overall percentage may belong to a secondary one. */
export function primaryGroup<G extends { name: string }>(subscription: Connection, groups: readonly G[]) {
  return subscription.provider === "Antigravity" ? groups.find((g) => /\bgemini\b/i.test(g.name)) : groups[0];
}

/** By the figure the server holds the threshold against (`providers`), never recounted from what is drawn. */
export function atCap(subscription: Connection) {
  const used = subscription.limits?.used;
  return used !== undefined && used >= capOf(subscription);
}

export const reserveCandidates = (data: Directory, subscription: Connection) =>
  data.subscriptions.filter(
    (c) => !sameSubscription(c, subscription) && c.enabled && !!c.profileId && c.machineId === subscription.machineId,
  );

/** The providers that tell their usage; an API key or a local model tells none, so nothing says it is spent. */
const TELLS_USAGE = ["Codex", "Claude", "Antigravity", "Grok", "GLM"];

/** As the server moves an agent (`reserve.rs`): a provider that tells usage is free only by a known figure. */
function room(reserve: Connection): "free" | "full" | "unknown" {
  if (!TELLS_USAGE.includes(displayProvider(reserve.provider))) return "free";
  if (reserve.limits?.used === undefined) return "unknown";
  return atCap(reserve) ? "full" : "free";
}

/** Whether every agent of the subscription already sits on the reserve: the server leaves them there. */
function movedOver(data: Directory, subscription: Connection, reserve: Connection) {
  const theirs = data.members.filter(
    (m) => !m.excluded && (m.subscriptionId === subscription.id || m.homeSubscriptionId === subscription.id),
  );
  return theirs.length > 0 && theirs.every((m) => m.subscriptionId === reserve.id);
}

/**
 * What the agents of a subscription do now: nothing to say, on pause, on the reserve, or waiting until the usage
 * of the reserve is known.
 */
export function capState(data: Directory, subscription: Connection) {
  if (!subscription.enabled || !atCap(subscription)) return undefined;
  const spent = capOf(subscription) === 100;
  const reserve = reserveCandidates(data, subscription).find((c) => c.id === subscription.reserveId);
  const left = reserve && room(reserve);
  if (reserve && (left === "free" || (left === "unknown" && movedOver(data, subscription, reserve))))
    return { spent, reserve };
  return { spent, waiting: left === "unknown" ? reserve : undefined };
}

/** Why a letter to this agent waits, when the cap is the reason: it stands at it with no reserve to go to. */
export function capWait(data: Directory, agentId: string, language: Parameters<typeof crewCopyFor>[0]) {
  const agent = data.members.find((m) => m.id === agentId);
  const subscription = data.subscriptions.find((s) => s.id === agent?.subscriptionId);
  const state = agent && subscription && capState(data, subscription);
  if (!state || state.reserve || state.waiting?.limitsState === "loading") return undefined;
  const words = crewCopyFor(language);
  return (state.spent ? words.waitSpent : words.waitCap)
    .replace("{name}", displayName(subscription))
    .replace("{n}", String(capOf(subscription)))
    .replace("{agent}", agent.name);
}

/** A threshold of the captain's own that is reached: only these are read on every panel, so it does not come and go. */
export const capNews = (data: Directory, language: Parameters<typeof crewCopyFor>[0]) =>
  data.members
    .filter((m) => !m.excluded && data.subscriptions.some((s) => s.id === m.subscriptionId && capOf(s) < 100))
    .map((m) => capWait(data, m.id, language))
    .find(Boolean);
