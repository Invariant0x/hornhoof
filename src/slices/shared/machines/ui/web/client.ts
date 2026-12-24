import { api } from "#api";
import type { Machine, MachineResources } from "@contract";
import type { FleetMachine, You } from "./model";
export const endpoint = "/api/shared/machines";

export function machinesOf(list: Fleet): Machine[] {
  return list.machines.flatMap(({ id, name, ownerId, online, revoked }) =>
    revoked ? [] : [{ id, name, ownerId, online, platform: "Docker" }]);
}
export type OnResources = (resources: Record<string, MachineResources>) => void;
export function resourcesOf({ local, machines }: Fleet): Record<string, MachineResources> {
  const result: Record<string, MachineResources> = {};
  if (local) result.local = local;
  for (const { id, resources, revoked } of machines) {
    if (!revoked && resources) result[id] = resources;
  }
  return result;
}
export async function listMachines(signal?: AbortSignal, onResources?: OnResources): Promise<Machine[]> {
  const current = await fleet(signal);
  if (!signal?.aborted) onResources?.(resourcesOf(current));
  return machinesOf(current);
}

const fleetPath = endpoint + "/fleet";
export type Fleet = { local?: MachineResources; machines: FleetMachine[]; you: You };
export const fleet = (signal?: AbortSignal) => api<Fleet>(endpoint, { signal });
/** The end of the person's own code, never the code. */
export const fleetCode = (signal?: AbortSignal) => api<{ expiresAt: number | null }>(fleetPath + "/code", { signal });
const post = <T = void>(action: string, body: object) =>
  api<T>(fleetPath + "/" + action, { method: "POST", body: JSON.stringify(body) });
/** The code is shown once, here, with the address of the project it is for. */
export const issueCode = () => post<{ code: string; origin: string; server: string; expiresAt: number; fingerprint?: string; installer?: string }>("code", {});
export const revokeMachine = (machine: string) => post("revoke", { machine });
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
