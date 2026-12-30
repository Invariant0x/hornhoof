import { releaseInstaller } from "#api";

// Browser preferences do not own the installation's resource limits.
// Older saved profiles may contain them. Drop those values when reading.
export type Config = { name: string; motion: boolean };
export const defaults: Config = { name: "Keel", motion: true };

export function normalise(candidate: Config): Config | undefined {
  const name = candidate.name.trim();
  if (!/^[\p{L}\p{N} -]{2,32}$/u.test(name) || !/[\p{L}\p{N}]/u.test(name)) return;
  return { name, motion: candidate.motion };
}

/** A member cannot rename the ship, so only their star motion is taken from the form: the name is the saved one,
 *  even when it is still empty. The owner's new name is validated; an unchanged saved name is kept as it is, because the server
 *  checks only a changed name ("a goal saved under an older rule stays editable") and still refuses an empty or over-long one. */
export function submission(draft: Config, saved: Config, participant: boolean): Config | undefined {
  if (participant) return { name: saved.name, motion: draft.motion };
  if (draft.name === saved.name && saved.name.trim() && [...saved.name].length <= 32)
    return { name: saved.name, motion: draft.motion };
  return normalise(draft);
}

/** The server version as text, or "" when the reply is not a usable version. */
function versionText(reply: { version?: unknown } | null | undefined): string {
  return typeof reply?.version === "string" ? reply.version.trim() : "";
}

export type AboutState = { kind: "loading" } | { kind: "version"; text: string } | { kind: "error" };

/** The version page: waiting for the answer (`undefined`), a usable version, or anything else as an error. */
export function aboutState(reply: { version?: unknown } | null | undefined): AboutState {
  if (reply === undefined) return { kind: "loading" };
  const text = versionText(reply);
  return text ? { kind: "version", text } : { kind: "error" };
}

export type Installation = {
  instance: string | null;
  machine: string | null;
  cpuPercent: number | null;
  ramPercent: number | null;
  quotaBytes: number | null;
};
export type Limits = { cpu: string; memory: string; disk: string };
export const GiB = 2 ** 30;
export function validInstance(id: unknown): id is string {
  return (
    typeof id === "string" &&
    id.length <= 32 &&
    /^[a-z]/.test(id) &&
    !/[^a-z0-9-]/.test(id) &&
    !id.endsWith("-") &&
    !id.includes("--")
  );
}

function integer(n: unknown, low: number, high: number) {
  return typeof n === "number" && Number.isInteger(n) && n >= low && n <= high;
}

export function initialLimits(data: Installation): Limits {
  const disk = typeof data.quotaBytes === "number" ? data.quotaBytes / GiB : null;
  return {
    cpu: integer(data.cpuPercent, 10, 100) ? String(data.cpuPercent) : "",
    memory: integer(data.ramPercent, 10, 100) ? String(data.ramPercent) : "",
    disk: integer(disk, 1, 4096) ? String(disk) : "",
  };
}

/** The file quota as text: whole GiB as GiB, otherwise exact bytes; no text for anything that is not a positive exact integer. */
export function quotaText(quota: unknown, words: { gib: string; bytes: string }, language: string): string | undefined {
  if (typeof quota !== "number" || !Number.isSafeInteger(quota) || quota <= 0) return undefined;
  return quota % GiB === 0 ? quota / GiB + " " + words.gib : quota.toLocaleString(language) + " " + words.bytes;
}

// Keep user text out of the command. Serialise only integers in the same
// order as the install subcommand, after checking both ranges and grammar.
export function installCommand(instance: string | null, draft: Limits, version: string | undefined) {
  const file = releaseInstaller(version);
  if (!file || !validInstance(instance)) return;
  const args = [draft.cpu, draft.memory, draft.disk];
  if (args.some((value) => !value || /\D/.test(value))) return;
  const cpu = Number(draft.cpu),
    memory = Number(draft.memory),
    disk = Number(draft.disk);
  if (!integer(cpu, 10, 100) || !integer(memory, 10, 100) || !integer(disk, 1, 4096)) return;
  // The installer of the version that runs: it sets the limits and changes nothing else.
  return (
    `curl -fsSL ${file.unix} | HORNHOOF_INSTANCE=` +
    instance +
    " sh -s -- install " +
    [cpu, memory, disk].join(" ")
  );
}

/// The save is reported to the person only after the host says it happened: a refused or failed
/// write must not look saved, and the typed values stay in the form for another try.
export async function saveResult(
  onSave: (next: Config) => boolean | Promise<boolean>,
  next: Config,
): Promise<"saved" | "failed"> {
  try {
    return (await onSave(next)) ? "saved" : "failed";
  } catch {
    return "failed";
  }
}
