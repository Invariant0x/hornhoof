import { checkGroupUsage, type CheckGroup } from './check-group.js';

/* When a check that holds a machine check slot is taken as hung: its processes, all of them, used less than one hundredth
   of one core over ten minutes. On 0x.local on 08.12 a vitest held its slot for 48 minutes at 0.4% of a core, making new
   workers that did nothing, while eslint, tsc and a test run waited behind it for up to an hour (#2450). This is a sign
   of rest, not a time limit on a check, which has none (#59): one that computes keeps its slot however long it runs. */
export const CHECK_IDLE = { windowMs: 10 * 60_000, coreShare: 0.01 } as const;

/* Linux counts the CPU time of a process in ticks of 1/100 s for user space, whatever the kernel's own clock. */
const TICKS_PER_S = 100;
/* How many looks in a row find no process of a slot's owner before its slot goes: one look may fall between two processes
   of a check, as between a script's steps. */
const GONE_LOOKS = 2;

/* What a look finds of a check's processes: the CPU ticks each live one used so far, by its PID and birth; null when the
   process table cannot be read. */
export type GroupUsage = (group: CheckGroup) => Promise<Map<string, number> | null>;
type Sample = { at: number; cpu: Map<string, number> };
/* groups: the owner's own, and those of commands that run in its slot, each in a session of its own (#2450). */
type Holder = { groups: CheckGroup[]; free(why: string): void; empty: number; samples: Sample[] };

const holders = new Map<string, Holder>();

/* Watches the slot a command took for itself (#2450): its processes, by their process group or session, hold it, and free
   says why the slot goes once they are gone or rest. A command that runs in the slot of another holds none of its own. */
export function holdSlot(lease: string, group: CheckGroup, free: (why: string) => void): () => void {
  const holder: Holder = { groups: [group], free, empty: 0, samples: [] };
  holders.set(lease, holder);
  return () => { if (holders.get(lease) === holder) holders.delete(lease); };
}

/* A command that runs in the slot of another, in a session of its own, works for that slot: its processes count with the
   owner's, so a slot whose owner waits while the command computes is neither gone nor resting. None for a slot no command
   watches, as the node's own work. */
export function joinSlot(lease: string, group: CheckGroup): () => void {
  const holder = holders.get(lease);
  if (!holder) return () => {};
  holder.groups.push(group);
  return () => { holder.groups = holder.groups.filter(member => member !== group); };
}

/* What a look finds of all the processes of a slot, by every group that works for it; null when one cannot be read. */
async function usageOfHolder(holder: Holder, usage: GroupUsage): Promise<Map<string, number> | null> {
  const all = new Map<string, number>();
  for (const group of holder.groups) {
    const cpu = await usage(group).catch(() => null);
    if (!cpu) return null;
    for (const [process, ticks] of cpu) all.set(process, ticks);
  }
  return all;
}

const GONE = 'The processes that held this machine check slot are gone, so the slot goes to the next check.';
const seconds = (ticks: number): string => String(Number((ticks / TICKS_PER_S).toFixed(1)));
const hung = (ticks: number): string =>
  `The check used ${seconds(ticks)} s of CPU in the last ${CHECK_IDLE.windowMs / 60_000} minutes, under ${CHECK_IDLE.coreShare * 100}% of one core, and is taken as hung; its slot goes to the next check.`;

/* What the processes alive now used since a sample: all of it for one born since, as a worker made in the window is. */
function usedSince(base: Sample, now: Map<string, number>): number {
  let ticks = 0;
  for (const [process, cpu] of now) ticks += Math.max(0, cpu - (base.cpu.get(process) ?? 0));
  return ticks;
}

/* Why a slot goes after this look, or null: no process two looks in a row, or a window of rest. */
function verdict(holder: Holder, at: number, cpu: Map<string, number>): string | null {
  holder.empty = cpu.size ? 0 : holder.empty + 1;
  if (holder.empty >= GONE_LOOKS) return GONE;
  if (!cpu.size) return null;
  holder.samples.push({ at, cpu });
  const from = at - CHECK_IDLE.windowMs;
  while (holder.samples.length > 1 && holder.samples[1]!.at <= from) holder.samples.shift();
  const base = holder.samples[0]!;
  if (base.at > from) return null;
  const ticks = usedSince(base, cpu);
  return ticks < CHECK_IDLE.coreShare * (CHECK_IDLE.windowMs / 1000) * TICKS_PER_S ? hung(ticks) : null;
}

/* One look at every watched slot, as the node looks at its machine: a slot whose processes are gone, or rest, is freed,
   and why is given back for the node's log. A look that cannot read the process table changes nothing. */
export async function lookAtHolders(at = Date.now(), usage: GroupUsage = checkGroupUsage): Promise<{ lease: string; why: string }[]> {
  const freed: { lease: string; why: string }[] = [];
  for (const [lease, holder] of [...holders]) {
    const cpu = await usageOfHolder(holder, usage);
    if (!cpu || holders.get(lease) !== holder) continue;
    const why = verdict(holder, at, cpu);
    if (!why) continue;
    holders.delete(lease);
    freed.push({ lease, why });
    holder.free(why);
  }
  return freed;
}

/* The look of each tick of the node's load: what it frees is said in the node's log. */
export function lookAndSay(log: (line: string) => void, usage: GroupUsage = checkGroupUsage): Promise<void> {
  return lookAtHolders(Date.now(), usage).then(freed => { for (const slot of freed) log(`A machine check slot was freed: ${slot.why}`); }, () => {});
}

/* What Operations ask for a machine (#2450): its slots whose processes are gone now go at once, after two looks a moment
   apart, as one look may fall between two processes of a check; a slot whose processes live stays, whether or not they
   rest. Watched slots only: one a command runs in, never the node's own work. */
export async function sweepHolders(pauseMs = 2000, usage: GroupUsage = checkGroupUsage): Promise<{ freed: string[]; alive: string[] }> {
  const gone = async (holder: Holder) => (await usageOfHolder(holder, usage))?.size === 0;
  const first = new Set<string>();
  for (const [lease, holder] of [...holders]) if (await gone(holder)) first.add(lease);
  if (first.size) await new Promise(resolve => setTimeout(resolve, pauseMs));
  const freed: string[] = [];
  for (const [lease, holder] of [...holders]) {
    if (!first.has(lease) || !await gone(holder) || holders.get(lease) !== holder) continue;
    holders.delete(lease);
    freed.push(lease);
    holder.free(GONE);
  }
  return { freed, alive: [...holders.keys()] };
}
