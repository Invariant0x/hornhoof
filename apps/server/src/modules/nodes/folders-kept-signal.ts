import type { DiskReport } from '@hornhoof/protocol';
import { and, eq, inArray, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, machines } from '../../db/schema.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { machineNodes, machineState } from '../testruns/load.js';
import { builtinOf, ownBuiltin } from './hub.js';

/* Operations hears of the folders of employees who no longer work on a machine that its node keeps, as work in them is on no
   remote: a node takes such a folder away by itself only once everything in it is pushed, so one that stays needs someone
   to get the work where it belongs. Each folder is told once while it stays, and again if it stays once more after it was
   cleared. A node names these folders in its disk report with no task, unlike the worktrees of closed tasks. */

const told = new WeakMap<object, Map<string, Set<string>>>();

const DISK_GB = 1_000_000_000;
const gbText = (bytes: number) => `${Math.round((bytes / DISK_GB) * 10) / 10} GB`;
const WHY: Record<NonNullable<DiskReport['kept']>[number]['why'], string> = {
  uncommitted: 'changes or files not committed',
  unpushed: 'commits on no remote',
  ignored: 'files git ignores that no remote has',
};

type Kept = NonNullable<DiskReport['kept']>[number];
type Place = { key: string; label: string; kept: Kept[] };
type Responder = { id: string } | null;

type MachineRow = { id: string; networkId: string | null };

/* What one of the company's machines keeps, as its nodes say while one of them is online. */
function machineKept(hub: Ctx['hub'], served: Awaited<ReturnType<typeof machineNodes>>, row: MachineRow): Kept[] {
  const ids = served.filter(n => n.machineId === row.id).map(n => n.id);
  const { online, load } = machineState(hub, ids, row.networkId ? builtinOf(row.networkId) : null);
  return online ? (load?.disk?.kept ?? []) : [];
}

/* What the server's own node keeps, unless its machine is one of the company's, which say it themselves. */
function ownKept(ctx: Pick<Ctx, 'hub' | 'config'>, rows: MachineRow[]): Kept[] {
  const own = ownBuiltin(ctx.config);
  const counted = own.kind === 'builtin' && rows.some(row => row.networkId === own.machine);
  if (counted || !ctx.hub.isOnline(own)) return [];
  return ctx.hub.loadOf(own)?.disk?.kept ?? [];
}

/* The folders each of the company's machines keeps for employees who work there no more, as its nodes say now. */
async function placesKeeping(ctx: Pick<Ctx, 'db' | 'hub' | 'config'>, companyId: string): Promise<Place[]> {
  const served = await machineNodes(ctx.db, companyId);
  const rows = await ctx.db
    .select({ id: machines.id, hostname: machines.hostname, networkId: machines.networkId })
    .from(machines)
    .where(and(eq(machines.companyId, companyId), isNull(machines.revokedAt)));
  const places: Place[] = rows.map(row => ({ key: `machine:${row.id}`, label: `machine ${row.hostname}`, kept: machineKept(ctx.hub, served, row) }));
  places.push({ key: 'builtin:own', label: 'the server machine', kept: ownKept(ctx, rows) });
  return places.map(place => ({ ...place, kept: place.kept.filter(entry => entry.task === null) }));
}

const entryKey = (place: Place, entry: Kept) => `${place.key}\0${entry.agent}\0${entry.path}\0${entry.why}`;

/* The employees' names by id, among the company's own. */
async function namesOf(ctx: Pick<Ctx, 'db'>, companyId: string, ids: string[]): Promise<Map<string, string>> {
  const uuids = [...new Set(ids)].filter(id => /^[0-9a-f-]{36}$/i.test(id));
  if (!uuids.length) return new Map();
  const rows = await ctx.db.select({ id: agents.id, name: agents.name }).from(agents).where(and(eq(agents.companyId, companyId), inArray(agents.id, uuids)));
  return new Map(rows.map(row => [row.id, row.name]));
}

function promptFor(place: Place, entries: Kept[], names: Map<string, string>): string {
  const lines = entries.map(entry => {
    const who = names.has(entry.agent) ? `${names.get(entry.agent)!} (${entry.agent})` : entry.agent;
    const files = entry.ignored?.length ? `; ${entry.ignored.join(', ')}` : '';
    return `- ${who}, ${entry.path}: ${WHY[entry.why]}, ${gbText(entry.bytes)}${files}`;
  });
  return (
    `Hornhoof: ${place.label} keeps the folders of employees who no longer work on it, because work in them is on no remote:\n${lines.join('\n')}\n` +
    `The node takes such a folder away by itself only once everything in it is pushed. Get the work onto the employee's branch on its remote, or into its task as files, or ask the employee's head what to keep. ` +
    `Do not delete a folder yourself: that loses work for good and needs the owner's recorded consent.`
  );
}

/* Tells Operations once of each such folder, one turn for each machine that keeps new ones. */
export async function tellOfFoldersKept(ctx: Ctx, companyId: string, responder: () => Promise<Responder>): Promise<void> {
  const byCompany = told.get(ctx) ?? new Map<string, Set<string>>();
  told.set(ctx, byCompany);
  const sent = byCompany.get(companyId) ?? new Set<string>();
  byCompany.set(companyId, sent);
  const places = await placesKeeping(ctx, companyId);
  const current = new Set(places.flatMap(place => place.kept.map(entry => entryKey(place, entry))));
  for (const key of [...sent]) if (!current.has(key)) sent.delete(key);
  const due = places.map(place => ({ place, entries: place.kept.filter(entry => !sent.has(entryKey(place, entry))) })).filter(({ entries }) => entries.length);
  if (!due.length) return;
  const ops = await responder();
  if (!ops) return;
  const names = await namesOf(ctx, companyId, due.flatMap(({ entries }) => entries.map(entry => entry.agent)));
  for (const { place, entries } of due) {
    const prompt = promptFor(place, entries, names);
    await onAgent(ctx, ops.id, () =>
      insertTurn(ctx, {
        companyId,
        agentId: ops.id,
        prompt,
        createdBy: null,
        message: { personId: null, text: prompt, notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.keptFolders(place.label)) } },
      }),
    );
    await pump(ctx, ops.id);
    for (const entry of entries) sent.add(entryKey(place, entry));
  }
}
