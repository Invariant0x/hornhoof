import { readFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { DiskBudgetBytes, HOST_RESERVE_MIN_BYTES, MACHINE_KINDS, type ServerMessage } from '@hornhoof/protocol';
import { and, asc, eq, gt, inArray, isNull, sql } from 'drizzle-orm';
import type { FastifyInstance, FastifyReply } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { seesAgentId, viewerOf } from '../../auth/agent-view.js';
import { requirePerson } from '../../auth/session.js';
import { departmentsListed } from '../../auth/departments.js';
import { departmentsOfMachines, departmentsWithoutMachine, idleTicks, lackedByOwner, setMachineDepartments } from '../departments/machines.js';
import type { Db } from '../../db/client.js';
import { hashToken, newToken } from '../../crypto/tokens.js';
import { agents, companies, machines, nodeCodes, nodes, people, subscriptions, tasks, testParts, testRuns, type Provider } from '../../db/schema.js';
import { idOnly, only } from '../../db/selections.js';
import { ApiError, loggable } from '../../errors.js';
import { runningAgents } from '../agents/running.js';
import { linkOf, publicUrl } from '../link/link.js';
import { buildSoon, type LeaderBuild } from '../network/follow.js';
import { companyFolder, isServerComputer, issueTicket } from '../network/join.js';
import { seenAccess } from '../computer/seen.js';
import { gaveUpOf, oldDatabasesOf, replicasOf } from '../copies/measured.js';
import { areaOf } from '../files/area.js';
import { seats } from '../files/place.js';
import { askMove, cancelMove, moveView } from '../copies/move.js';
import { setPriority } from '../copies/priority.js';
import { askCopyRetry, askDropOldDatabase } from '../copies/retry.js';
import { holding } from '../copies/view.js';
import { upsertJoinedMachine } from '../network/server-machine.js';
import { findThisMachine } from '../network/store.js';
import { machineNodes, machineState, together } from '../testruns/load.js';
import { pumpTests } from '../testruns/runs.js';
import { createInstallCommand } from './command.js';
import { nodeCommandRoutes } from './command-routes.js';
import { restoreNodeRoutes } from './restore-node.js';
import { connectionRoutes } from './connection-routes.js';
import { disconnectMachines, refuseLeader } from './disconnect.js';
import { machineTurns } from '../conversation/subscription-room.js';
import { builtinOf, nodeIdentity, ownBuiltin, ownMachine as machineOfServer, type NodeHub, type NodeIdentity } from './hub.js';
import { nodeImageOfBuild } from './image.js';
import { machineContact } from './machine-contact.js';
import { silenceOnCards } from './machine-silent.js';
import { diskUseOf, machineFolders } from './machine-disk.js';
import { builtinMachine, isServerInstall, liveNode, otherBuild, settlePlans, shownMachine } from './nodes.js';
import { nodesNotBack, type NotBack } from './not-back.js';
import { machineProgramNodes, machineProgramState, machineProgramRoutes, programsFor } from './programs.js';
import { machineDrain, nodeDrain } from '../updates/drain.js';

const JoinBody = z.object({
  code: z.string().min(1).max(200),
  machineId: z.string().regex(/^[A-Za-z0-9-]{8,64}$/),
  hostname: z.string().trim().min(1).max(120),
  os: z.enum(['linux', 'darwin']),
  arch: z.enum(['arm64', 'x86_64']),
  kind: z.enum(MACHINE_KINDS).default('computer'),
  /* An installer that can set up the company's core on the computer asks for it. */
  core: z.boolean().default(false),
});

/* A machine whose nodes were heard from within a day is about, and can be offered the company's core. */
const CORE_OFFER_MS = 24 * 60 * 60 * 1000;
/* The port a server's web door has when its keeper has reported none. */
const WEB_PORT = 8080;
/* What an installer needs for the core: nothing but the port when the computer is the server's own, which has all of
   Hornhoof already. */
type CoreAnswer = { folder: string; ticket: string; port: number; company: string } | { here: true; port: number };
const coreLine = (core: CoreAnswer): string => ('here' in core ? `core-here ${core.port}\n` : `core ${core.folder} ${core.ticket} ${core.port} ${core.company}\n`);

/* The built-in node that belongs to a machine's card for someone who sees the whole company: the server's own on the
   leader's computer, or the replica's own on another cored computer. */
function cardBuiltin(
  wholeCompany: boolean,
  m: { id: string; networkId: string | null },
  serverMachine: { id: string } | null,
  own: NodeIdentity,
): NodeIdentity | null {
  if (!wholeCompany) return null;
  if (serverMachine?.id === m.id) return own;
  return m.networkId ? builtinOf(m.networkId) : null;
}

/* The three images of the server's build, each by its digest, as the installer pulls them. */
const buildLine = (image: string, build: LeaderBuild): string => `build ${build.tag} ${image}@${build.digest} ${image}-node@${build.nodeDigest} ${image}-updater@${build.updaterDigest}\n`;

const IdParams = z.object({ id: z.uuid() });
const DropOldDatabaseBody = z.object({
  name: z.string().regex(/^hornhoof_old_[0-9]{8}t[0-9]{6}(?:_[1-9][0-9]{0,8})?$/),
}).strict();

function isHumanOwnerOrCeo(me: Person, ownerId: string): boolean {
  return !me.via && !me.assistant && (me.isOwner || ownerId === me.id);
}

function oldDatabasesCard(ctx: Ctx, me: Person, machine: { id: string; ownerId: string }) {
  if (!me.isOwner && machine.ownerId !== me.id) return {};
  const list = oldDatabasesOf(ctx, machine.id);
  if (!list?.length) return {};
  /* None goes while the machine's copy cannot read its state file (#2411). */
  return { oldDatabases: list, canDropOldDatabases: isHumanOwnerOrCeo(me, machine.ownerId) && gaveUpOf(ctx, machine.id)?.why !== 'state' };
}

function assertHumanOwnerOrCeo(me: Person, ownerId: string): void {
  if (!isHumanOwnerOrCeo(me, ownerId)) {
    throw new ApiError(
      403,
      'forbidden',
      "Only the machine's owner or the CEO may permanently delete a kept old database, signed in as a person.",
      'not_owner',
    );
  }
}

/* A machine's disk is looked at again at the word of its owner or the CEO, by themselves or through the orchestrator: not
   another who sees the whole company, and never through a head (#2374). A machine of another company does not exist for
   the person. */
function assertDecidesDisk(me: { id: string; companyId: string; isOwner: boolean; viaHead?: true }, machine: { companyId: string; personId: string }): void {
  if (machine.companyId !== me.companyId) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
  if (me.viaHead || (machine.personId !== me.id && !me.isOwner)) throw new ApiError(403, 'forbidden', "Only the machine's owner or the CEO does this, by themselves or through the orchestrator.", 'not_owner');
}

/* The reserve is kept once for the whole computer, for every company whose nodes run on it, and each company's budget of its
   share of the disk is its own (#2488): only the one who joined the computer sets either, by themselves or through the
   orchestrator, and not the CEO of a computer that is not theirs.
   The server's own computer keeps the book of its built-in node, which runs every company of the server: no company's word
   sets its budget, through the built-in node or a plan node beside it on the same disk (#2374). */
function assertSetsBudget(budget: boolean, me: { id: string; viaHead?: true }, machine: { id: string; personId: string }, server: { id: string } | null): void {
  if (!budget) return;
  if (me.viaHead || machine.personId !== me.id) throw new ApiError(403, 'forbidden', "Only the one who joined this computer sets its disk budget and reserve, by themselves or through the orchestrator.", 'not_owner');
  if (server?.id === machine.id) throw new ApiError(403, 'forbidden', "The server's own computer runs every company of the server, so no company sets its disk budget or reserve.", 'not_owner');
}

/* The budget of the company's share of a machine's disk, whole bytes from 10 GB (what the disk allows at most is for the
   machine's node to judge, which knows its disk), and the reserve its computer's own disk keeps, which is one for every
   company on it (#2374, #2488). A field left out stays as it is, so the machine card that saves the budget alone keeps a
   reserve set before; null puts the default back (20 GB; a twentieth of the disk, at least 15 GB). */
const DiskBudgetBody = z
  .object({
    limitBytes: DiskBudgetBytes.nullable().optional(),
    hostReserveBytes: z.number().int().min(HOST_RESERVE_MIN_BYTES).max(Number.MAX_SAFE_INTEGER).nullable().optional(),
  })
  .refine(body => body.limitBytes !== undefined || body.hostReserveBytes !== undefined, 'Name the budget, the reserve or both.');
/* The word to the machine's nodes, with only the fields the owner gave, and the company whose budget it is. */
const budgetWord = ({ limitBytes, hostReserveBytes }: z.infer<typeof DiskBudgetBody>, companyId: string): ServerMessage => ({
  type: 'disk.budget',
  companyId,
  ...(limitBytes === undefined ? {} : { limitBytes }),
  ...(hostReserveBytes === undefined ? {} : { hostReserveBytes }),
});

/* What the company's own nodes on a machine say of their disks. */
const disksOf = (hub: NodeHub, nodes: readonly { id: string }[]) => nodes.map(node => hub.loadOf(nodeIdentity(node.id))?.disk);

type Person = Awaited<ReturnType<typeof requirePerson>>;
type MachineRow = typeof machines.$inferSelect;

/* The nodes on a machine of the person's company that are on the line now, its computer's built-in node with them where
   the server runs on it: each keeps the machine's disk book, so any of them carries the owner's word (#2374). */
async function diskNodes({ db, config, hub }: Ctx, me: Person, machine: MachineRow, budget: boolean): Promise<NodeIdentity[]> {
  assertDecidesDisk(me, machine);
  const server = await builtinMachine(db, config.hostId, me.companyId, config.machineId);
  assertSetsBudget(budget, me, machine, server);
  const served = (await machineNodes(db, me.companyId)).filter(n => n.machineId === machine.id).map(n => nodeIdentity(n.id));
  const own = server?.id === machine.id ? [ownBuiltin(config)] : [];
  return [...served, ...own].filter(node => hub.isOnline(node));
}

/* Tells the machine's nodes on the line, and answers 202, or 409 while none of them is. */
async function tellDisk(ctx: Ctx, me: Person, machine: MachineRow, reply: FastifyReply, message: ServerMessage) {
  const told = (await diskNodes(ctx, me, machine, message.type === 'disk.budget')).filter(node => ctx.hub.send(node, message));
  if (!told.length) throw new ApiError(409, 'conflict', 'No node of this machine is on the line now, so its disk cannot be changed or measured. Try again once it is.', 'machine_offline');
  return reply.code(202).send({ told: told.length });
}

/* The machine's nodes that did not come back from an update; nothing on a machine with none. */
function notBackOn(away: NotBack[], machineId: string) {
  const own = away.filter(node => node.machineId === machineId);
  return own.length ? { notBack: own.map(({ provider, since }) => ({ provider, since: since.toISOString() })) } : {};
}

export const LendBody = z.object({ lendsTests: z.boolean() }).strict();
/* The ticks of a machine's card: whether it takes the company's test runs, and whether it keeps the company's backups. */
/* The ticks of a machine's card, the area of its disk the company's files may take: bytes, 0 for none, or null for
   the default, and the departments it works for. */
const TicksBody = z
  .object({
    lendsTests: z.boolean().optional(),
    keepsBackups: z.boolean().optional(),
    fileStoreLimitBytes: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER).nullable().optional(),
    departments: z.array(z.uuid()).max(200).optional(),
  })
  .strict()
  .refine(ticks => ticks.lendsTests !== undefined || ticks.keepsBackups !== undefined || ticks.fileStoreLimitBytes !== undefined || ticks.departments !== undefined, 'Say which setting to change.');

/* The area a machine gives the company's files, what they take there and what the disk they lie on has free; none for a
   machine without a keeper, which keeps none. */
const STORE_COLUMNS = { id: machines.id, networkId: machines.networkId, fileStoreLimitBytes: machines.fileStoreLimitBytes, fileStoreUsedBytes: machines.fileStoreUsedBytes, filesDiskFree: machines.filesDiskFree, diskFree: machines.diskFree };
type StoreRow = { id: string; networkId: string | null; fileStoreLimitBytes: number | null; fileStoreUsedBytes: number; filesDiskFree: number | null; diskFree: number | null };
function storeCard(m: StoreRow) {
  return m.networkId ? { id: m.id, limitBytes: m.fileStoreLimitBytes, areaBytes: areaOf(m.fileStoreLimitBytes), usedBytes: m.fileStoreUsedBytes, diskFree: m.filesDiskFree ?? m.diskFree } : null;
}
const PlanBody = z.object({ subscription: z.uuid() }).strict();
/* A machine's place by hand: null for none, 'none' to keep it from the server, or the place, from 2. */
const PriorityBody = z.object({ pin: z.union([z.null(), z.literal('none'), z.number().int().min(2).max(999)]) }).strict();

/* The departments of a machine's card a person sees: those of the ticks given that this person may tick. */
const ticksShown = (ticks: Map<string, string[]>, machineId: string, tickable: { id: string }[]): string[] =>
  (ticks.get(machineId) ?? []).filter(dept => tickable.some(d => d.id === dept));

/* One more department goes only to a machine whose owner has it too, or its tick would count for nothing; one ticked
   already stays as it is, counting or not. */
async function ownerHasNewTicks(db: Db, companyId: string, machineId: string, chosen: string[] | undefined): Promise<void> {
  if (chosen === undefined) return;
  const ticked = (await departmentsOfMachines(db, companyId)).get(machineId) ?? [];
  if ((await lackedByOwner(db, machineId, chosen.filter(dept => !ticked.includes(dept)))).length) {
    throw new ApiError(409, 'conflict', "The machine's owner does not see this department. Give them the department or choose another machine.", 'machine_owner_lacks_department');
  }
}

const codeUsed = () => new ApiError(410, 'gone', 'This install command was already used or has expired. Get a new one in Hornhoof.', 'code_used');
const alreadyThere = () => new ApiError(409, 'conflict', 'This machine runs it already.', 'already_on_machine');

/* The node of this plan, or this machine's own, on this machine with a new key. One that was here before keeps its id,
   so the installer finds its container and sign-in again. A plan's first node takes the plan's id, as nodes had before
   they had rows of their own. None while the node has a key: a machine key and a command are all a join shows, so a
   second command must not take a working node over. */
async function keyNode(tx: Db, at: { companyId: string; machineId: string; subscriptionId: string | null }, keyHash: string): Promise<string | null> {
  const [had] = at.subscriptionId ? await tx.select(idOnly(nodes)).from(nodes).where(eq(nodes.subscriptionId, at.subscriptionId)).limit(1) : [];
  const [node] = await tx
    .insert(nodes)
    .values({ ...(at.subscriptionId && !had ? { id: at.subscriptionId } : {}), ...at, keyHash, status: 'needs_login' })
    .onConflictDoUpdate({ target: [nodes.machineId, nodes.subscriptionId], set: { keyHash, status: 'needs_login' }, setWhere: isNull(nodes.keyHash) })
    .returning({ id: nodes.id });
  return node?.id ?? null;
}

function closeJoined(hub: NodeHub, made: { nodeId: string }[]): void {
  for (const node of made) hub.close(node.nodeId, 4001);
}

export function nodeRoutes(app: FastifyInstance, ctx: Ctx): void {
  const { db, config, hub } = ctx;
  machineProgramRoutes(app, ctx, ownMachine);
  /* The installer calls this with the code from the command. The code is the only credential, and it works once. */
  app.post('/api/nodes/join', async (req, reply) => {
    const body = JoinBody.parse(req.body);
    const codeHash = hashToken(body.code);
    const [code] = await db.select().from(nodeCodes).where(eq(nodeCodes.codeHash, codeHash));
    if (!code) throw new ApiError(404, 'not_found', 'This install command is not valid. Copy it again from Hornhoof.', 'code_unknown');
    /* A person who was disabled after getting the command cannot connect machines with it. */
    const [owner] = await db.select(only(people, 'status')).from(people).where(eq(people.id, code.personId));
    if (owner?.status !== 'active') throw codeUsed();
    /* A command to add plans to one machine is left unused on any other. */
    if (code.machineId) {
      const [meant] = await db.select().from(machines).where(eq(machines.id, code.machineId));
      if (!meant || meant.machineKey !== body.machineId || meant.personId !== code.personId) {
        throw new ApiError(409, 'conflict', `This command is for the machine ${meant?.hostname ?? ''}. Run it there.`, 'other_machine');
      }
    }

    /* The core comes to an installer that asks for it, and with a command made for it. The server's own computer needs
       no ticket. */
    const wantsCore = body.core || code.core;
    const here = wantsCore && isServerComputer(config, body.machineId);
    /* The server's own build, so the core comes up on the build the server runs. This answer is the one to name it, so a
       server that knows none asks the registry: before the command is used up, and for a moment only. */
    const build = wantsCore ? await buildSoon(ctx) : null;

    const joined = await db.transaction(async tx => {
      const used = await tx
        .update(nodeCodes)
        .set({ usedAt: new Date() })
        .where(and(eq(nodeCodes.codeHash, codeHash), isNull(nodeCodes.usedAt), gt(nodeCodes.expiresAt, new Date())))
        .returning({ codeHash: nodeCodes.codeHash });
      if (used.length === 0) throw codeUsed();

      /* A command made for one machine puts its plan there as well as on the machines it has. Any other takes only plans
         that wait for a machine, so one that joined elsewhere keeps its machines and nothing else. Two commands for one
         plan that join at once take turns here, so the second sees the first one's node. */
      if (code.subscriptionIds.length) {
        await tx.select(idOnly(subscriptions)).from(subscriptions).where(inArray(subscriptions.id, code.subscriptionIds)).orderBy(asc(subscriptions.id)).for('update');
      }
      const subs = await tx
        .select({ id: subscriptions.id, provider: subscriptions.provider })
        .from(subscriptions)
        .where(
          and(
            inArray(subscriptions.id, code.subscriptionIds),
            eq(subscriptions.ownerPersonId, code.personId),
            eq(subscriptions.kind, 'personal'),
            isNull(subscriptions.removedAt),
            code.machineId ? undefined : sql`not exists (select 1 from ${nodes} where ${nodes.subscriptionId} = ${subscriptions.id} and ${nodes.keyHash} is not null)`,
          ),
        );
      /* A code with no subscriptions connects the machine alone. */
      const alone = code.subscriptionIds.length === 0;
      if (!alone && subs.length === 0) throw codeUsed();

      const details = { hostname: body.hostname, os: body.os, arch: body.arch, kind: body.kind };
      const machine = await upsertJoinedMachine(tx, config, {
        companyId: code.companyId,
        personId: code.personId,
        machineKey: body.machineId,
        ...details,
      });

      const ticket = wantsCore && !here ? await issueTicket(tx, machine.id) : null;
      /* A command for the core brings no node: the machine has its nodes, and they move to the core by themselves. */
      if (code.core) return { machine: { id: machine.id }, nodes: [], ticket };

      /* The machine's own node has no plan: it takes test runs, and the machine its owner's plans later. */
      if (alone) {
        const key = newToken();
        const nodeId = await keyNode(tx, { companyId: code.companyId, machineId: machine.id, subscriptionId: null }, hashToken(key));
        if (!nodeId) throw alreadyThere();
        return { machine: { id: machine.id }, nodes: [{ nodeId, subscriptionId: null, provider: 'machine' as const, key }], ticket };
      }

      /* Each plan signs in on this machine by itself, with a key of its own; one that runs here already is left as it is. */
      const made: { nodeId: string; subscriptionId: string | null; provider: Provider | 'machine'; key: string }[] = [];
      for (const sub of subs) {
        const key = newToken();
        const nodeId = await keyNode(tx, { companyId: code.companyId, machineId: machine.id, subscriptionId: sub.id }, hashToken(key));
        if (nodeId) made.push({ nodeId, subscriptionId: sub.id, provider: sub.provider, key });
      }
      if (!made.length) throw code.machineId ? alreadyThere() : codeUsed();
      await settlePlans(tx, made.map(n => n.subscriptionId));
      return { machine: { id: machine.id }, nodes: made, ticket };
    });
    closeJoined(hub, joined.nodes);
    const core = wantsCore ? await coreFor(joined.ticket, code.companyId) : null;

    /* The build's line and the core's first, then one line per node: the installer names its container after the node. */
    if (req.headers.accept?.includes('text/plain')) {
      const first = (core && build ? buildLine(config.image, build) : '') + (core ? coreLine(core) : '');
      return reply.type('text/plain; charset=utf-8').send(first + joined.nodes.map(n => `${n.nodeId} ${n.provider} ${n.key}\n`).join(''));
    }
    return { machine: joined.machine, nodes: joined.nodes, core, build: core ? build : null };
  });

  /* The core lives in a folder named after the company and takes the server's own web port first, so the company opens
     at the same address on every machine. */
  async function coreFor(ticket: string | null, companyId: string): Promise<CoreAnswer> {
    const port = (await findThisMachine(db, config))?.webPort ?? WEB_PORT;
    if (!ticket) return { here: true, port };
    return { folder: companyFolder((await linkOf(db))?.name ?? null, companyId), ticket, port, company: companyId };
  }

  /* A command for a machine of one's own that joins without a plan. */
  app.post('/api/machines/command', async (req, reply) => {
    const me = await requirePerson(req, db);
    reply.code(201);
    return createInstallCommand(db, config, me, { companyId: me.companyId, personId: me.id, subscriptionIds: [] });
  });

  /* One of the owner's own plans on one more of their machines: the command starts the plan's node there and signs in
     there, and works only on that machine. */
  app.post('/api/machines/:id/plans', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { subscription } = PlanBody.parse(req.body);
    const [machine] = await db.select().from(machines).where(and(eq(machines.id, id), isNull(machines.revokedAt), shownMachine(config)));
    if (!machine) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
    if (machine.personId !== me.id) throw new ApiError(403, 'forbidden', 'Only the owner of this machine can do this.', 'not_owner');
    const [sub] = await db.select().from(subscriptions).where(and(eq(subscriptions.id, subscription), eq(subscriptions.kind, 'personal'), isNull(subscriptions.removedAt)));
    if (!sub) throw new ApiError(404, 'not_found', 'This subscription does not exist.', 'subscription_unknown');
    if (sub.ownerPersonId !== me.id) throw new ApiError(403, 'forbidden', 'Only the owner of this subscription can do this.', 'not_owner');
    const [there] = await db.select(idOnly(nodes)).from(nodes).where(and(eq(nodes.machineId, machine.id), eq(nodes.subscriptionId, sub.id), liveNode));
    if (there) throw new ApiError(409, 'conflict', 'This subscription is on this machine already.', 'already_on_machine');
    reply.code(201);
    return createInstallCommand(db, config, me, { companyId: me.companyId, personId: me.id, subscriptionIds: [sub.id], machineId: machine.id });
  });

  /* The company's core for a machine joined before machines had one: a command for that machine alone, which brings
     the core and no node. Only the machine's owner may put Hornhoof's core on their computer. */
  app.post('/api/machines/:id/core', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const [machine] = await db.select().from(machines).where(and(eq(machines.id, id), isNull(machines.revokedAt), shownMachine(config), eq(machines.kind, 'computer')));
    if (!machine) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
    if (machine.personId !== me.id) throw new ApiError(403, 'forbidden', 'Only the owner of this machine can do this.', 'not_owner');
    if (machine.networkId || isServerComputer(config, machine.machineKey)) {
      throw new ApiError(409, 'conflict', 'This machine is a full machine of the company already.', 'core_present');
    }
    reply.code(201);
    return createInstallCommand(db, config, me, { companyId: me.companyId, personId: me.id, subscriptionIds: [], machineId: machine.id, core: true });
  });

  nodeCommandRoutes(app, ctx);
  restoreNodeRoutes(app, ctx);
  connectionRoutes(app, ctx);

  app.get('/api/machines', async req => {
    const me = await requirePerson(req, db);
    const live = and(eq(machines.companyId, me.companyId), isNull(machines.revokedAt), shownMachine(config));
    const rows = await db
      .select({ ...STORE_COLUMNS, reportAt: machines.reportAt, hostname: machines.hostname, os: machines.os, arch: machines.arch, kind: machines.kind, lendsTests: machines.lendsTests, ownerId: people.id, ownerName: people.name, machineKey: machines.machineKey, webPort: machines.webPort, path: machines.path, keepsBackups: machines.keepsBackups, heldBackups: machines.heldBackups, role: machines.role, uploadState: machines.uploadState })
      .from(machines)
      .innerJoin(people, eq(people.id, machines.personId))
      .where(me.scopeKind === 'company' ? live : and(live, eq(machines.personId, me.id)))
      .orderBy(machines.createdAt);
    const served = await machineNodes(db, me.companyId);
    const away = await nodesNotBack(ctx, me.companyId, new Date(ctx.clock()));
    const on = (machineId: string) => served.filter(n => n.machineId === machineId);
    /* What runs on each machine now: the employees whose program lives there, busy while a turn of theirs runs, and the
       parts of test and work runs it takes. A company key's employees are on the built-in node. */
    const placed = await runningAgents(ctx, me);
    const programHost = await builtinMachine(db, config.hostId, me.companyId, config.machineId);
    /* The built-in node of the machine this app runs on, and whether work that names a built-in node's machine, or none,
       as from before those were told apart, is on it. */
    const own = ownBuiltin(config);
    const onOwn = (machine: string | null): boolean => !machine || machine === machineOfServer(config);
    /* The server's own place in the network, as its keeper reported it, and the workers on its own network that said
       within the last day that they could not reach it there. */
    const refusing = () =>
      db
        .select(only(machines, 'hostname'))
        .from(machines)
        .where(and(live, eq(machines.role, 'worker'), eq(machines.directFails, true), gt(machines.reportAt, new Date(Date.now() - CORE_OFFER_MS))))
        .orderBy(machines.createdAt);
    const [ownRow, refused] = me.scopeKind === 'company' ? await Promise.all([findThisMachine(db, config), refusing()]) : [null, []];
    const refusedBy = refused.map(row => row.hostname);
    /* A computer joined before machines had the company's core is offered one by its owner, while its nodes are about. */
    const seenLately = (machineId: string) => on(machineId).some(n => n.lastSeenAt !== null && Date.now() - n.lastSeenAt.getTime() < CORE_OFFER_MS);
    const needsCore = (m: (typeof rows)[number]) => m.ownerId === me.id && m.kind === 'computer' && !m.networkId && !isServerComputer(config, m.machineKey) && seenLately(m.id);
    const serverMachine = me.scopeKind === 'company' ? programHost : null;
    /* The server's own row, which no card shows, keeps the files it holds: its area is on the card of the computer it runs
       on, or on the built-in card where it runs on none. */
    const [ownStoreRow] = ownRow ? await db.select({ ...STORE_COLUMNS, role: machines.role, reportAt: machines.reportAt }).from(machines).where(and(eq(machines.id, ownRow.id), eq(machines.companyId, me.companyId))) : [];
    const ownStore = ownStoreRow ? storeCard(ownStoreRow) : null;
    const silence = silenceOnCards(ctx, serverMachine, ownStoreRow);
    /* Who holds the company's data, and each machine's part in it: for those who see the whole company. The card of
       the computer the server itself runs on says what the server's own row says. */
    const held = me.scopeKind === 'company' ? await holding(ctx) : null;
    const dataOf = (machineId: string) => held?.views.get(serverMachine?.id === machineId && ownRow ? ownRow.id : machineId) ?? null;
    const [company] = held ? await db.select(only(companies, 'name')).from(companies).where(eq(companies.id, me.companyId)) : [];
    const machineReplicas = (m: (typeof rows)[number]) => {
      if (!company) return undefined;
      const leads = m.id === ownRow?.id || m.id === serverMachine?.id;
      return replicasOf(ctx, m.id, !leads && (m.role === 'data' || m.uploadState !== null), company.name);
    };
    /* Each machine's computer access as this person sees it; the server's card carries its own machine's. */
    const access = await seenAccess(ctx, me);
    const accessOf = (machineId: string | undefined) => access.find(view => view.machine.id === machineId) ?? null;
    const sight = await viewerOf(db, me);
    const allParts = await db
      .select({ machineId: testParts.machineId, builtin: testParts.builtin, builtinMachine: testParts.builtinMachine, runBy: testRuns.agentId, run: testRuns.number, kind: testRuns.kind, task: tasks.number, part: testParts.part, parts: testRuns.parts, agent: agents.name, startedAt: testParts.startedAt })
      .from(testParts)
      .innerJoin(testRuns, eq(testRuns.id, testParts.runId))
      .leftJoin(tasks, eq(tasks.id, testRuns.taskId))
      .leftJoin(agents, eq(agents.id, testRuns.agentId))
      .where(and(eq(testParts.companyId, me.companyId), eq(testParts.status, 'running')))
      .orderBy(asc(testParts.startedAt), asc(testRuns.number), asc(testParts.part));
    const parts = allParts.filter(p => seesAgentId(sight, p.runBy));
    const running = (holds: (a: (typeof placed)[number]) => boolean, runs: (p: (typeof parts)[number]) => boolean) => ({
      agents: placed.filter(holds).map(a => a.view),
      // eslint-disable-next-line @typescript-eslint/no-unused-vars -- strip placement keys used only for filtering
      parts: parts.filter(runs).map(({ machineId: _, builtin: __, builtinMachine: ____, runBy: ___, ...p }) => p),
    });
    const builtinLoad = me.scopeKind === 'company' ? together([hub.loadOf(own)]) : null;
    /* The turns of all plans and departments on each machine, under its ceiling (#2309). */
    const turnsOn = await machineTurns(db, hub, config);
    const statesByMachine = new Map(rows.map(m => [m.id, machineState(hub, on(m.id).map(n => n.id), cardBuiltin(held !== null, m, serverMachine, own))] as const));
    const copyAgentIds = [
      ...new Set(
        [builtinLoad?.disk, ...[...statesByMachine.values()].map(s => s.load?.disk)]
          .flatMap(d => d?.copies ?? [])
          .map(c => c.agent)
          .filter(id => z.uuid().safeParse(id).success && seesAgentId(sight, id)),
      ),
    ];
    const knownCopyAgents = copyAgentIds.length
      ? new Map((await db.select({ id: agents.id, name: agents.name }).from(agents).where(and(eq(agents.companyId, me.companyId), inArray(agents.id, copyAgentIds)))).map(r => [r.id, r.name]))
      : new Map<string, string>();
    /* The departments each machine is ticked for, those of them that count for nothing as its owner does not have them,
       those this person may tick on a card of theirs, and those of the company that no machine keeping files works for,
       for someone who sees it all. */
    const worksFor = await departmentsOfMachines(db, me.companyId);
    const idle = await idleTicks(db, me.companyId);
    const tickable = (await departmentsListed(db, me)).map(d => ({ id: d.id, name: d.name, templateKey: d.templateKey }));
    const keeping = async () => (await seats(db, await ctx.files.machineId(db))).filter(seat => seat.fit).map(seat => seat.id);
    const unserved = me.scopeKind === 'company' ? await departmentsWithoutMachine(db, me.companyId, await keeping()) : [];
    const copyNamesOf = (copies: { agent: string }[] | undefined) => {
      const entries = (copies ?? []).flatMap(c => (knownCopyAgents.has(c.agent) ? [[c.agent, knownCopyAgents.get(c.agent)!] as const] : []));
      return entries.length ? { copyNames: Object.fromEntries(entries) } : {};
    };
    return {
      /* The node that comes with the server runs the company's API keys and test runs too, and names the company's machine
         it runs on, when the server is on one. */
      builtin:
        me.scopeKind === 'company'
          ? {
              online: hub.isOnline(own),
              load: builtinLoad,
              turns: turnsOn(own, machineOfServer(config)),
              ...diskUseOf(builtinLoad, me.companyId, []),
              ...copyNamesOf(builtinLoad?.disk?.copies),
              replicas: { count: 0, bytes: 0, companies: [] },
              running: running(a => a.builtin && onOwn(a.builtinMachine), p => p.builtin && onOwn(p.builtinMachine)),
              machine: serverMachine,
              drain: nodeDrain(ctx, own),
              programs: programsFor(hub, [own]),
              browserError: hub.browserErrorOf(own),
              checkError: hub.checkErrorOf(own),
              webPort: ownRow?.webPort ?? null,
              refusedBy,
              access: accessOf(ownRow?.id),
              fileStore: serverMachine ? null : ownStore,
              ...silence.builtin(),
            }
          : null,
      machines: rows.map(m => {
        const state = statesByMachine.get(m.id)!;
        const programs = machineProgramState(hub, on(m.id).map(n => n.id), m.id, programHost, own, m.networkId);
        return {
          id: m.id,
          hostname: m.hostname,
          os: m.os,
          arch: m.arch,
          kind: m.kind,
          owner: { id: m.ownerId, name: m.ownerName },
          /* The machine the company was installed on, while the server runs on another: no computer someone joined. */
          serverInstall: isServerInstall(m.machineKey),
          ...state,
          turns: turnsOn({ kind: 'node' }, m.id),
          ...diskUseOf(state.load, me.companyId, disksOf(hub, on(m.id))),
          ...copyNamesOf(state.load?.disk?.copies),
          ...programs,
          programsOnline: programs.online,
          ...machineContact(m, on(m.id), programs.online || state.online),
          ...silence.machine(m),
          ...notBackOn(away, m.id),
          otherBuild: otherBuild(hub, on(m.id).map(n => n.id), config.nodeBuild),
          plans: on(m.id).flatMap(n => (n.subscriptionId && n.provider ? [{ id: n.subscriptionId, provider: n.provider, status: n.status, online: hub.isOnline(nodeIdentity(n.id)) }] : [])),
          folders: machineFolders(hub, on(m.id), cardBuiltin(held !== null, m, serverMachine, own)),
          lendsTests: m.lendsTests,
          departments: ticksShown(worksFor, m.id, tickable),
          departmentsIdle: ticksShown(idle, m.id, tickable),
          /* Where the company opens on that machine, and how the machine reaches the server; none without the core. */
          core: m.networkId ? { webPort: m.webPort, path: m.path } : null,
          needsCore: needsCore(m),
          access: accessOf(m.id),
          ...oldDatabasesCard(ctx, me, m),
          ...(held ? { data: dataOf(m.id), replicas: machineReplicas(m) } : {}),
          /* Whether it keeps the company's backups, and how many it holds; none of either without the core. */
          keepsBackups: m.networkId ? m.keepsBackups : null,
          heldBackups: m.networkId ? m.heldBackups.length : null,
          fileStore: serverMachine?.id === m.id && ownStore ? ownStore : storeCard(m),
          drain: machineDrain(ctx, machineProgramNodes(on(m.id).map(n => n.id), m.id, programHost, own, m.networkId)),
          /* Its plans' nodes, its own built-in node when it keeps a copy of the data, and the server's when the server runs
             on it. */
          running: running(
            a => (a.builtin && (onOwn(a.builtinMachine) ? serverMachine?.id === m.id : a.builtinMachine === m.networkId)) || on(m.id).some(n => n.id === a.nodeId),
            p => (p.builtin ? (onOwn(p.builtinMachine) ? serverMachine?.id === m.id : p.builtinMachine === m.networkId) : p.machineId === m.id),
          ),
        };
      }),
      ...(held ? { copies: held.copies } : {}),
      departments: tickable,
      withoutMachine: unserved,
      /* Whether this person sees the order the server passes on in. */
      priority: held !== null,
      /* The request to move the server, for everyone who sees machines, and whether this person may ask for one: the CEO
         or the orchestrator acting for him, while this app leads. */
      move: await moveView(db),
      canMove: me.isOwner && !me.viaHead && ctx.mode.current() === 'lead',
    };
  });

  const notCeo = () => new ApiError(403, 'forbidden', 'Only the CEO does this, by himself or through the orchestrator.', 'not_owner_session');

  /* A live machine its owner, or someone who sees the whole company, may change. */
  async function ownMachine(me: Awaited<ReturnType<typeof requirePerson>>, id: string) {
    const [machine] = await db.select().from(machines).where(and(eq(machines.id, id), isNull(machines.revokedAt), shownMachine(config)));
    if (!machine) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
    if (machine.personId !== me.id && me.scopeKind !== 'company') throw new ApiError(403, 'forbidden', 'Only the owner of this machine can do this.', 'not_owner');
    return machine;
  }

  /* The budget of Hornhoof's share of the machine's disk and the reserve its computer's own disk keeps (#2374). */
  app.patch('/api/machines/:id/disk-budget', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const word = budgetWord(DiskBudgetBody.parse(req.body), me.companyId);
    return tellDisk(ctx, me, await ownMachine(me, id), reply, word);
  });

  /* A new look at the machine's disk now, with the computer's own, as its owner or the CEO asks: the next word of its nodes
     says the result. */
  app.post('/api/machines/:id/disk-measure', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    return tellDisk(ctx, me, await ownMachine(me, id), reply, { type: 'disk.measure' });
  });

  app.post('/api/machines/:id/disconnect', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const machine = await ownMachine(me, id);
    /* The machine the company was installed on is no computer someone joined, and the one that leads does not leave. */
    if (isServerInstall(machine.machineKey)) {
      throw new ApiError(409, 'conflict', `The company was installed on ${machine.hostname || 'this machine'}, so it cannot be disconnected.`, 'server_install', { host: machine.hostname });
    }
    await refuseLeader(db, config, [id]);
    await disconnectMachines(ctx, [id]);
    return reply.code(204).send();
  });

  /* The CEO's choice of a machine's place in the order the server passes on in: left to the score, a place by hand,
     or kept from the server. His alone, by himself or through the orchestrator. */
  app.put('/api/machines/:id/priority', async (req, reply) => {
    const me = await requirePerson(req, db);
    if (!me.isOwner || me.viaHead) throw notCeo();
    const { id } = IdParams.parse(req.params);
    const { pin } = PriorityBody.parse(req.body);
    await ownMachine(me, id);
    await setPriority(ctx, id, pin);
    return reply.code(204).send();
  });

  /* A human owner's or CEO's confirmed permanent deletion of a kept hornhoof_old_<stamp> database (#2411). */
  app.post('/api/machines/:id/old-databases/drop', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const [machine] = await db
      .select()
      .from(machines)
      .where(and(eq(machines.id, id), eq(machines.companyId, me.companyId), isNull(machines.revokedAt), shownMachine(config)));
    if (!machine) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
    assertHumanOwnerOrCeo(me, machine.personId);
    const { name } = DropOldDatabaseBody.parse(req.body);
    askDropOldDatabase(ctx, machine.id, name);
    return reply.code(202).send({ dropping: name });
  });

  /* The CEO's request for a new copy on a machine whose keeper gave its copy up. His alone, by himself or through the
     orchestrator. */
  app.post('/api/machines/:id/copy/retry', async (req, reply) => {
    const me = await requirePerson(req, db);
    if (!me.isOwner || me.viaHead) throw notCeo();
    const { id } = IdParams.parse(req.params);
    await ownMachine(me, id);
    askCopyRetry(ctx, id);
    return reply.code(204).send();
  });

  /* The CEO's request to move the server to this machine, and its taking off. His alone, by himself or through the
     orchestrator. */
  app.post('/api/machines/:id/move', async (req, reply) => {
    const me = await requirePerson(req, db);
    if (!me.isOwner || me.viaHead) throw notCeo();
    const { id } = IdParams.parse(req.params);
    await ownMachine(me, id);
    await askMove(ctx, id, me.id);
    return reply.code(202).send({ state: 'preparing' });
  });

  app.delete('/api/machines/:id/move', async (req, reply) => {
    const me = await requirePerson(req, db);
    if (!me.isOwner || me.viaHead) throw notCeo();
    const { id } = IdParams.parse(req.params);
    await ownMachine(me, id);
    await cancelMove(ctx, id);
    return reply.code(204).send();
  });

  /* Whether the machine takes the company's test runs, and whether it keeps the company's backups. A machine lent again
     may take a run that waits. */
  app.patch('/api/machines/:id', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { fileStoreLimitBytes: limit, departments: chosen, ...ticks } = TicksBody.parse(req.body);
    const area = limit === undefined ? {} : { fileStoreLimitBytes: limit };
    /* What a machine gives the company's files, and the departments it works for, are its owner's decision or the CEO's,
       never one a head carries out. */
    if ((limit !== undefined || chosen !== undefined) && me.viaHead) throw notCeo();
    const said = { lendsTests: machines.lendsTests, keepsBackups: machines.keepsBackups, fileStoreLimitBytes: machines.fileStoreLimitBytes };
    /* The server's own row, which no card shows, takes only its area, and only from the CEO, by himself or through the
       orchestrator. */
    const own = await findThisMachine(db, config);
    if (own?.id === id) {
      const [row] = await db.select(idOnly(machines)).from(machines).where(and(eq(machines.id, id), eq(machines.companyId, me.companyId)));
      if (!row || limit === undefined || chosen !== undefined || Object.keys(ticks).length > 0) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
      if (!me.isOwner) throw notCeo();
      return (await db.update(machines).set(area).where(eq(machines.id, id)).returning(said))[0];
    }
    const machine = await ownMachine(me, id);
    if (limit !== undefined) {
      if (!machine.networkId) throw new ApiError(400, 'validation', "This machine has no keeper, so it keeps none of the company's files.");
      /* More room on another person's machine is the CEO's to give; less, anyone who may change the machine gives. */
      if (areaOf(limit) > areaOf(machine.fileStoreLimitBytes) && machine.personId !== me.id && !me.isOwner) throw notCeo();
    }
    /* A machine works for the departments of the company the person has themselves, and keeps the others it worked for. */
    const named = chosen === undefined ? [] : (await departmentsListed(db, me)).map(d => d.id);
    if (chosen?.some(dept => !named.includes(dept))) throw new ApiError(403, 'forbidden', 'This department is not one you have.', 'not_your_department');
    await ownerHasNewTicks(db, me.companyId, id, chosen);
    const [now] = Object.keys({ ...ticks, ...area }).length
      ? await db.update(machines).set({ ...ticks, ...area }).where(eq(machines.id, id)).returning(said)
      : await db.select(said).from(machines).where(eq(machines.id, id));
    if (chosen !== undefined) await setMachineDepartments(db, machine, [...new Set(chosen)], named);
    if (ticks.lendsTests) await pumpTests(ctx);
    return chosen === undefined ? now : { ...now, departments: ((await departmentsOfMachines(db, me.companyId)).get(id) ?? []).filter(dept => named.includes(dept)) };
  });

  const imageOf = (part: 'node' | 'updater') => nodeImageOfBuild({
    image: config.image,
    commit: config.commit,
    part,
    digestOf: async tag => (await ctx.updates.siblings(tag))[part],
    onError: err => app.log.warn({ error: loggable(err) }, `Could not read this build's ${part} image from the registry, so install.sh names it by its tag.`),
  });
  const nodeImage = imageOf('node');
  const updaterImage = imageOf('updater');

  /* Every command that installs or updates a node runs this script, so the machine gets the node of this server's build, and
     the updater of the nodes reads it for the same. The hash of the server's own computer tells nothing of its key. */
  app.get('/install.sh', async (_req, reply) => {
    const script = await readFile(config.installScript, 'utf8');
    const server = await publicUrl(db, config);
    const [image, updater] = await Promise.all([nodeImage(), updaterImage()]);
    return reply
      .type('text/plain; charset=utf-8')
      .header('cache-control', 'no-cache')
      .send(script.replaceAll('__HORNHOOF_SERVER__', server).replaceAll('__HORNHOOF_NODE_IMAGE__', image).replaceAll('__HORNHOOF_UPDATER_IMAGE__', updater)
        .replaceAll('__HORNHOOF_HOST_ID__', config.hostId ?? ''));
  });

  /* The command on Windows runs this one, which runs the same install.sh in a container of the updater image of this build. */
  app.get('/install.ps1', async (_req, reply) => {
    const script = await readFile(join(dirname(config.installScript), 'install.ps1'), 'utf8');
    const [server, updater] = await Promise.all([publicUrl(db, config), updaterImage()]);
    return reply
      .type('text/plain; charset=utf-8')
      .header('cache-control', 'no-cache')
      .send(script.replaceAll('__HORNHOOF_SERVER__', server).replaceAll('__HORNHOOF_UPDATER_IMAGE__', updater));
  });
}
