// The pure rules of the machines screen: how a share and the command are made, and which
// of the fleet's actions the screen offers a person. The server holds the same rules and decides; this only keeps the screen honest.

import type { MachineResources } from "@contract";

export type FleetMachine = {
  resources?: MachineResources;
  id: string;
  name: string;
  ownerId: string;
  cpuPercent: number;
  ramPercent: number;
  online: boolean;
  revoked: boolean;
  agents: string[];
  /** How much of what the machine gives is taken, in whole percent. */
  used: { cpuPercent: number; ramPercent: number };
};
/** The line of how much is taken, from the words of the language with {cpu} and {ram} in them. */
export const usedLine = (template: string, used: FleetMachine["used"]) =>
  template.replace("{cpu}", String(used.cpuPercent)).replace("{ram}", String(used.ramPercent));
export type You = { id: string; owner: boolean };

export const SHARE_MIN = 10;
export const SHARE_MAX = 100;
export const SHARE_DEFAULT = 50;
/** A share of the computer for the agents the crew puts on it: a whole number from 10 to 100, nothing else. */
export function parseShare(raw: string): number | undefined {
  if (!/^[1-9][0-9]{1,2}$/.test(raw)) return;
  const n = Number(raw);
  return n >= SHARE_MIN && n <= SHARE_MAX ? n : undefined;
}

/** The subcommand of the launcher that joins the project (the launcher itself is another step). */
export const JOIN_SUBCOMMAND = "join";
const HOST = "[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)*";
const PUBLIC_ORIGIN = new RegExp(`^https://${HOST}(?::([0-9]{1,5}))?$`);
const OCTET = "(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])";
const CODE = /^[A-Za-z0-9_-]{43}$/;
function validOrigin(origin: unknown): origin is string {
  if (typeof origin !== "string" || origin.length > 253) return false;
  const match = PUBLIC_ORIGIN.exec(origin);
  return !!match && (match[1] === undefined || (Number(match[1]) >= 1 && Number(match[1]) <= 65535));
}
// The address of the door of the machines: https, the address of an interface in a private network or on this computer, and a port.
const DOOR_V4 = new RegExp(
  `^https://(?:127(?:\\.${OCTET}){3}|10(?:\\.${OCTET}){3}|172\\.(?:1[6-9]|2[0-9]|3[01])(?:\\.${OCTET}){2}|192\\.168(?:\\.${OCTET}){2}):([0-9]{1,5})$`,
);
const DOOR_V6 = /^https:\/\/\[(?:::1|f[cd][0-9a-f]{2}(?::{1,2}[0-9a-f]{1,4}){0,7}(?:::)?)\]:([0-9]{1,5})$/;
const PRINT = /^[0-9a-f]{64}$/;
function validDoor(origin: unknown): origin is string {
  if (typeof origin !== "string" || origin.length > 100 || origin.includes(":::")) return false;
  const port = (DOOR_V4.exec(origin) ?? DOOR_V6.exec(origin))?.[1];
  return port !== undefined && Number(port) >= 1 && Number(port) <= 65535;
}
function validShare(n: unknown): n is number {
  return typeof n === "number" && Number.isInteger(n) && n >= SHARE_MIN && n <= SHARE_MAX;
}
/**
 * The one line the person runs on their computer: only the checked address, the id of the server (64 lower-case hex, the digest of its
 * key: the computer signs for it and trusts only its signature), the checked code and two checked shares. With the print
 * of the key of the door of the machines it is the address of that door (https, the address of an interface, a port), and the print
 * (64 lower-case hex) goes between the code and the shares.
 */
export function joinCommand(
  origin: unknown,
  server: unknown,
  code: unknown,
  cpu: unknown,
  ram: unknown,
  fingerprint?: unknown,
  windows = false,
  installer: unknown = origin,
): string | undefined {
  if (typeof server !== "string" || !PRINT.test(server)) return;
  if (typeof code !== "string" || !CODE.test(code)) return;
  if (!validShare(cpu) || !validShare(ram)) return;
  if (!validOrigin(installer)) return;
  if (fingerprint === undefined ? !validOrigin(origin) : !validDoor(origin) || typeof fingerprint !== "string" || !PRINT.test(fingerprint)) return;
  const args = [JOIN_SUBCOMMAND, origin, server, code, fingerprint, cpu, ram].filter((part) => part !== undefined);
  // The installer request is anonymous. The join secret only goes to the local launcher.
  if (windows) {
    const quoted = args.map((part) => `'${part}'`).join(" ");
    return `& ([scriptblock]::Create((Invoke-RestMethod '${installer}/install.ps1'))) '${installer}' ${quoted}`;
  }
  return `curl -fsS '${installer}/install.sh' | bash -s -- '${installer}' ${args.join(" ")}`;
}

export const canRevoke = (machine: FleetMachine) => !machine.revoked;
