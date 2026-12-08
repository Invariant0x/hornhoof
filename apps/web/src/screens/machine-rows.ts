import type { NodeLoad } from '@hornhoof/protocol';
import type { BuiltinView, ComputerAccessView, MachineTurns, MachineView, Running, SubView } from '../types';

export type MachineRow = Omit<MachineView, 'owner' | 'lendsTests'> & {
  owner: MachineView['owner'] | null;
  lendsTests: boolean | null;
  server: boolean;
  source: MachineView | null;
  /* Where the company opens on this machine: its core's port, or the server's own on the server's card. */
  openAt: number | null;
  /* On the server's card: the machines whose connections the server did not take. */
  refusedBy: string[];
  /* The computer access of the machine the card stands for: the server's own on the server's card. */
  access: ComputerAccessView | null;
  /* The record the server order and the copy of the data are asked of: the server install's on a card that shows it
     with the machine of its computer (#2162), the card's own otherwise. */
  dataId: string;
  /* The card shows a server install and the machine joined from its computer together. */
  both: boolean;
  /* On such a card, the server install's own record: its backups are set on it. */
  install?: MachineView;
};

/* The turns of the built-in node against its machine's ceiling; none from an older server or one that said nothing. */
const turnsOf = (builtin: BuiltinView): MachineTurns | null => builtin.turns ?? null;

/* The server merges work in map order; older responses still keep built-in work apart. */
function combinedRunning(machine: Running, builtin: Running): Running {
  const agents = new Map([...machine.agents, ...builtin.agents].map(a => [a.id, a]));
  const parts = new Map([...machine.parts, ...builtin.parts].map(p => [`${p.kind}-${p.run}-${p.part}`, p]));
  return { agents: [...agents.values()], parts: [...parts.values()] };
}

function optionalField<K extends string, V>(key: K, value: V | undefined): Partial<Record<K, V>> {
  return value === undefined ? {} : ({ [key]: value } as Partial<Record<K, V>>);
}

function pickField<V>(first: V | undefined, second: V | undefined): V | undefined {
  return first !== undefined ? first : second;
}

function machineDiskFields(first: Pick<MachineView, 'disk' | 'diskUse'>, second: BuiltinView | null) {
  const b: Partial<Pick<BuiltinView, 'disk' | 'diskUse'>> = second ?? {};
  return {
    ...optionalField('disk', pickField(first.disk, b.disk)),
    ...optionalField('diskUse', pickField(first.diskUse, b.diskUse)),
  };
}

function machineConnection(machine: MachineView, builtin: BuiltinView | null) {
  const copyNames = { ...(builtin?.copyNames ?? {}), ...(machine.copyNames ?? {}) };
  return {
    online: machine.online || Boolean(builtin?.online),
    load: machine.load ?? builtin?.load ?? null,
    replicas: machine.replicas ?? builtin?.replicas ?? null,
    ...machineDiskFields(machine, builtin),
    ...(Object.keys(copyNames).length ? { copyNames } : {}),
  };
}

function machineNotes(machine: MachineView, builtin: BuiltinView | null) {
  return {
    checkError: machine.checkError || builtin?.checkError || null,
    browserError: machine.browserError || builtin?.browserError || null,
    drain: machine.drain ?? builtin?.drain ?? null,
  };
}

function joinedMachineRow(machine: MachineView, builtin: BuiltinView | null, keys: MachineView['plans']): MachineRow {
  return {
    ...machine, source: machine, server: Boolean(builtin), dataId: machine.id, both: false,
    openAt: builtin?.webPort ?? machine.core?.webPort ?? null,
    refusedBy: builtin?.refusedBy ?? [],
    access: builtin?.access ?? machine.access ?? null,
    ...machineConnection(machine, builtin),
    ...machineNotes(machine, builtin),
    plans: [...machine.plans, ...(builtin ? keys : [])],
    running: builtin ? combinedRunning(machine.running, builtin.running) : machine.running,
  };
}

/* The later of two times a record was last heard from, the one there is where the other has none. */
const later = (a: string | null, b: string | null): string | null => (a === null ? b : b === null || a > b ? a : b);

/* A server install the server proved on the computer of a machine on the list, by that machine's id (#2162). */
function installsByMachine(machines: MachineView[]): Map<string, MachineView> {
  const listed = new Set(machines.map(m => m.id));
  return new Map(machines.flatMap(m => (m.serverInstall && m.sameComputer && listed.has(m.sameComputer) ? [[m.sameComputer, m] as const] : [])));
}

/* The earlier of two times a record went silent (#2161), the one there is where the other has none. */
const earlier = (a: string | null, b: string | null): string | null => (a === null ? b : b === null || a < b ? a : b);

/* The one of two values there is, the first where both are. */
const either = <V>(first: V | null | undefined, second: V | null | undefined): V | null => first ?? second ?? null;

/* What the server install's own part of the computer says on the card: since when it is silent, what it has, the work
   on its built-in node and where the company opens there, besides what the machine says. */
function installPart(row: MachineRow, install: MachineView) {
  return {
    silentSince: earlier(either(row.silentSince, null), either(install.silentSince, null)),
    load: either(row.load, install.load),
    turns: either(row.turns, install.turns),
    openAt: either(row.openAt, install.core?.webPort),
    running: combinedRunning(row.running, install.running),
  };
}

/* The warnings of the server install's own part of the computer, besides those of the machine. */
function installWarnings(row: MachineRow, install: MachineView) {
  const notBack = [...(row.notBack ?? []), ...(install.notBack ?? [])];
  return {
    otherBuild: either(row.otherBuild, install.otherBuild),
    checkError: either(row.checkError || null, install.checkError || null),
    browserError: either(row.browserError || null, install.browserError || null),
    drain: either(row.drain, install.drain),
    ...(notBack.length ? { notBack } : {}),
  };
}

/* The card of a machine and the server install on its computer: the machine's, with the install's part in the company's
   data and the copies of its databases, online while either is, silent since the first of them went silent, and with what
   runs on the install and what it warns of. Its plans, nodes, departments and files stay the machine's; the install's
   backups are the install's (#2162). */
function withInstall(row: MachineRow, install: MachineView): MachineRow {
  const online = row.online || install.online;
  return {
    ...row, data: install.data ?? null, replicas: install.replicas ?? row.replicas ?? null, dataId: install.id, both: true, install,
    online, lastSeenAt: online ? null : later(row.lastSeenAt, install.lastSeenAt),
    ...installPart(row, install),
    ...installWarnings(row, install),
  };
}

/* The records the list shows as machines: a server install shown with the machine of its computer is not one of its own. */
function apartFromInstalls(machines: MachineView[], installs: Map<string, MachineView>): MachineView[] {
  const folded = new Set([...installs.values()].map(m => m.id));
  return machines.filter(m => !folded.has(m.id));
}

/* The card of a machine on the list, with the server install on its computer when there is one. */
function listedRow(machine: MachineView, builtin: BuiltinView | null, keys: MachineView['plans'], install: MachineView | undefined): MachineRow {
  const row = joinedMachineRow(machine, builtin, keys);
  return install ? withInstall(row, install) : row;
}

export function machineRows(machines: MachineView[], builtin: BuiltinView | null, subs: SubView[], builtinName: string): MachineRow[] {
  const host = builtin?.machine?.id;
  const keys = subs.filter(s => s.kind === 'api_key').map(s => ({ id: s.id, provider: s.provider, status: s.status === 'needs_login' ? 'needs_login' as const : 'ready' as const, online: s.online }));
  const installs = installsByMachine(machines);
  const rows = apartFromInstalls(machines, installs).map(m => listedRow(m, m.id === host ? builtin : null, keys, installs.get(m.id)));
  if (!builtin || machines.some(m => m.id === host)) return rows;
  return [...rows, { id: 'builtin', dataId: 'builtin', both: false, hostname: builtinName, source: null, server: true, openAt: builtin.webPort ?? null, refusedBy: builtin.refusedBy ?? [], access: builtin.access ?? null, owner: null, lendsTests: null, os: 'linux', arch: '', online: builtin.online, lastSeenAt: null, plans: keys, load: builtin.load, turns: turnsOf(builtin), ...(builtin.copyNames ? { copyNames: builtin.copyNames } : {}), ...machineDiskFields(builtin, null), replicas: builtin.replicas, running: builtin.running, programs: builtin.programs, browserError: builtin.browserError || null, checkError: builtin.checkError || null, drain: builtin.drain ?? null, fileStore: builtin.fileStore ?? null, silentSince: builtin.silentSince }];
}

function poolLoads(machines: MachineView[], host: MachineView | null, builtin: BuiltinView | null, apart: BuiltinView | null): NodeLoad[] {
  return [...machines.map(m => (m === host ? (m.load ?? builtin!.load) : m.load)), apart?.load ?? null].filter((l): l is NodeLoad => l !== null);
}

function poolOnline(machines: MachineView[], host: MachineView | null, builtin: BuiltinView | null, apart: BuiltinView | null): number {
  return machines.filter(m => m.online || (m === host && builtin!.online)).length + (apart?.online ? 1 : 0);
}

/* A machine of the pool with the server install on its computer: online while either is, with what either says the
   computer has (#2162). */
const withInstallOnline = (m: MachineView, install: MachineView | undefined): MachineView =>
  (install ? { ...m, online: m.online || install.online, load: m.load ?? install.load } : m);

/* The built-in node on a machine that joined runs on that machine's computer, which the pool counts once and the list
   shows as one card: online while either is, with what either says it has and what runs on either. So does a server
   install on the computer of a machine (#2162), whose own nodes say what the computer has. */
export function machinePool(listed: MachineView[], builtin: BuiltinView | null): { loads: NodeLoad[]; online: number; all: number } {
  const installs = installsByMachine(listed);
  const machines = apartFromInstalls(listed, installs).map(m => withInstallOnline(m, installs.get(m.id)));
  const host = builtin?.machine ? (machines.find(m => m.id === builtin.machine!.id) ?? null) : null;
  const apart = host ? null : builtin;
  return { loads: poolLoads(machines, host, builtin, apart), online: poolOnline(machines, host, builtin, apart), all: machines.length + (apart ? 1 : 0) };
}

export function addablePlans(machine: MachineView | null, subs: SubView[], personId: string): SubView[] {
  if (!machine || machine.owner.id !== personId) return [];
  return subs.filter(s => s.kind === 'personal' && s.owner.id === personId && !machine.plans.some(p => p.id === s.id));
}
