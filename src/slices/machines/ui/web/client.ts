import { api } from "#api";
import type { Machine } from "@contract";
export const endpoint = "/api/workspace/machines";

export type MachineDirectory = {
  ready: boolean;
  origin?: string | null;
  expiresAt?: number | null;
  remotes: Machine[];
  peers: {
    id: string;
    name: string;
    online: boolean;
    profiles: string[];
    allowNew: boolean;
    allowLocalModels?: boolean;
  }[];
  profiles: { id: string; name: string; kind: string }[] | null;
};
export function directory(signal?: AbortSignal) {
  return api<MachineDirectory>(endpoint, { signal });
}
export async function listMachines(signal?: AbortSignal): Promise<Machine[]> {
  return (await api<Pick<MachineDirectory, "remotes">>(endpoint + "?inventory=true", { signal })).remotes;
}
export function command<T = void>(action: "issue" | "revoke" | "pair" | "cancel", body: object = {}) {
  return api<T>(endpoint + "/" + action, { method: "POST", body: JSON.stringify(body) });
}

/** The list kept after a refresh: the same list (so nothing re-renders) when the machines did not change. */
export function keepMachines(old: Machine[] | undefined, nodes: Machine[]): Machine[] {
  return old && JSON.stringify(old) === JSON.stringify(nodes) ? old : nodes;
}

/** The list after a failed refresh: every machine shown offline; nothing before the first list. */
export function allOffline(old: Machine[] | undefined): Machine[] | undefined {
  return old?.map((m) => ({ ...m, online: false }));
}

/** How often the machines are listed: faster while the crew or subscriptions screen is open. */
export const listingInterval = (listing: boolean) => (listing ? 20000 : 12000);
