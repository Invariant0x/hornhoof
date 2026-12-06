import type { TurnThrottle } from '@hornhoof/protocol';
import { and, eq, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, machines } from '../../db/schema.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { machineTurns, type MachineTurns } from '../conversation/subscription-room.js';
import { ownBuiltin, ownMachine as machineOfServer } from './hub.js';
import { isBuiltinHost } from './nodes.js';

/* Screens refresh when a machine's turn ceiling enters, changes or leaves disk-pressure throttling, and Operations hears
   once per throttling episode (#2395). */

const lastPublished = new WeakMap<object, Map<string, string>>();
const alertedOps = new WeakMap<object, Map<string, Set<string>>>();

const HOST_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$/;

type Target = {
  key: string;
  label: string;
  ceiling: number;
  throttle: TurnThrottle;
};

type Responder = typeof agents.$inferSelect | null;
type MachineRow = { id: string; hostname: string; networkId: string | null; machineKey: string };

function ioWords({ ioFullPct, ioSomePct }: TurnThrottle): string | null {
  if (ioFullPct === null) return null;
  const some = ioSomePct === null ? '' : ` (some ${ioSomePct}%)`;
  return `disk IO pressure full avg60 ${ioFullPct}%${some}`;
}

function tempWords({ tempCelsius, tempLimitCelsius }: TurnThrottle): string | null {
  if (tempCelsius === null) return null;
  const limit = tempLimitCelsius === null ? '' : ` against ${tempLimitCelsius} C limit`;
  return `disk temperature ${tempCelsius} C${limit}`;
}

function reasonWords(throttle: TurnThrottle): string {
  return [ioWords(throttle), tempWords(throttle)].filter(Boolean).join(' and ') || 'disk load';
}

function promptOf(target: Target): string {
  return (
    `Hornhoof: ${target.label} lowered its turn ceiling from ${target.throttle.baseCeiling} to ${target.ceiling} since ${target.throttle.since}: ${reasonWords(target.throttle)}. ` +
    `Running turns continue uninterrupted while new turns wait in queue until disk load subsides. Inspect heavy disk activity or thermal conditions on the machine with your Operations tools if the episode persists.`
  );
}

const rowLabel = (row: MachineRow): string => (HOST_NAME.test(row.hostname) ? `machine ${row.hostname}` : `machine ${row.id}`);

function rowComputer(ctx: Ctx, row: MachineRow): string {
  const isOwn = isBuiltinHost({ key: row.machineKey, networkId: row.networkId }, ctx.config.hostId, ctx.config.machineId);
  return isOwn ? machineOfServer(ctx.config) : (row.networkId ?? row.id);
}

function rowTarget(ctx: Ctx, row: MachineRow, turns: MachineTurns | null): [string, Target] | null {
  if (!turns?.throttle) return null;
  const computer = rowComputer(ctx, row);
  return [computer, { key: `computer:${computer}`, label: rowLabel(row), ceiling: turns.ceiling, throttle: turns.throttle }];
}

async function throttledTargets(ctx: Ctx, companyId: string): Promise<Target[]> {
  const turnsOn = await machineTurns(ctx.db, ctx.hub, ctx.config, ctx.clock());
  const rows = await ctx.db
    .select({ id: machines.id, hostname: machines.hostname, networkId: machines.networkId, machineKey: machines.machineKey })
    .from(machines)
    .where(and(eq(machines.companyId, companyId), isNull(machines.revokedAt)));
  const targets = new Map<string, Target>();
  for (const row of rows) {
    const found = rowTarget(ctx, row, turnsOn({ kind: 'node' }, row.id));
    if (found) targets.set(found[0], found[1]);
  }
  const ownComputer = machineOfServer(ctx.config);
  const own = ownBuiltin(ctx.config);
  const ownTurns = !targets.has(ownComputer) && ctx.hub.isOnline(own) ? turnsOn(own, ownComputer) : null;
  if (ownTurns?.throttle) {
    targets.set(ownComputer, { key: `computer:${ownComputer}`, label: 'the server machine', ceiling: ownTurns.ceiling, throttle: ownTurns.throttle });
  }
  return [...targets.values()];
}

function publishThrottleChange(ctx: Ctx, companyId: string, targets: Target[]): void {
  let stateMap = lastPublished.get(ctx);
  if (!stateMap) {
    stateMap = new Map();
    lastPublished.set(ctx, stateMap);
  }
  const signature = targets.map(t => `${t.key}:${t.ceiling}:${t.throttle.since}`).join();
  if ((stateMap.get(companyId) ?? '') !== signature) {
    stateMap.set(companyId, signature);
    ctx.bus.publish(companyId, { type: 'requests', machines: true });
  }
}

function companySpellSet(ctx: Ctx, companyId: string): Set<string> {
  let byCompany = alertedOps.get(ctx);
  if (!byCompany) {
    byCompany = new Map();
    alertedOps.set(ctx, byCompany);
  }
  let sent = byCompany.get(companyId);
  if (!sent) {
    sent = new Set();
    byCompany.set(companyId, sent);
  }
  return sent;
}

function dueEpisodes(ctx: Ctx, companyId: string, targets: Target[]): { due: Target[]; sent: Set<string> } {
  const sent = companySpellSet(ctx, companyId);
  const activeSpells = new Set(targets.map(t => `${t.key}@${t.throttle.since}`));
  for (const existing of [...sent]) {
    if (!activeSpells.has(existing)) sent.delete(existing);
  }
  return { due: targets.filter(t => !sent.has(`${t.key}@${t.throttle.since}`)), sent };
}

export async function tellOfDiskPressure(
  ctx: Ctx,
  companyId: string,
  responder: () => Promise<Responder>,
): Promise<void> {
  const targets = await throttledTargets(ctx, companyId);
  publishThrottleChange(ctx, companyId, targets);
  const { due, sent } = dueEpisodes(ctx, companyId, targets);
  const ops = due.length ? await responder() : null;
  if (!ops) return;
  for (const target of due) {
    const prompt = promptOf(target);
    await onAgent(ctx, ops.id, () =>
      insertTurn(ctx, {
        companyId,
        agentId: ops.id,
        prompt,
        createdBy: null,
        message: {
          personId: null,
          text: prompt,
          notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.diskPressure(target.label)) },
        },
      }),
    );
    sent.add(`${target.key}@${target.throttle.since}`);
    await pump(ctx, ops.id);
  }
}
