import { api, apiCode } from "#api";
import type { ModelOption, TokenPeriods } from "@contract";
import { endpoint } from "./client";

/**
 * The provider API of an installation: the local one, or the one of a connected machine.
 * `machines` is the base URL of the machines API; the host knows it (the machines slice exports it).
 */
export function providerBackend(machines: string) {
  return (id?: string) => {
    if (id === "local") return endpoint;
    if (id && /^[a-f0-9]{64}$/.test(id)) return machines + "/" + id + "/providers";
    throw Error("Unknown installation");
  };
}

/** The models an enabled connection offers, read from its installation's provider API (`base`); none for a disabled one. */
export async function listModels(
  base: string,
  account: { enabled: boolean; profileId?: string },
  signal: AbortSignal,
): Promise<ModelOption[]> {
  if (!account.enabled || !account.profileId) return [];
  const reply = await api<{ models?: ModelOption[] }>(base + "/models", {
    headers: { "X-Hornhoof-Profile": account.profileId },
    signal,
  });
  return Array.isArray(reply?.models) ? reply.models : [];
}

/**
 * The tokens a subscription used, "today" from the viewer's midnight. A busy first scan and a count still going on
 * are asked again while the card waits: figures that are not whole are never shown.
 */
export async function readTokens(base: string, account: { profileId?: string }, signal: AbortSignal) {
  if (!account.profileId) return;
  const midnight = Math.floor(new Date().setHours(0, 0, 0, 0) / 1000);
  const headers = { "X-Hornhoof-Profile": account.profileId, "X-Hornhoof-Since": String(midnight) };
  for (let wait = 250; !signal.aborted; wait *= 2) {
    try {
      const answer = await api<TokenPeriods & { counting?: boolean }>(base + "/tokens", { headers, signal });
      if (!answer.counting) return answer;
    } catch (error) {
      if (apiCode(error) !== "busy" || wait > 4000) throw error;
    }
    await new Promise((done) => setTimeout(done, Math.min(wait, 4000)));
  }
}
