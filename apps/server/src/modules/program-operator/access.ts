import { ofOperations, type Agent } from './staff.js';
import { randomUUID } from 'node:crypto';
import { ProgramKey, type OperatorQuestion, type ProgramInputResult, type ProgramView } from '@hornhoof/protocol/program-operator';
import { redactExact } from '@hornhoof/protocol/redaction';
import { and, desc, eq, isNotNull, isNull, ne, or } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, departments, jobs, nodes, programOperatorCases, subscriptions } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { ApiError } from '../../errors.js';
import { agentParty } from '../events/parties.js';
import { identityOf, nodeIdentity, ownBuiltin } from '../nodes/hub.js';
import { liveNode } from '../nodes/nodes.js';
import { logTurnFact } from '../tasks/turn-log.js';
import type { OperatorCaller } from './authorization.js';
import { settleAnsweredQuestions, syncOperatorCases } from './cases.js';
import { operatorNotification } from './notifications.js';
import { pictureSecrets, renderPicture, storeCasePicture } from './pictures.js';
import { goingOn, programNodeOnPlan, reachedNode } from './recovery-state.js';
import { requestProgramInput, requestProgramView, type ProgramAt } from './rpc.js';
import { operatorTransaction } from './transactions.js';
type Job = typeof jobs.$inferSelect;
type Program = ProgramAt & { job: Job; name: string };
type ViewInput = { employee: string };
type KeysInput = { employee: string; snapshot: string; keys?: string[]; text?: string; reason: string; decision?: 'allowed' | 'denied' };

export const accessRefused = () => new ApiError(403, 'forbidden', "Only the orchestrator and Operations look at another employee's program and type into it.", 'agent_not_ready');
const unavailable = (reason: string) => new ApiError(409, 'unavailable', `The program screen is unavailable: ${reason}.`, 'programs_unavailable');

/* The advertised role is no authority: the current employee, its department and its running turn are. The orchestrator answers
   for nothing standing still anywhere, and Operations keep the programs going, so they act on any employee's program. */
export async function authorizeAccess(ctx: Ctx, caller: OperatorCaller): Promise<Agent> {
  const [found] = await ctx.db.select({ me: agents, department: departments }).from(agents)
    .innerJoin(jobs, eq(jobs.id, caller.id)).leftJoin(departments, and(eq(departments.id, agents.departmentId), eq(departments.companyId, caller.companyId)))
    .where(and(eq(agents.id, caller.agentId), eq(agents.companyId, caller.companyId), isNull(agents.removedAt), isNull(agents.switchedOffAt), eq(jobs.agentId, agents.id), eq(jobs.companyId, caller.companyId), eq(jobs.status, 'running')));
  if (!found) throw accessRefused();
  if (found.me.kind !== 'orchestrator' && !await ofOperations(ctx.db, found.me, found.department)) throw accessRefused();
  return found.me;
}

async function activeProgram(ctx: Ctx, target: Agent): Promise<Program | null> {
  const [active] = await ctx.db.select({ job: jobs, sub: subscriptions }).from(jobs)
    .innerJoin(subscriptions, and(eq(subscriptions.id, jobs.subscriptionId), eq(subscriptions.companyId, target.companyId)))
    .leftJoin(nodes, and(eq(nodes.id, jobs.nodeId), eq(nodes.subscriptionId, subscriptions.id), liveNode))
    .where(and(eq(jobs.agentId, target.id), eq(jobs.companyId, target.companyId), eq(jobs.kind, 'conversation'), goingOn, or(eq(subscriptions.kind, 'api_key'), isNotNull(nodes.id))))
    .orderBy(desc(jobs.createdAt)).limit(1);
  const node = active && identityOf(active.sub, active.job.nodeId, active.job.builtinMachine, ownBuiltin(ctx.config));
  return active && node ? { agentId: target.id, node, job: active.job, name: target.name } : null;
}

async function lastConversationJob(ctx: Ctx, target: Agent, nodeId: string): Promise<Job | null> {
  const base = and(eq(jobs.agentId, target.id), eq(jobs.companyId, target.companyId), eq(jobs.kind, 'conversation'));
  const [onNode] = await ctx.db.select().from(jobs).where(and(base, eq(jobs.nodeId, nodeId), reachedNode)).orderBy(desc(jobs.createdAt)).limit(1);
  if (onNode) return onNode;
  const [any] = await ctx.db.select().from(jobs).where(base).orderBy(desc(jobs.createdAt)).limit(1);
  return any ?? null;
}

async function personalProgram(ctx: Ctx, target: Agent, sub: typeof subscriptions.$inferSelect): Promise<Program> {
  const nodeId = await programNodeOnPlan(ctx, { agentId: target.id, companyId: target.companyId, subscriptionId: sub.id, placedNodeId: target.nodeId });
  const job = nodeId ? await lastConversationJob(ctx, target, nodeId) : null;
  if (!nodeId || !job) throw unavailable('no_program');
  return { agentId: target.id, node: nodeIdentity(nodeId), job, name: target.name };
}

async function apiKeyProgram(ctx: Ctx, target: Agent): Promise<Program> {
  const [found] = await ctx.db.select({ job: jobs, sub: subscriptions }).from(jobs)
    .innerJoin(subscriptions, and(eq(subscriptions.id, jobs.subscriptionId), eq(subscriptions.companyId, target.companyId), eq(subscriptions.kind, 'api_key')))
    .where(and(eq(jobs.agentId, target.id), eq(jobs.companyId, target.companyId), eq(jobs.kind, 'conversation'), reachedNode))
    .orderBy(desc(jobs.createdAt)).limit(1);
  const node = found && identityOf(found.sub, null, found.job.builtinMachine ?? target.builtinMachine, ownBuiltin(ctx.config));
  if (!found || !node) throw unavailable('no_program');
  return { agentId: target.id, node, job: found.job, name: target.name };
}

/* The employee's program, of any department and on any plan: a turn going on now, else on a personal plan on the node its
   recovery state is asked on too, else on a key where its last turn ran. Never the caller's own, and never a person's own
   assistant's, which is its owner's alone. */
async function programOf(ctx: Ctx, me: Agent, employee: string): Promise<Program> {
  const [target] = await ctx.db.select().from(agents).where(and(eq(agents.id, employee), eq(agents.companyId, me.companyId), ne(agents.kind, 'assistant'), isNull(agents.removedAt)));
  if (!target || target.id === me.id) throw accessRefused();
  const active = await activeProgram(ctx, target);
  if (active) return active;
  const [sub] = target.subscriptionId
    ? await ctx.db.select().from(subscriptions).where(and(eq(subscriptions.id, target.subscriptionId), eq(subscriptions.companyId, me.companyId), isNull(subscriptions.removedAt)))
    : [];
  if (!sub) throw unavailable('no_program');
  return sub.kind === 'personal' ? personalProgram(ctx, target, sub) : apiKeyProgram(ctx, target);
}

/* Only the values of secrets are masked; the rest of the screen, the question and the input line are as the program shows them. */
export async function readProgramView(ctx: Ctx, caller: OperatorCaller, input: ViewInput) {
  const me = await authorizeAccess(ctx, caller);
  const program = await programOf(ctx, me, input.employee);
  const view = await requestProgramView(ctx, program);
  if (!view || view.result !== 'ok' || !view.snapshot) throw unavailable(view?.reason ?? 'node_unavailable');
  const secrets = await pictureSecrets(ctx, me.companyId);
  const { rendered } = await renderPicture(view, secrets);
  await settleLook(ctx, program, view, rendered.png);
  await keepForCase(ctx, caller, program, rendered.png);
  return {
    employee: program.agentId, name: program.name, job: view.jobId, instance: view.instance, snapshot: view.snapshot, state: view.state,
    tool: view.tool && masked(view.tool, secrets), question: maskedQuestion(view.question, secrets), input: view.input, undelivered: view.undelivered, png: rendered.png, text: rendered.text,
  };
}

/* Text goes in as a paste, then the keys, into the program the fresh snapshot showed. Any key goes, Ctrl+U and Escape too, and
   any question is answered, the owner's own too. A lost answer is unknown and nothing sends it again. */
export async function sendProgramInput(ctx: Ctx, caller: OperatorCaller, input: KeysInput): Promise<Outcome> {
  const typed = typedOf(input);
  const me = await authorizeAccess(ctx, caller);
  const program = await programOf(ctx, me, input.employee);
  const action = randomUUID();
  const entry: Entry = { me, caller, program, input, typed, reply: null, outcome: { action, result: 'unknown', reason: 'action_unknown' } };
  /* Persist the actor, keys and snapshot before dispatch. Only the node's masked reply may supply the text and reason. */
  await record(ctx, entry, 'requested');
  const reply = await requestProgramInput(ctx, program, { action, snapshot: input.snapshot, ...typed, auditReason: input.reason });
  const outcome = outcomeOf(action, reply);
  await record(ctx, { ...entry, reply, outcome }, 'finished');
  return outcome;
}

type Outcome = { action: string; result: ProgramInputResult['result']; reason: ProgramInputResult['reason'] };
type Typed = { keys: string[]; text: string | null };
type Entry = { me: Agent; caller: OperatorCaller; program: Program; input: KeysInput; typed: Typed; reply: ProgramInputResult | null; outcome: Outcome };

/* Keys by their tmux names and text, one of them at least. */
function typedOf(input: KeysInput): Typed {
  const keys = input.keys ?? [], text = input.text || null;
  if (!keys.length && !text) throw new ApiError(400, 'validation', 'Give keys, text or both.', 'agent_not_ready');
  if (!keys.every(key => ProgramKey.safeParse(key).success)) throw new ApiError(400, 'validation', 'Name each key as tmux does: Enter, Escape, Tab, BSpace, Up, PageDown, F5, a letter or a digit, with C-, M- or S- before it for Ctrl, Alt or Shift, as in C-u.', 'agent_not_ready');
  return { keys, text };
}

const outcomeOf = (action: string, reply: ProgramInputResult | null): Outcome =>
  reply ? { action, result: reply.result, reason: reply.reason } : { action, result: 'unknown', reason: 'action_unknown' };

/* Anyone's look at the program at work asking nothing closes its question cases, and its node hears of it. */
async function settleLook(ctx: Ctx, program: Program, view: ProgramView, png: Buffer): Promise<void> {
  const settled = await operatorTransaction(ctx, async (tx, inside) => {
    await tx.select(idOnly(agents)).from(agents).where(eq(agents.id, program.agentId)).for('update');
    return settleAnsweredQuestions(inside, program.agentId, view, png);
  });
  if (settled.length) await syncOperatorCases(ctx, program.agentId);
}

/* The program operator's look at the case it was given is the picture its report carries. */
async function keepForCase(ctx: Ctx, caller: OperatorCaller, program: Program, png: Buffer): Promise<void> {
  await operatorTransaction(ctx, async tx => {
    await tx.select(idOnly(agents)).from(agents).where(eq(agents.id, program.agentId)).for('update');
    const [row] = await tx.select().from(programOperatorCases).where(and(eq(programOperatorCases.agentId, program.agentId), eq(programOperatorCases.companyId, caller.companyId), eq(programOperatorCases.operatorJobId, caller.id), eq(programOperatorCases.status, 'open')));
    if (row) await storeCasePicture(tx, ctx.files, row, png);
  });
}

/* Who, why, which keys and what text with its secrets masked, and what came of it, in the employee's conversation. */
async function record(ctx: Ctx, entry: Entry, phase: 'requested' | 'finished'): Promise<void> {
  const { me } = entry;
  const secrets = await pictureSecrets(ctx, me.companyId);
  const job = await turnOf(ctx, entry);
  const action = { ...actionOf(entry, secrets), phase, case: await caseOf(ctx, entry), targetJobId: job.id };
  const actor = await agentParty(ctx, me.companyId, me.id);
  const kind = phase === 'requested' ? 'operatorInputIntent' : 'operatorAction';
  await logTurnFact(ctx, job, lineOf(entry, action), { notification: await operatorNotification(ctx, job), actor, from: 'agent', by: me.id, name: me.name, [kind]: action });
}

/* The turn the input went into, as the node said, or else the employee's last one. */
async function turnOf(ctx: Ctx, { program, reply }: Entry): Promise<Job> {
  if (!reply?.jobId) return program.job;
  const [job] = await ctx.db.select().from(jobs).where(and(eq(jobs.id, reply.jobId), eq(jobs.agentId, program.agentId)));
  return job ?? program.job;
}

/* The case this operator turn was given on the employee: a denial it reports rests on this record. */
async function caseOf(ctx: Ctx, { me, caller, program }: Entry): Promise<string | null> {
  const [held] = await ctx.db.select(idOnly(programOperatorCases)).from(programOperatorCases)
    .where(and(eq(programOperatorCases.agentId, program.agentId), eq(programOperatorCases.companyId, me.companyId), eq(programOperatorCases.operatorJobId, caller.id))).orderBy(desc(programOperatorCases.openedAt)).limit(1);
  return held?.id ?? null;
}

function actionOf({ me, caller, input, typed, reply, outcome }: Entry, secrets: string[]) {
  const question = maskedQuestion(reply?.question ?? null, secrets);
  return {
    id: outcome.action, operatorJobId: caller.id, instance: reply?.instance ?? null, snapshot: input.snapshot, at: new Date().toISOString(),
    actor: { id: me.id, name: me.name }, keys: typed.keys, key: typed.keys.at(-1) ?? null,
    /* Only the node knows every secret it runs with. No raw text or reason enters either journal before its masked reply. */
    text: reply?.text == null ? null : masked(reply.text, secrets), reason: reply ? masked(reply.auditReason, secrets) : null,
    textProvided: typed.text !== null, reasonProvided: Boolean(input.reason), result: outcome.result, error: outcome.reason,
    question, requestedDecision: input.decision, ...decided(input, question, outcome),
  };
}

/* A program asks permission before it acts, and a protected question is such a request on sign-in, consent, payment or secrets:
   both are answered allowed or denied. A work question is answered in words. */
export const takesDecision = (kind: OperatorQuestion['kind']) => kind === 'permission' || kind === 'protected';

/* An answer to a question of permission, given and taken. */
function decided(input: KeysInput, question: OperatorQuestion | null, outcome: Outcome) {
  return input.decision && question && takesDecision(question.kind) && outcome.result === 'applied' ? { decision: input.decision, permissionDecision: true } : {};
}

function lineOf({ me, input }: Entry, action: ReturnType<typeof actionOf> & { phase: 'requested' | 'finished' }): string {
  const said = [action.keys.length ? `keys ${action.keys.join(' ')}` : '', action.text ? `text "${action.text}"` : action.textProvided ? 'text [not recorded]' : ''].filter(Boolean).join(' and ');
  const choice = 'permissionDecision' in action ? ` Decision: ${input.decision}. Request: ${action.question!.text}.` : '';
  const result = action.phase === 'requested' ? 'requested' : `${action.result}${action.error ? ` (${action.error})` : ''}`;
  return `${me.name}, ${said}: ${result}. Reason: ${action.reason ?? '[not recorded]'}.${choice}`;
}

export function masked(text: string, secrets: string[]): string {
  return redactExact(text, secrets, 'literal');
}

function maskedQuestion(question: OperatorQuestion | null, secrets: string[]): OperatorQuestion | null {
  return question ? { ...question, tool: question.tool && masked(question.tool, secrets), text: masked(question.text, secrets), callId: question.callId && masked(question.callId, secrets) } : null;
}
export { operationsStaff, OPERATIONS_ROLES, ofOperations, inOperations } from './staff.js';
