import { DISK_CLEANED_MAX, DISK_COPIES_MAX, DISK_KEPT_MAX, NODE_DISK_PARTS, type DiskReport } from '@hornhoof/protocol';
import { latestReport } from './host-load.js';
import { nodeIdentity, type NodeHub, type NodeIdentity } from './hub.js';

const OWN = new Set<string>(NODE_DISK_PARTS);

/* A machine's disk from what its nodes say, each with when it said it. The disk, Docker's own and Docker's parts are the
   machine's, the same in every report, so the newest counts, the removals of Docker's parts too, which every node repeats;
   what each node measures in its own folder, removes from it and keeps there adds up. The machine is short of space while
   any of its nodes is, since the first of them said so. */
export function machineDisk(said: { at: number; disk?: DiskReport | undefined }[]): DiskReport | undefined {
  const reports = said.flatMap(s => (s.disk ? [{ at: s.at, disk: s.disk }] : []));
  const newest = latestReport(reports)?.disk;
  if (!newest) return undefined;
  const disks = reports.map(r => r.disk);
  const machine = Object.fromEntries(Object.entries(newest.parts).filter(([part]) => !OWN.has(part)));
  const { copies: _newestCopies, kept: _newestKept, ...base } = newest;
  void _newestCopies;
  void _newestKept;
  return { ...base, parts: { ...machine, ...ownSums(disks) }, low: lowSince(disks), cleaned: cleanedOf(disks, newest), ...keptOf(disks), ...copiesOf(disks) };
}

/* What the nodes measure in their own folders, added up; a part none of them measured is left out. */
function ownSums(disks: DiskReport[]): DiskReport['parts'] {
  return Object.fromEntries(
    NODE_DISK_PARTS.flatMap(part => {
      const measured = disks.flatMap(disk => (disk.parts[part] === undefined ? [] : [disk.parts[part]]));
      return measured.length ? [[part, measured.reduce((sum, bytes) => sum + bytes, 0)] as const] : [];
    }),
  );
}

/* Since when the first of the nodes that are low said so; none while no node is. */
function lowSince(disks: DiskReport[]): DiskReport['low'] {
  const since = disks.flatMap(disk => (disk.low ? [disk.low.since] : [])).toSorted((a, b) => Date.parse(a) - Date.parse(b))[0];
  return since ? { since } : null;
}

/* The removals of Docker's parts from the newest report, as every node repeats them, and every node's own, newest first. */
const cleanedOf = (disks: DiskReport[], newest: DiskReport): DiskReport['cleaned'] =>
  disks
    .flatMap(disk => disk.cleaned.filter(c => disk === newest || OWN.has(c.part)))
    .toSorted((a, b) => Date.parse(b.at) - Date.parse(a.at))
    .slice(0, DISK_CLEANED_MAX);

/* What every node keeps, the biggest first; nothing said while no node says it. */
const keptOf = (disks: DiskReport[]): Pick<DiskReport, 'kept'> =>
  disks.some(disk => disk.kept) ? { kept: disks.flatMap(disk => disk.kept ?? []).toSorted((a, b) => b.bytes - a.bytes).slice(0, DISK_KEPT_MAX) } : {};

/* The largest active working copies across every node on the machine, deduplicated by employee and path; omitted when none. */
function copiesOf(disks: DiskReport[]): Pick<DiskReport, 'copies'> {
  if (!disks.some(disk => disk.copies?.length)) return {};
  const merged = new Map<string, NonNullable<DiskReport['copies']>[number]>();
  for (const disk of disks) {
    for (const copy of disk.copies ?? []) {
      const key = `${copy.agent}\0${copy.path}`;
      const previous = merged.get(key);
      if (!previous || copy.bytes > previous.bytes) merged.set(key, copy);
    }
  }
  const copies = [...merged.values()].toSorted((a, b) => b.bytes - a.bytes).slice(0, DISK_COPIES_MAX);
  return copies.length ? { copies } : {};
}

/* The employees' working folders of each node of a machine that says how big they are, by the plan the node serves (none
   for the machine's own node), the biggest first. */
export const machineFolders = (hub: NodeHub, nodes: { id: string; subscriptionId: string | null }[], builtin: NodeIdentity | null = null) =>
  workingFolders([
    ...nodes.map(n => ({ plan: n.subscriptionId, disk: hub.loadOf(nodeIdentity(n.id))?.disk })),
    ...(builtin ? [{ plan: null, disk: hub.loadOf(builtin)?.disk }] : []),
  ]);

/* The same from what each node said: a node that did not measure its working copies, or says nothing of its disk, has none. */
export function workingFolders(nodes: { plan: string | null; disk: DiskReport | undefined }[]): { plan: string | null; bytes: number }[] {
  return nodes
    .flatMap(({ plan, disk }) => (disk?.parts.workingCopies === undefined ? [] : [{ plan, bytes: disk.parts.workingCopies }]))
    .toSorted((a, b) => b.bytes - a.bytes);
}

/* What a machine's shared budget holds, as one company's people see it (#2374): what that company's own nodes take there,
   by kind, Docker's build cache, which every installation on the machine shares, once, and the rest, of other companies or
   installations, without their names. nodes: the reports of the company's plan nodes on the machine; a built-in node runs
   the turns of every company on its server, so its folders are nobody's by name. Nothing from a node too old to say the
   machine's budget. */
export type BudgetUse = { usedBytes: number; reservedBytes: number; sharedBytes: number; unattributedBytes: number; byCompany: { companyId: string; kind: string; bytes: number }[] };
export function budgetUse(disk: DiskReport | null | undefined, companyId: string, nodes: readonly (DiskReport | null | undefined)[]): BudgetUse | undefined {
  const machine = disk?.machine;
  if (!disk || !machine) return undefined;
  const sharedBytes = disk.parts.buildCache ?? 0;
  const ownOf = (kind: (typeof NODE_DISK_PARTS)[number]) => nodes.reduce((sum, report) => sum + (report?.parts[kind] ?? 0), 0);
  const byCompany = NODE_DISK_PARTS.flatMap(kind => (ownOf(kind) ? [{ companyId, kind, bytes: ownOf(kind) }] : [])).toSorted((a, b) => b.bytes - a.bytes || a.kind.localeCompare(b.kind));
  const own = byCompany.reduce((sum, part) => sum + part.bytes, 0);
  const { usedBytes, reservedBytes } = machine.budget;
  return { usedBytes, reservedBytes, sharedBytes, unattributedBytes: Math.max(0, usedBytes - sharedBytes - own), byCompany };
}

/* What a machine's shared budget holds as a field of its card, where its nodes say it; nothing where they do not. */
export function diskUseOf(load: { disk?: DiskReport | null | undefined } | null | undefined, companyId: string, nodes: readonly (DiskReport | null | undefined)[]): { diskUse?: BudgetUse } {
  const use = budgetUse(load?.disk, companyId, nodes);
  return use ? { diskUse: use } : {};
}
