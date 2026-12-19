// Browser preferences do not own the installation's resource limits.
// Older saved profiles may contain them. Drop those values when reading.
export type Config = { name: string; motion: boolean };
export const defaults: Config = { name: "Keel", motion: true };

export function normalise(candidate: Config): Config | undefined {
  if (typeof candidate?.name !== "string" || typeof candidate.motion !== "boolean") return;
  const name = candidate.name.trim();
  if (!/^[\p{L}\p{N} -]{2,32}$/u.test(name) || !/[\p{L}\p{N}]/u.test(name)) return;
  return { name, motion: candidate.motion };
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

// Keep user text out of the command. Serialise only integers in the same
// order as the install subcommand, after checking both ranges and grammar.
export function installCommand(instance: string | null, draft: Limits) {
  if (!validInstance(instance)) return;
  const args = [draft.cpu, draft.memory, draft.disk];
  if (args.some((value) => !value || /\D/.test(value))) return;
  const cpu = Number(draft.cpu),
    memory = Number(draft.memory),
    disk = Number(draft.disk);
  if (!integer(cpu, 10, 100) || !integer(memory, 10, 100) || !integer(disk, 1, 4096)) return;
  return (
    "HORNHOOF_INSTANCE=" +
    instance +
    " sh ~/Downloads/hornhoof-keel.sh install " +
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
