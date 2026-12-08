import { randomUUID } from 'node:crypto';
import { OUTSIDE_MATERIAL, repoFolder, type Workspace } from '@hornhoof/protocol';
import type { EchelonOneShot, EchelonStage, EchelonsSnapshot } from '@hornhoof/protocol/echelons';
import { and, asc, eq, inArray, isNotNull, notExists, TransactionRollbackError } from 'drizzle-orm';
import { alias } from 'drizzle-orm/pg-core';
import type { Ctx } from '../../app.js';
import { agents, jobs, oneShotCalls, subscriptions, taskRoutes, tasks, type CallVerdict } from '../../db/schema.js';
import { loggable } from '../../errors.js';
import { quote } from '../conversation/prompt.js';
import { repoAt } from '../departments/repository.js';
import { dispatchJob } from '../jobs/dispatch.js';
import { KEY_NOT_HELD, mayHoldKey } from '../nodes/builtin.js';
import { identityOf, nodeIdentity, ownBuiltin } from '../nodes/hub.js';
import { planNodes, type NodeRow } from '../nodes/nodes.js';
import { modelName, runsModel, turnModel, type ModelPlan } from '../conversation/model-nodes.js';
import { CLOSED, refuse, type Task, type Wake } from '../tasks/state.js';
import { note, published } from '../tasks/events.js';
import { keepWakes, wakeQueued } from '../tasks/outbox.js';
import { taskFor } from '../testruns/run-records.js';
import type { ToolJob } from '../tools/job.js';
import { onTask } from '../tasks/file-policy.js';
import { nodeHeld, nodeHeldFrom, RESTART_LEASE_MS } from '../updates/drain-state.js';

type Call = typeof oneShotCalls.$inferSelect;
type Job = typeof jobs.$inferSelect;
type Repo = NonNullable<Workspace['repo']>;

/* How much of each answer the caller's wake and the task's history carry; calls gives it whole. */
const SHOWN_CHARS = 6000;

export type CallsInput = { task?: number | string; brief: string; inputs?: string[]; count?: number; branch?: string; read?: boolean; verdict?: boolean; judge?: string; minutes?: number; wait?: boolean };

/* Callers that wait in their tool call for their batch to end, by batch. One whose call goes away is woken instead. */
const waiting = new Map<string, (account: string) => 'delivered' | 'gone'>();

/* Where the calls of a turn run: the caller's own plan, on the machine its turn runs on, or another of that plan's machines
   that is online. */
type Place = { subscriptionId: string; nodeId: string | null; builtinMachine: string | null };

export const NO_MACHINE = 'No machine of your plan is online to run one-shot calls. Start one of its machines, or do the work in your own turn.';

async function placeOf(ctx: Ctx, job: ToolJob): Promise<Place> {
  const [row] = await ctx.db.select({ job: jobs, sub: subscriptions }).from(jobs).innerJoin(subscriptions, eq(subscriptions.id, jobs.subscriptionId)).where(eq(jobs.id, job.id));
  if (!row || row.sub.removedAt) throw refuse(409, 'machine_offline', NO_MACHINE);
  const { sub } = row;
  const at = (nodeId: string | null, builtinMachine: string | null): Place => ({ subscriptionId: sub.id, nodeId, builtinMachine });
  if (sub.kind === 'api_key') return at(null, await keyMachine(ctx, sub, row.job.builtinMachine));
  const { online, none } = await callNodes(ctx, sub, job.agentId);
  const node = online.find(n => n.id === row.job.nodeId) ?? online[0];
  if (!node) throw refuse(409, 'machine_offline', none);
  return at(node.id, null);
}

/* The online nodes of the plan whose accounts run the caller's model, as its turns go, and what a caller is told when there
   is none (#2146). Calls count in no turn limit. */
async function callNodes(ctx: Ctx, sub: ModelPlan & { id: string }, agentId: string): Promise<{ online: NodeRow[]; none: string }> {
  const all = await planNodes(ctx.db, [sub.id]);
  const [caller] = await ctx.db.select({ model: agents.model }).from(agents).where(eq(agents.id, agentId));
  const model = turnModel(sub, caller?.model);
  const runs = runsModel(ctx, all, model);
  const online = all.filter(n => n.status === 'ready' && ctx.hub.isOnline(nodeIdentity(n.id)) && runs(n));
  return { online, none: model && all.some(n => !runs(n)) ? noMachineFor(modelName(sub, model)) : NO_MACHINE };
}

export const noMachineFor = (model: string) => `No machine of your plan that runs ${model} is online to run one-shot calls. Start one of them, or do the work in your own turn.`;

/* The machine an API key's calls run on, the one of the caller's turn: online, and one that may hold the key. */
async function keyMachine(ctx: Ctx, sub: { kind: 'api_key' | 'personal'; companyId: string }, machine: string | null): Promise<string | null> {
  const node = identityOf(sub, null, machine, ownBuiltin(ctx.config));
  if (!node || !ctx.hub.isOnline(node)) throw refuse(409, 'machine_offline', NO_MACHINE);
  if (!(await mayHoldKey(ctx, ctx.db, sub.companyId, machine))) throw refuse(409, 'machine_offline', KEY_NOT_HELD);
  return machine;
}

/* The stage of the task's echelons it is at now, if any, and how its route runs it as one-shot calls when the caller holds it. */
async function stageOf(ctx: Ctx, task: Task, agentId: string): Promise<{ stage: EchelonStage | null; oneShot: EchelonOneShot | null }> {
  const [route] = await ctx.db.select({ state: taskRoutes.state }).from(taskRoutes).where(eq(taskRoutes.taskId, task.id));
  const stage = route && ['active', 'waiting'].includes(route.state.phase) ? route.state.stage : null;
  return { stage, oneShot: (stage && heldOneShot(route!.state, agentId)) || null };
}

/* The one-shot stage the agent holds now on this route, if it holds one. */
function heldOneShot(state: Pick<EchelonsSnapshot, 'stage' | 'stages' | 'oneShot'>, agentId: string): EchelonOneShot | null {
  const at = state.stage && state.stages.find(step => step.stage === state.stage);
  return at && at.status === 'active' && at.ownerAgentId === agentId ? (state.oneShot?.[at.stage] ?? null) : null;
}

/* What the owner of a one-shot stage is told when the stage comes to them. */
export function oneShotStageNote(task: Pick<Task, 'number'>, state: Pick<EchelonsSnapshot, 'stage' | 'stages' | 'oneShot'>, agentId: string): string | null {
  const one = heldOneShot(state, agentId);
  if (!one) return null;
  const calls = `${one.fanOut} ${one.fanOut === 1 ? 'call' : 'calls'}`;
  return one.judge
    ? `This stage of #${task.number} is one-shot: start_calls runs it as ${calls} of your plan on your brief, then a judge call that reads every answer. Pass branch to start_calls for a worker checkout. Give the judge the evidence it can inspect, then decide the stage after reading its verdict.`
    : `This stage of #${task.number} is one-shot: start_calls runs it as ${calls} of your plan on your brief. Pass branch to start_calls for a worker checkout, then decide the stage after reading the answers.`;
}

const VERDICT_ASK = 'End your answer with one line of its own: VERDICT: {"pass": true or false, "reason": "<one sentence>"}';

/* What a reading call is told of its clone (#2332). */
const READING = "The clone may hold only the folders the branch changed against the repository's default branch. Read the diff with git diff $(git merge-base origin/HEAD HEAD)..HEAD, and any other file of any revision with git show <revision>:<path>. Install nothing: this call reads the code and the diff only.";

/* What a call is sent: who it is and how it works, the brief, its own input, and the verdict when one is asked for. */
export function callPrompt(c: Pick<Call, 'brief' | 'input' | 'wantsVerdict'>, repo: Pick<Repo, 'url' | 'branch'> | null, read = false): string {
  const parts = [
    'You are a one-shot worker: you get one brief, do it in this run and answer once. Nobody answers questions while you work, and nothing of this run is kept for a next one, so decide on your own and say in your answer what you assumed.',
    OUTSIDE_MATERIAL,
    ...(repo ? [`Your folder holds a fresh clone of ${repo.url} at branch ${repo.branch}, in ./${repoFolder(repo.url)}. Keep the input branch intact. If the brief calls for a push, use a separate branch assigned to this call.`] : []),
    ...(repo && read ? [READING] : []),
    `Brief:\n${c.brief}`,
    ...(c.input ? [`Input of this call:\n${quote(c.input)}`] : []),
    ...(c.wantsVerdict ? [VERDICT_ASK] : []),
  ];
  return parts.join('\n\n');
}

/* What the judge of a batch is sent: the brief of the others, its own, and every answer. */
function judgePrompt(judge: string, brief: string, done: { call: Call; job: Job }[]): string {
  const answers = done.map(({ call, job }) => `Call ${call.number} ${job.status === 'done' ? 'answered' : 'failed'}:\n${call.input ? `Its input:\n${quote(call.input)}\nIts result:\n` : ''}${quote(answerOf(job) || '(nothing)')}`);
  return [
    `You are the judge of ${done.length} one-shot ${done.length === 1 ? 'call' : 'calls'} that ran on one brief. Read their answers and decide; nobody answers questions while you work.`,
    OUTSIDE_MATERIAL,
    `Their brief, for context:\n${quote(brief)}`,
    `Your brief:\n${judge}`,
    ...answers,
    VERDICT_ASK,
  ].join('\n\n');
}

/* The verdict on the last line of an answer that has one. */
export function verdictOf(text: string | null): CallVerdict | null {
  const line = (text ?? '').trimEnd().split('\n').reverse().find(l => l.trim());
  const found = line && /^\s*VERDICT:\s*(\{.*\})\s*$/.exec(line);
  if (!found) return null;
  try {
    const parsed = JSON.parse(found[1]!) as unknown;
    if (parsed && typeof parsed === 'object' && typeof (parsed as CallVerdict).pass === 'boolean') return { pass: (parsed as CallVerdict).pass, reason: String((parsed as CallVerdict).reason ?? '') };
  } catch {
    /* Not a verdict. */
  }
  return null;
}

const answerOf = (job: Pick<Job, 'status' | 'result' | 'tail'>) => (job.status === 'done' ? job.result ?? '' : job.result || job.tail);
const ended = (job: Pick<Job, 'status'>) => job.status !== 'queued' && job.status !== 'running';
const cut = (text: string, max = SHOWN_CHARS) => (text.length > max ? `${text.slice(0, max)}\n[cut here; calls gives it whole]` : text);

/* The caller's model, when its plan runs it; else the program's own default. */
async function modelOf(ctx: Ctx, agentId: string, subscriptionId: string): Promise<string | null> {
  const [row] = await ctx.db.select({ model: agents.model, provider: subscriptions.provider, models: subscriptions.models }).from(agents).innerJoin(subscriptions, eq(subscriptions.id, subscriptionId)).where(eq(agents.id, agentId));
  return row ? turnModel(row, row.model) : null;
}

type Sending = { call: Call; job: Job; place: Pick<Place, 'subscriptionId' | 'nodeId' | 'builtinMachine'>; repo: Repo | null; read?: boolean };
type Sent = 'sent' | 'waits' | 'failed';

/* As long as an update may hold a node: its wait for the work on it, then its restart. */
const machineWaitMs = (ctx: Ctx): number => ctx.config.nodeUpdateWaitMs + RESTART_LEASE_MS;

/* Each call goes to its node. One whose node is held for an update waits for it to come back, from since on; one that
   cannot go out otherwise ends at once, and its batch hears of it as of any end. */
async function send(ctx: Ctx, { call, job, place, repo, read = false }: Sending, since = new Date()): Promise<Sent> {
  const sent = await dispatchJob(ctx, {
    id: job.id,
    ...place,
    prompt: job.prompt,
    sessionId: null,
    model: await modelOf(ctx, call.callerAgentId, place.subscriptionId),
    timeoutMs: job.timeoutMs,
    instructions: null,
    toolToken: null,
    call: true,
    withTurn: await turnRunsThere(ctx, call, place),
    ...(repo ? { workspace: { key: job.id, repo, ...(read ? { read: true } : {}) } } : {}),
  });
  if (sent) {
    await calledOffMeanwhile(ctx, job, place);
    return 'sent';
  }
  /* A judge goes where its calls ran, and a call that waited where it was to go: either may have come to be a machine that
     may not hold the key, which no wait mends. */
  if (place.builtinMachine && !(await mayHoldKey(ctx, ctx.db, call.companyId, place.builtinMachine))) {
    await endCall(ctx, job, KEY_NOT_HELD);
    return 'failed';
  }
  if (await waitsForUpdate(ctx, job, place, since)) return 'waits';
  await endCall(ctx, job, NO_MACHINE);
  return 'failed';
}

/* A call stopped while it went out: the stop's word to its node may have come before the call itself, which the node then
   runs, so the node hears it again. A stop writes its end before it tells the node, so one or the other comes after the
   call (#2295). */
async function calledOffMeanwhile(ctx: Ctx, job: Job, place: Sending['place']): Promise<void> {
  const [now] = await ctx.db.select({ status: jobs.status }).from(jobs).where(eq(jobs.id, job.id));
  if (!now || !ended(now)) return;
  const node = await nodeOfCall(ctx, place);
  if (node) ctx.hub.send(node, { type: 'job.cancel', jobId: job.id });
}

/* A call that did not go out ends here, saying why, and its batch hears of it as of any end. */
async function endCall(ctx: Ctx, job: Job, tail: string): Promise<void> {
  const [ended] = await ctx.db.update(jobs).set({ status: 'failed', error: 'machine_offline', tail, waitsForMachine: null, finishedAt: new Date() }).where(and(eq(jobs.id, job.id), eq(jobs.status, 'queued'))).returning({ id: jobs.id });
  if (ended) await callEnded(ctx, job.id);
}

/* Whether the turn that started the call still runs on the node it goes to, which then waits for that turn anyway. */
async function turnRunsThere(ctx: Ctx, call: Call, place: Sending['place']): Promise<boolean> {
  if (!call.callerJobId) return false;
  const [turn] = await ctx.db.select({ status: jobs.status, nodeId: jobs.nodeId, builtinMachine: jobs.builtinMachine }).from(jobs).where(eq(jobs.id, call.callerJobId));
  return turn?.status === 'running' && turn.nodeId === place.nodeId && (place.nodeId !== null || turn.builtinMachine === place.builtinMachine);
}

/* The node a call goes to, while its plan is there. */
async function nodeOfCall(ctx: Ctx, place: Sending['place']) {
  const [sub] = await ctx.db.select().from(subscriptions).where(eq(subscriptions.id, place.subscriptionId));
  return sub && !sub.removedAt ? identityOf(sub, place.nodeId, place.builtinMachine, ownBuiltin(ctx.config)) : null;
}

/* A call whose node waits for an update, or restarts for one, waits for the node to come back: it is on no node meanwhile. */
async function waitsForUpdate(ctx: Ctx, job: Job, place: Sending['place'], since: Date): Promise<boolean> {
  const node = await nodeOfCall(ctx, place);
  if (!node || !nodeHeld(ctx, node)) return false;
  const [held] = await ctx.db.update(jobs).set({ waitsForMachine: since }).where(and(eq(jobs.id, job.id), eq(jobs.status, 'queued'))).returning({ id: jobs.id });
  return held !== undefined;
}

/* The fresh clone a call that waited goes out with: the branch it named, of its task's repository as it is now. */
async function repoOfCall(ctx: Ctx, call: Call): Promise<Repo | null> {
  if (!call.branch) return null;
  const [task] = await ctx.db.select({ productId: tasks.productId, departmentId: tasks.departmentId }).from(tasks).where(eq(tasks.id, call.taskId));
  const found = task ? await repoAt(ctx, [task.productId, task.departmentId]) : null;
  return found ? { ...found.repo, branch: call.branch } : null;
}

/* One call that waits for its machine: it ends once it waited the limit, and goes once its node is back and takes it. */
async function sendWaiting(ctx: Ctx, call: Call, job: Job): Promise<void> {
  const since = job.waitsForMachine!;
  if (Date.now() - since.getTime() >= machineWaitMs(ctx)) return endCall(ctx, job, `It waited ${took(machineWaitMs(ctx))} for the machine of your plan to come back from its update. Start one of its machines, or do the work in your own turn.`);
  const place = { subscriptionId: job.subscriptionId, nodeId: job.nodeId, builtinMachine: job.builtinMachine };
  const node = await nodeOfCall(ctx, place);
  if (node && (!ctx.hub.isReady(node) || nodeHeldFrom(ctx, node, null, false, await turnRunsThere(ctx, call, place)))) return;
  const repo = await repoOfCall(ctx, call);
  if (call.branch && !repo) return endCall(ctx, job, `Its task's repository, to clone ${call.branch} from, is not set any more.`);
  const [claimed] = await ctx.db.update(jobs).set({ waitsForMachine: null }).where(and(eq(jobs.id, job.id), eq(jobs.status, 'queued'), eq(jobs.waitsForMachine, since))).returning({ id: jobs.id });
  if (claimed) await send(ctx, { call, job, place, repo, read: call.read }, since);
}

/* Calls that wait for their machine to come back from an update: as a node says hello, as one stops waiting for its update,
   and each minute for the limit. */
export async function sendWaitingCalls(ctx: Ctx): Promise<void> {
  const waiting = await ctx.db.select({ call: oneShotCalls, job: jobs }).from(jobs).innerJoin(oneShotCalls, eq(oneShotCalls.jobId, jobs.id))
    .where(and(isNotNull(jobs.waitsForMachine), eq(jobs.status, 'queued'))).orderBy(asc(jobs.waitsForMachine), asc(oneShotCalls.number));
  for (const { call, job } of waiting) {
    try {
      await sendWaiting(ctx, call, job);
    } catch (err) {
      ctx.log.error({ error: loggable(err), jobId: job.id }, 'A one-shot call that waits for its machine could not be sent.');
    }
  }
}

/* The repository whose branch each call of a batch works in a fresh clone of, when the batch names one. */
async function cloneOf(ctx: Ctx, task: Task, branch: string | undefined): Promise<Repo | null> {
  if (!branch) return null;
  const found = await repoAt(ctx, [task.productId, task.departmentId]);
  if (!found) throw refuse(409, 'repo_invalid', `#${task.number} has no repository to clone ${branch} from: its department has none set. Leave out branch to run in an empty folder.`);
  return { ...found.repo, branch };
}

/* Starts the calls on the caller's own plan and machine, one per input or count copies of the brief. */
export async function startCalls(ctx: Ctx, job: ToolJob, input: CallsInput, signal?: AbortSignal): Promise<string> {
  const task = await taskFor(ctx, job, input.task, 'work');
  if (CLOSED.includes(task.status)) throw refuse(409, 'task_invalid', `#${task.number} is closed.`);
  const place = await placeOf(ctx, job);
  const repo = await cloneOf(ctx, task, input.branch), read = input.read === true;
  /* At a one-shot stage its owner holds, the route says how many calls run it and what the judge reads them for. */
  const { stage, oneShot } = await stageOf(ctx, task, job.agentId);
  const judgeBrief = input.judge ?? oneShot?.judge ?? null;
  const inputs: (string | null)[] = input.inputs?.length ? input.inputs : Array.from({ length: input.count ?? oneShot?.fanOut ?? 1 }, () => null);
  const batch = randomUUID();
  const timeoutMs = (input.minutes ?? 0) * 60_000;
  const made = await ctx.db.transaction(async tx => {
    const out: Sending[] = [];
    for (const [i, text] of inputs.entries()) {
      const values = { brief: input.brief, input: text, wantsVerdict: input.verdict === true };
      const [row] = await tx
        .insert(jobs)
        .values({ companyId: job.companyId, subscriptionId: place.subscriptionId, nodeId: place.nodeId, builtinMachine: place.builtinMachine, kind: 'call', prompt: callPrompt(values, repo, read), timeoutMs })
        .returning();
      const [call] = await tx
        .insert(oneShotCalls)
        .values({ companyId: job.companyId, batch, number: i + 1, jobId: row!.id, callerAgentId: job.agentId, callerJobId: job.id, taskId: task.id, departmentId: task.productId ?? task.departmentId, stage, ...values, branch: repo?.branch ?? null, read, judgeBrief })
        .returning();
      out.push({ call: call!, job: row!, place, repo, read });
    }
    return out;
  });
  ctx.bus.publish(job.companyId, { type: 'org' });
  const answered = input.wait ? waitFor(batch, signal) : null;
  const sent: Sent[] = [];
  for (const one of made) sent.push(await send(ctx, one));
  if (answered) return answered;
  const n = made.length;
  const judged = judgeBrief ? ' Once they have all ended, a judge call reads every answer and gives its verdict.' : '';
  return `Started ${n} one-shot ${n === 1 ? 'call' : 'calls'} on #${task.number} in batch ${batch}. Each runs once on your plan's machine, as many at once as its memory holds, and answers.${judged}${waitWords(ctx, sent)} When the whole batch has ended you are woken on #${task.number} with every answer; calls with batch ${batch} shows how they go before that.`;
}

/* What the caller is told of calls that wait for their machine's update. */
function waitWords(ctx: Ctx, sent: Sent[]): string {
  const waiting = sent.filter(s => s === 'waits').length;
  const who = waiting === sent.length ? (waiting === 1 ? 'it waits' : 'they wait') : `${waiting} of them wait`;
  return waiting ? ` Your plan's machine is updating: ${who} for it and go once it is back, for up to ${took(machineWaitMs(ctx))}.` : '';
}

/* The account of the batch, once it has ended; or, when the caller's tool call goes away first, word that it is woken. */
function waitFor(batch: string, signal: AbortSignal | undefined): Promise<string> {
  return new Promise(resolve => {
    const done = (text: string) => {
      waiting.delete(batch);
      signal?.removeEventListener('abort', gone);
      resolve(text);
    };
    const gone = () => done(`You stopped waiting for batch ${batch}; you are woken on the task with every answer once it has ended.`);
    waiting.set(batch, text => {
      if (signal?.aborted) return 'gone';
      done(text);
      return 'delivered';
    });
    if (signal?.aborted) gone();
    else signal?.addEventListener('abort', gone, { once: true });
  });
}

/* The judge of a batch whose calls have all ended: it runs where they ran, once. */
async function startJudge(ctx: Ctx, calls: { call: Call; job: Job }[]): Promise<boolean> {
  const [first] = calls;
  if (!first?.call.judgeBrief) return false;
  const judgeBrief = first.call.judgeBrief;
  const prompt = judgePrompt(judgeBrief, first.call.brief, calls);
  const made = await ctx.db.transaction(async tx => {
    const [row] = await tx
      .insert(jobs)
      .values({ companyId: first.job.companyId, subscriptionId: first.job.subscriptionId, nodeId: first.job.nodeId, builtinMachine: first.job.builtinMachine, kind: 'call', prompt, timeoutMs: first.job.timeoutMs })
      .returning();
    const [call] = await tx
      .insert(oneShotCalls)
      .values({ ...pick(first.call), number: calls.length + 1, judge: true, jobId: row!.id, brief: judgeBrief, input: null, wantsVerdict: true, judgeBrief })
      .onConflictDoNothing()
      .returning();
    if (!call) tx.rollback();
    return { call: call!, job: row! };
  }).catch((err: unknown) => {
    /* Another end of the same batch started it first. */
    if (err instanceof TransactionRollbackError) return null;
    throw err;
  });
  if (!made) return true;
  ctx.bus.publish(first.job.companyId, { type: 'org' });
  await send(ctx, { ...made, place: { subscriptionId: first.job.subscriptionId, nodeId: first.job.nodeId, builtinMachine: first.job.builtinMachine }, repo: null });
  return true;
}

const pick = (c: Call) => ({ companyId: c.companyId, batch: c.batch, callerAgentId: c.callerAgentId, callerJobId: c.callerJobId, taskId: c.taskId, departmentId: c.departmentId, stage: c.stage });

const took = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ''}`;
};
const verdictWords = (v: CallVerdict) => `${v.pass ? 'passed' : 'did not pass'}${v.reason ? `: ${v.reason}` : ''}`;

/* One call in the caller's account of its batch. */
function callLine({ call, job }: { call: Call; job: Job }): string {
  const how = job.status === 'done' ? 'is done' : `failed${job.error ? ` (${job.error})` : ''}`;
  const verdict = call.verdict ? `, verdict: ${verdictWords(call.verdict)}` : call.wantsVerdict && job.status === 'done' ? ', with no verdict line' : '';
  const time = job.startedAt && job.finishedAt ? ` in ${took(job.finishedAt.getTime() - job.startedAt.getTime())}` : '';
  const what = call.input ? ` Its input: ${call.input}` : '';
  return `Call ${call.number} ${how}${verdict}.${time ? ` It ran${time}.` : ''}${what}\n\n${quote(cut(answerOf(job)) || '(nothing)')}`;
}

/* Hornhoof's account of a batch that ended: the judge first, then each call. */
function account(calls: { call: Call; job: Job }[]): string {
  const judge = calls.find(c => c.call.judge);
  const others = calls.filter(c => !c.call.judge);
  const done = others.filter(c => c.job.status === 'done').length;
  const start = Math.min(...calls.map(c => c.call.createdAt.getTime()));
  const end = Math.max(...calls.map(c => (c.job.finishedAt ?? new Date()).getTime()));
  const lines = [`They took ${took(end - start)}, and ${done} of ${others.length} ${others.length === 1 ? 'is' : 'are'} done.`];
  if (judge) {
    const verdict = judge.call.verdict ? `The judge's verdict: ${verdictWords(judge.call.verdict)}.` : judge.job.status === 'done' ? 'The judge gave no verdict line.' : `The judge failed${judge.job.error ? ` (${judge.job.error})` : ''}.`;
    lines.push('', verdict, '', quote(cut(answerOf(judge.job)) || '(nothing)'));
  }
  for (const c of others) lines.push('', callLine(c));
  lines.push('', `calls with batch ${calls[0]!.call.batch} gives every answer whole.`);
  return lines.join('\n');
}

async function batchOf(ctx: Ctx, batch: string): Promise<{ call: Call; job: Job }[]> {
  return ctx.db.select({ call: oneShotCalls, job: jobs }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).where(eq(oneShotCalls.batch, batch)).orderBy(asc(oneShotCalls.number));
}

/* What the history of the task keeps of a call that ended: its brief, input, answer, verdict and times. */
async function keepInHistory(ctx: Ctx, task: Task, { call, job }: { call: Call; job: Job }): Promise<void> {
  const answer = answerOf(job);
  const text = `${call.judge ? 'The judge call' : `One-shot call ${call.number}`} of batch ${call.batch} ${job.status === 'done' ? 'answered' : 'failed'}: ${cut(answer, 2000)}`;
  await note(ctx.db, task, {
    kind: 'call',
    actor: { agentId: call.callerAgentId },
    text,
    data: {
      batch: call.batch, number: call.number, judge: call.judge, brief: call.brief, input: call.input, stage: call.stage,
      status: job.status, error: job.error, result: cut(answer), verdict: call.verdict,
      startedAt: job.startedAt?.toISOString() ?? null, finishedAt: job.finishedAt?.toISOString() ?? null,
    },
  });
  published(ctx, task);
}

/* A call whose job ended: its verdict is read, the task's history keeps it, and once its whole batch, judge and all, has
   ended, the caller hears how it went, once. */
export async function callEnded(ctx: Ctx, jobId: string): Promise<void> {
  try {
    const [row] = await ctx.db.select({ call: oneShotCalls, job: jobs, task: tasks }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).innerJoin(tasks, eq(tasks.id, oneShotCalls.taskId)).where(eq(oneShotCalls.jobId, jobId));
    if (!row || !ended(row.job)) return;
    const verdict = row.call.wantsVerdict && row.job.status === 'done' ? verdictOf(row.job.result) : null;
    if (verdict) await ctx.db.update(oneShotCalls).set({ verdict }).where(eq(oneShotCalls.id, row.call.id));
    await keepInHistory(ctx, row.task, { call: { ...row.call, verdict }, job: row.job });
    ctx.bus.publish(row.call.companyId, { type: 'org' });
    await batchEnded(ctx, row.call.batch, row.task);
  } catch (err) {
    ctx.log.error({ error: loggable(err), jobId }, 'A one-shot call could not be recorded as ended.');
  }
}

async function batchEnded(ctx: Ctx, batch: string, task: Task): Promise<void> {
  const calls = await batchOf(ctx, batch);
  if (!calls.length || calls.every(c => c.call.told) || calls.some(c => !ended(c.job))) return;
  if (!calls.some(c => c.call.judge || c.job.error === 'cancelled') && (await startJudge(ctx, calls))) return;
  const text = account(calls);
  const wake: Wake = { agentId: calls[0]!.call.callerAgentId, taskId: task.id, why: 'calls', text, cause: { callBatch: batch } };
  const outcome = await ctx.db.transaction(async tx => {
    const claimed = await tx.update(oneShotCalls).set({ told: true }).where(and(eq(oneShotCalls.batch, batch), eq(oneShotCalls.told, false))).returning({ id: oneShotCalls.id });
    if (!claimed.length) return 'already delivered';
    const [current] = await tx.select({ status: tasks.status }).from(tasks).where(eq(tasks.id, task.id)).for('no key update');
    if (!current || CLOSED.includes(current.status)) return 'task closed';
    await keepWakes(tx, task.companyId, [wake]);
    return 'wake saved';
  });
  if (outcome === 'already delivered') return;
  /* Keep the committed wake as a fallback until the caller accepts the answer. */
  if (waiting.get(batch)?.(text) === 'delivered') {
    if (outcome === 'wake saved') await wakeQueued(ctx.db, wake);
  } else if (outcome === 'wake saved') {
    await ctx.callEffects.wakeAll(ctx, [wake]);
  }
}

/* A call job can end before its batch is delivered, including across a server restart. */
export async function retryCallBatches(ctx: Ctx, { failOnDeliveryError = false }: { failOnDeliveryError?: boolean } = {}): Promise<void> {
  const peer = alias(oneShotCalls, 'batch_peer');
  const active = ctx.db.select({ id: peer.id }).from(peer).innerJoin(jobs, eq(jobs.id, peer.jobId))
    .where(and(eq(peer.batch, oneShotCalls.batch), inArray(jobs.status, ['queued', 'running'])));
  const batches = await ctx.db.selectDistinct({ batch: oneShotCalls.batch, task: tasks }).from(oneShotCalls)
    .innerJoin(tasks, eq(tasks.id, oneShotCalls.taskId)).where(and(eq(oneShotCalls.told, false), notExists(active)));
  let failure: { error: unknown } | undefined;
  for (const { batch, task } of batches) {
    try {
      await batchEnded(ctx, batch, task);
    } catch (err) {
      ctx.log.error({ error: loggable(err), batch }, 'A one-shot batch could not be delivered.');
      if (failOnDeliveryError) failure ??= { error: err };
    }
  }
  if (failure) throw failure.error;
}

/* How a batch goes, or every batch on a task, for the agent who started it or anyone on the task. */
export async function callsView(ctx: Ctx, job: ToolJob, input: { batch?: string; task?: number | string }): Promise<object> {
  const [named] = input.batch ? await ctx.db.select({ task: tasks }).from(oneShotCalls).innerJoin(tasks, eq(tasks.id, oneShotCalls.taskId)).where(and(eq(oneShotCalls.batch, input.batch), eq(oneShotCalls.companyId, job.companyId))).limit(1) : [];
  if (input.batch && (!named || !onTask(job, named.task))) throw refuse(404, 'task_unknown', `There is no batch ${input.batch} on a task you work on.`);
  const task = named?.task ?? (await taskFor(ctx, job, input.task, 'work'));
  const rows = await ctx.db
    .select({ call: oneShotCalls, job: jobs })
    .from(oneShotCalls)
    .innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId))
    .where(and(eq(oneShotCalls.taskId, task.id), ...(input.batch ? [eq(oneShotCalls.batch, input.batch)] : [])))
    .orderBy(asc(oneShotCalls.createdAt), asc(oneShotCalls.number));
  const shown = (c: { call: Call; job: Job }) => ({
    number: c.call.number, judge: c.call.judge, input: c.call.input, status: c.job.status, result: ended(c.job) ? answerOf(c.job) : null, verdict: c.call.verdict,
    error: c.job.error, startedAt: c.job.startedAt?.toISOString() ?? null, finishedAt: c.job.finishedAt?.toISOString() ?? null,
  });
  const batches = [...new Set(rows.map(r => r.call.batch))].map(batch => {
    const of = rows.filter(r => r.call.batch === batch);
    return { batch, task: task.number, brief: of[0]!.call.brief, judgeBrief: of[0]!.call.judgeBrief, calls: of.map(shown) };
  });
  return input.batch ? batches[0]! : { task: task.number, batches };
}

/* A call its node has not started yet: it ends here at once, and then its node is told to drop it, so a call that goes out
   meanwhile, and reads its end after it went, or comes before this word, is dropped either way (#2295). */
async function stopUnstarted(ctx: Ctx, job: Job): Promise<void> {
  const [stopped] = await ctx.db.update(jobs).set({ status: 'failed', error: 'cancelled', result: 'Stopped.', waitsForMachine: null, finishedAt: new Date() }).where(and(eq(jobs.id, job.id), eq(jobs.status, 'queued'))).returning({ id: jobs.id });
  /* One that started meanwhile is stopped as any running one is. */
  if (!stopped) {
    await ctx.callEffects.cancelJob(ctx, job.id);
    return;
  }
  const [sub] = await ctx.db.select().from(subscriptions).where(eq(subscriptions.id, job.subscriptionId));
  const node = sub ? identityOf(sub, job.nodeId, job.builtinMachine, ownBuiltin(ctx.config)) : null;
  if (node) ctx.hub.send(node, { type: 'job.cancel', jobId: job.id });
  await callEnded(ctx, job.id);
}

/* Stops every call of a batch that waits or runs. */
export async function stopCalls(ctx: Ctx, job: ToolJob, batch: string): Promise<string> {
  const rows = await ctx.db.select({ call: oneShotCalls, job: jobs }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).where(and(eq(oneShotCalls.batch, batch), eq(oneShotCalls.companyId, job.companyId)));
  if (!rows.length) throw refuse(404, 'task_unknown', `There is no batch ${batch}.`);
  const open = rows.filter(r => !ended(r.job));
  for (const r of open) await (r.job.status === 'running' ? ctx.callEffects.cancelJob(ctx, r.job.id) : stopUnstarted(ctx, r.job));
  return open.length ? `Stopping ${open.length} ${open.length === 1 ? 'call' : 'calls'} of batch ${batch}.` : `Every call of batch ${batch} has ended already.`;
}

/* The calls that wait or run now in each department and pipeline. */
export async function runningCalls(ctx: Pick<Ctx, 'db'>, companyId: string): Promise<{ departmentId: string | null; id: string; number: number; judge: boolean; task: number; by: string; pipelineId: string | null; stage: string | null; startedAt: string | null }[]> {
  const rows = await ctx.db
    .select({ call: oneShotCalls, startedAt: jobs.startedAt, task: tasks.number, pipelineId: tasks.pipelineId })
    .from(oneShotCalls)
    .innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId))
    .innerJoin(tasks, eq(tasks.id, oneShotCalls.taskId))
    .where(and(eq(oneShotCalls.companyId, companyId), inArray(jobs.status, ['queued', 'running'])))
    .orderBy(asc(oneShotCalls.createdAt), asc(oneShotCalls.number));
  return rows.map(r => ({ departmentId: r.call.departmentId, id: r.call.id, number: r.call.number, judge: r.call.judge, task: r.task, by: r.call.callerAgentId, pipelineId: r.pipelineId, stage: r.call.stage, startedAt: r.startedAt?.toISOString() ?? null }));
}
