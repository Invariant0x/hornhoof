import { canReaddress, mayAssignQuestions, readdress } from './request-recipient.js';
import { TASK_PRIORITIES } from '@hornhoof/protocol';
import { idOnly, only } from '../../db/selections.js';
import { turnCounts } from './turn-progress.js';
import { and, asc, desc, eq, inArray, isNotNull, isNull, notInArray, sql, type SQL } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { WaitOwnerBinding, WaitPlan } from '@hornhoof/protocol/waits';
import { z } from 'zod';
import { Text } from './long-text.js';
import type { Ctx } from '../../app.js';
import { accessOf, canReach } from '../../auth/access.js';
import { hideTaskSecret } from './hide-secret.js';
import { departmentsHad, runsDepartment } from '../../auth/departments.js';
import { viewerOf, type AgentViewer } from '../../auth/agent-view.js';
import { actorOf, requireCompanyScope, requirePerson, viaOrchestrator, type Person } from '../../auth/session.js';
import { decryptSecret } from '../../crypto/secrets.js';
import type { Db } from '../../db/client.js';
import { agentEvents, agents, departments, jobs, people, requests, tasks, taskWaits, turns } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { copyGaveUpCards } from '../copies/gave-up.js';
import { stuckMergeCards } from '../merge/stuck.js';
import { copySchemaFailures } from '../copies/schema-failures.js';
import { orchestratorOf } from '../conversation/turn-records.js';
import { deptName } from '../departments/templates.js';
import { repoScopeOf } from '../testruns/github-limit.js';
import { departmentNames, visibleDecisions, type Decisions } from './decisions.js';
import { resolveStuck } from './stuck.js';
import { answer, cancel, closeTask, createTask } from './engine.js';
import { comment } from './comments.js';
import { CLOSED, refuse, requestSubject, taskSpot, type Task, type Wake } from './state.js';
import { editTask } from '../tracker/edit.js';
import { mayPlan, placeOwner } from '../tracker/responsible.js';
import { forAnAgent } from '../tracker/responsible-requests.js';
import { setUrgent } from './urgency.js';
import { actsAsCeo, requireDecision } from '../../auth/decisions.js';
import { delegationOf, lockedFor } from '../conversation/decision-context.js';
import { decidedByView } from './decision-views.js';
import { commitUrl, picturesOf } from './file-views.js';
import { departmentOf } from '../tools/staff.js';
import { workTree } from './tree.js';
import { treeFacts } from './tree-facts.js';
import { departmentPipeline } from './pipeline-report.js';
import { actsOnTask, seesTask } from './visibility.js';
import { detailFor, factsFor, linesFor } from './sight.js';
import { acknowledgeCard, waitCards } from './wait-cards.js';
import { replanWait } from './wait-state.js';
import { maskWaits, placeOf, waitHistory, waitView, type WaitPlace } from './wait-views.js';
import { turnRows, type Turn } from './turns.js';
import { deadlineView } from './turn-deadline.js';
import { TURN_PAGE, TURN_PAGE_MAX, turnPage } from './turn-page.js';
import { openTurnOf } from './turn-department.js';
import { leaveIfOff, stopTurns, wakeAll } from './wake.js';
import { setPaused } from './pause.js';
import { requirePersonTreeRules } from './tree-rules.js';

const Priority = z.enum(TASK_PRIORITIES).nullable().optional();
const IdParams = z.object({ id: z.uuid() });
const NewTaskBody = z.object({
  urgent: z.boolean().optional(),
  priority: Priority,
  title: z.string().trim().min(1).max(120),
  brief: z.string().max(600).default(''),
  body: z.string().max(20000).default(''),
  department: z.uuid().optional(),
  product: z.uuid().optional(),
  /* Tasks of the turn, by number, that must be done first. */
  after: z.array(z.number().int().positive()).max(10).optional(),
  /* A promise of dates for an edge, where someone made one; without it the department's dates stand. */
  afterPlans: z.array(z.strictObject({ task: z.number().int().positive(), plan: WaitPlan })).max(10).optional(),
  independentPart: z.strictObject({ title: z.string().trim().min(1).max(120), brief: z.string().max(600), body: z.string().trim().min(1).max(20000), executor: z.uuid() }).optional(),
  independentNone: z.string().trim().min(1).max(2000).optional(),
  /* What the tracker keeps; a task under parent goes to the head of the parent's department and serves its goal. */
  parent: z.uuid().optional(),
  goal: z.uuid().optional(),
  responsible: z.uuid().optional(),
  why: z.string().trim().max(300).optional(),
  due: z.iso.datetime({ offset: true }).optional(),
  pipeline: z.uuid().nullable().optional(),
  stage: z.uuid().optional(),
});
/* What a person changes of a task beside its work, on the task as they saw it. */
const TaskPatch = z.strictObject({
  priority: Priority,
  version: z.number().int().min(0),
  revision: z.number().int().min(0),
  title: z.string().trim().min(1).max(120).optional(),
  brief: z.string().max(600).optional(),
  why: z.string().trim().max(300).optional(),
  goal: z.uuid().nullable().optional(),
  responsible: z.uuid().optional(),
  /* A department head who answers for the task in place of a person. */
  responsibleAgent: z.uuid().optional(),
  due: z.iso.datetime({ offset: true }).nullable().optional(),
  pipeline: z.uuid().nullable().optional(),
  stage: z.uuid().nullable().optional(),
});
const dateOf = (iso: string | null | undefined) => (iso === undefined ? undefined : iso === null ? null : new Date(iso));
/* A promise of dates named by the task's number: one for a task it does not come after is refused with the rest of the change. */
const afterPlansOf = (given: z.infer<typeof NewTaskBody>['afterPlans'], after: Task[]) =>
  given ? Object.fromEntries(given.map(({ task, plan }) => [after.find(t => t.number === task)?.id ?? String(task), plan])) : undefined;

const ReplanBody = z.strictObject({ expectedGeneration: z.number().int().positive(), ownerBinding: WaitOwnerBinding.optional(), plan: WaitPlan.optional(), reason: z.string().trim().min(1).max(600) });
const WaitsQuery = z.strictObject({ limit: z.coerce.number().int().min(1).max(100).default(50), before: z.string().max(100).optional() });
/* department: any of the company's, or none for the work given to the orchestrator itself, which only people with the
   whole company read; left out, every task the person reads. */
const ListQuery = z.object({ department: z.union([z.uuid(), z.literal('none')]).optional(), status: z.enum(['open', 'closed', 'all']).default('open'), responsible: z.uuid().optional() });
/* person: only the decisions this person owns, among those the viewer sees anyway. */
const DecisionsQuery = z.object({ person: z.uuid().optional() }).strict();
const PipelineQuery = z.object({ turn: z.coerce.number().int().positive().optional() });
const CurrentTurnQuery = z.object({ department: z.uuid().optional() });
/* A page of what went into a turn: the goals before the one numbered before, or its newest ones. */
const TurnPageQuery = z.object({ before: z.coerce.number().int().positive().optional(), limit: z.coerce.number().int().min(1).max(TURN_PAGE_MAX).default(TURN_PAGE) }).strict();
export const AnswerBody = z.union([
  z.object({ answer: Text.trim().min(1) }).strict(),
  z.object({ approve: z.boolean(), answer: Text.optional() }).strict(),
  z.object({ retry: z.literal(true) }).strict(),
  z.object({ pick: z.number().int().min(0).max(9), answer: Text.trim().optional() }).strict(),
]);

const requestAnswer = (r: Pick<typeof requests.$inferSelect, 'id' | 'status' | 'picked' | 'answer'>) =>
  ({ request: { id: r.id, status: r.status, picked: r.picked, answer: r.answer } });

/* A person's answer to an open request, given on their screen, by the orchestrator for them or by their assistant. */
export async function answerRequest(ctx: Ctx, me: Person, id: string, body: z.infer<typeof AnswerBody>) {
  const { db } = ctx;
  const [found] = await db.select().from(requests).where(and(eq(requests.id, id), eq(requests.companyId, me.companyId)));
  if (!found) throw refuse(404, 'request_unknown', 'There is no such request.');
  const [task] = await db.select().from(tasks).where(eq(tasks.id, found.taskId));
  if (!task) throw refuse(404, 'request_unknown', 'There is no such request.');
  if (forAnAgent(found)) {
    const jobId = me.decision?.jobId;
    const done = viaOrchestrator(me) && me.via && jobId
      ? await resolveStuck(ctx, { id: jobId, companyId: me.companyId, agentId: me.via }, id, body)
      : null;
    if (!done) throw refuse(409, 'task_invalid', 'An internal request is answered by its current head or orchestrator, not a person.');
    await wakeAll(ctx, done.wakes);
    return requestAnswer(done.request);
  }
  /* Keep the job and who acted. A head's department principal is checked again when the answer is saved. */
  const on = delegationOf(me);
  requireDecision(requestSubject(found, task), me, await accessOf(db, me), me.companyId);
  const own = me.via && !on ? me.via : undefined;
  const actor = own ? { personId: me.id } : actorOf(me);
  const done = await lockedFor(ctx, on, () => answer(ctx, actor, id, body, on, { ...(me.assistant ? { assistant: me.assistant.id } : {}), ...(own ? { orchestrator: own } : {}) }));
  await wakeAll(ctx, done.wakes);
  /* An agent switched off while it waited for this answer leaves the work now. */
  await leaveIfOff(ctx, done.request.agentId);
  return requestAnswer(done.request);
}

/* The requests among these the orchestrator was asked to put into words, in a turn that waits or runs now. */
async function explainingOf(db: Ctx['db'], companyId: string, ids: string[]): Promise<Set<string>> {
  if (!ids.length) return new Set();
  const asked = sql<string>`${agentEvents.data}->>'request'`;
  const rows = await db
    .select({ id: asked })
    .from(agentEvents)
    .innerJoin(jobs, eq(jobs.id, agentEvents.jobId))
    .where(and(eq(agentEvents.companyId, companyId), eq(agentEvents.kind, 'message'), inArray(jobs.status, ['queued', 'running']), inArray(asked, ids)));
  return new Set(rows.map(r => r.id));
}

async function agentNames(db: Ctx['db'], ids: string[]): Promise<Map<string, string>> {
  if (!ids.length) return new Map();
  return new Map((await db.select({ id: agents.id, name: agents.name }).from(agents).where(inArray(agents.id, ids))).map(a => [a.id, a.name]));
}

type Places = Awaited<ReturnType<typeof departmentNames>>;

/* The departments the cards are for and the requests' departments decide. */
function placesOf(cards: Decisions['proposals'], mine: Decisions['requests']): string[] {
  const ids = [...cards.map(c => c.proposal.departmentId), ...mine.map(r => r.decidedBy.departmentId)];
  return ids.filter((id): id is string => id !== null);
}

/* A decision this person may take on work they do not see: what is asked of them, the ways to answer and the pictures shown
   with it. This is the whole of it, written out field by field, so nothing of the task or the agent comes along: the right
   to answer is no right to read the work. */
function addressedView({ request: r, ownerPersonId, canAnswer, decidedBy }: Decisions['requests'][number], images: string[], places: Places) {
  return {
    id: r.id,
    kind: r.kind,
    text: r.text,
    options: r.options,
    commit: r.commit,
    approval: r.approvalChannel ? { channel: r.approvalChannel, kind: r.approvalKind, amount: r.approvalAmount } : null,
    images,
    at: r.createdAt.toISOString(),
    ownerPersonId,
    canAnswer,
    decidedBy: decidedByView(decidedBy, places),
  };
}

/* An orchestrator's pending card, answered with its own build or staff click. */
function proposalView({ proposal: p, ownerPersonId, canAnswer, decidedBy }: Decisions['proposals'][number], names: Map<string, string>, places: Places) {
  const place = p.departmentId ? places.get(p.departmentId) : undefined;
  return {
    id: p.id,
    kind: p.kind,
    agent: { id: p.agentId, name: names.get(p.agentId) ?? '' },
    department: place ? { id: place.id, name: deptName(place) } : null,
    brief: p.brief,
    items: Array.isArray(p.items) ? p.items : [],
    at: p.createdAt.toISOString(),
    ownerPersonId,
    canAnswer,
    decidedBy: decidedByView(decidedBy, places),
  };
}

function machineCards(me: Person, person: string | undefined, cards: Decisions['machines']) {
  return cards.filter(card => !person || person === me.id || person === card.owner?.id)
    .map(card => ({ ...card, since: card.since.toISOString(), back: card.back?.toISOString() ?? null }));
}

async function companyGitHubRepos(ctx: Ctx, companyId: string) {
  const rows = await ctx.db
    .select({ url: departments.repoUrl, tokenEnc: departments.repoTokenEnc })
    .from(departments)
    .where(and(eq(departments.companyId, companyId), isNotNull(departments.repoUrl)));
  const decrypt = (enc: string) => decryptSecret(enc, ctx.config.secret);
  return rows.flatMap(row => {
    const scoped = repoScopeOf(row, companyId, decrypt);
    return scoped ? [scoped] : [];
  });
}

async function githubLimitCards(me: Person, person: string | undefined, ctx: Ctx) {
  if (me.via || !me.isOwner || (person && person !== me.id) || !ctx.githubLimits.hasCards()) return [];
  return ctx.githubLimits.cards(await companyGitHubRepos(ctx, me.companyId));
}

function requestViews(mine: Decisions['requests'], lines: Awaited<ReturnType<typeof linesFor>>, commits: (string | null)[], pictures: Map<string, string[]>, names: Map<string, string>, explaining: Set<string>, places: Places) {
  return mine.map((r, i) => ({
    id: r.request.id,
    kind: r.request.kind,
    text: r.request.text,
    commit: r.request.commit,
    /* What the release of that commit brings that no check covers, as Hornhoof wrote it: shown next to Approve. */
    unchecked: r.request.unchecked,
    commitUrl: commits[i],
    images: pictures.get(r.request.id) ?? [],
    options: r.request.options,
    link: r.request.link,
    explained: r.request.explained,
    explaining: explaining.has(r.request.id),
    at: r.request.createdAt.toISOString(),
    agent: { id: r.request.agentId, name: names.get(r.request.agentId) ?? '' },
    task: { id: lines[i]!.id, number: lines[i]!.number, title: lines[i]!.title, department: lines[i]!.department },
    ownerPersonId: r.ownerPersonId,
    canAnswer: r.canAnswer,
    canReaddress: canReaddress(r.request),
    namedRecipient: r.request.recipientPersonId,
    decidedBy: decidedByView(r.decidedBy, places),
  }));
}

/* The task a turn's work hangs under, for someone who sees it. */
async function turnTask(db: Db, turn: Turn, viewer: AgentViewer): Promise<string | null> {
  if (viewer.full || !turn.taskId) return turn.taskId;
  const [task] = await db.select().from(tasks).where(eq(tasks.id, turn.taskId));
  return task && seesTask(viewer, task) ? task.id : null;
}

/* Whether the department keeps a repository, so its turn comes out as a release; one without has nothing to release, and its
   work stays outside releases. Only the yes or no, never the repository. */
async function releasesTurns(db: Db, departmentId: string | null): Promise<boolean> {
  if (!departmentId) return false;
  const [department] = await db.select(only(departments, 'repoUrl')).from(departments).where(eq(departments.id, departmentId));
  return !!department?.repoUrl;
}

/* Turns show to the whole company, each with the department it belongs to: the open one gets its release ready, a closed one
   is the release its tag made. The words they were laid out from only reach people with the full view. */
async function turnView(db: Db, turn: Turn | undefined, viewer: AgentViewer) {
  if (!turn) return null;
  return {
    id: turn.id,
    number: turn.number,
    title: turn.title || turn.goal,
    goal: turn.goal,
    status: turn.status,
    version: turn.version,
    commit: turn.commit,
    baseVersion: turn.baseVersion,
    departmentId: turn.departmentId,
    releases: await releasesTurns(db, turn.departmentId),
    messages: viewer.full ? turn.messages.map(({ by, text, at }) => ({ by, text, at })) : [],
    taskId: await turnTask(db, turn, viewer),
    startedAt: (turn.openedAt ?? turn.createdAt).toISOString(),
    openedAt: turn.openedAt?.toISOString() ?? null,
    closedAt: turn.closedAt?.toISOString() ?? null,
    tasks: await turnCounts(db, turn, viewer),
    deadline: await deadlineView(db, turn, viewer),
  };
}

/* Tasks, what waits for people, and turns, as each person may see them: every task of the company, changed by whoever acts
   on its work (sight.ts). */
export function taskRoutes(app: FastifyInstance, ctx: Ctx): void {
  const { db } = ctx;

  /* A task of the company this person sees: 404 for one that is not there, 403 for the work of another person's own
     assistant. */
  async function shown(me: Person, id: string): Promise<Task> {
    const [task] = await db.select().from(tasks).where(and(eq(tasks.id, id), eq(tasks.companyId, me.companyId)));
    if (!task) throw refuse(404, 'task_unknown', 'This task does not exist.');
    if (!seesTask(await viewerOf(db, me), task)) throw refuse(403, 'task_hidden', "This task is the work of another person's own assistant.");
    return task;
  }

  /* Whose tasks a list shows: the person's own, or with View as another person's of the company, which only the CEO and the
     CEO delegate look at. The decisions' person filter is no such key: it picks among the decisions the person sees. */
  async function lookAt(me: Person, person: string | undefined): Promise<void> {
    if (!person || person === me.id) return;
    if (!actsAsCeo(me)) throw refuse(403, 'view_as_ceo_only', "Only the CEO or the CEO delegate looks at another person's tasks.");
    const [known] = await db.select({ id: people.id }).from(people).where(and(eq(people.id, person), eq(people.companyId, me.companyId)));
    if (!known) throw refuse(404, 'person_unknown', 'This person does not exist.');
  }

  /* The same, for a person who changes it: the work of an agent they open, or one they gave. */
  async function changed(me: Person, id: string): Promise<Task> {
    const task = await shown(me, id);
    if (!actsOnTask(await viewerOf(db, me), task)) throw refuse(403, 'task_not_yours', 'This task is not work of an employee you open, nor one you gave.');
    return task;
  }

  /* The task as this person reads it, whether they may pause it and edit what the tracker keeps of it, and the version and
     the revision an edit names. */
  const detail = async (me: Person, task: Task) => {
    const viewer = await viewerOf(db, me);
    const manages = await runsDepartment(db, me, task.departmentId);
    return { ...(await detailFor(ctx, viewer, task)), mayPause: manages, mayAssignQuestions: mayAssignQuestions(me, manages), mayHideSecret: !me.via && !me.assistant && manages, mayEdit: actsOnTask(viewer, task), version: task.version, revision: task.trackerRevision };
  };

  /* The departments whose tasks this person reads, for the Tasks screen to choose from: every one of the company. mine: one
     of the person's own, whose work and list for later turns they change. */
  app.get('/api/task-departments', async req => {
    const me = await requirePerson(req, db);
    const all = await db.select().from(departments).where(and(eq(departments.companyId, me.companyId), isNull(departments.parentId))).orderBy(asc(departments.position), asc(departments.createdAt));
    const mine = new Set((await departmentsHad(db, me)).map(d => d.id));
    /* Who answers for each, as the tracker names them: the person who decides for its work. mayPlan: whether this person
       gives work and sets goals and pipelines there, as the routes decide it. */
    const owners = await Promise.all(all.map(d => placeOwner(ctx, me.companyId, { departmentId: d.id, parentId: null })));
    const named = owners.length ? await db.select({ id: people.id, name: people.name }).from(people).where(inArray(people.id, [...new Set(owners)])) : [];
    const may = await mayPlan(ctx, me);
    const plans = await Promise.all(all.map(d => may(d.id)));
    return {
      whole: (await accessOf(db, me)).whole,
      mayPlanCompany: actsAsCeo(me),
      departments: all.map((d, i) => ({ id: d.id, name: d.name, templateKey: d.templateKey, mine: mine.has(d.id), mayPlan: plans[i]!, responsible: named.find(p => p.id === owners[i]) ?? null })),
    };
  });

  /* One department's tasks, or every department's, as this person sees them: any department's. The work given to the
     orchestrator itself is his, whom only people with the whole company open. */
  app.get('/api/tasks', async req => {
    const me = await requirePerson(req, db);
    const q = ListQuery.parse(req.query);
    await lookAt(me, q.responsible);
    const whole = (await accessOf(db, me)).whole;
    if (q.department === 'none' && !whole) throw refuse(403, 'not_your_department', 'Only people with the whole company read the work given to the orchestrator itself.');
    if (q.department && q.department !== 'none' && !(await departmentOf(db, me.companyId, q.department))) throw refuse(404, 'department_unknown', 'This department does not exist.');
    const viewer = await viewerOf(db, me);
    const place = q.department === undefined ? (whole ? undefined : isNotNull(tasks.departmentId)) : q.department === 'none' ? isNull(tasks.departmentId) : eq(tasks.departmentId, q.department);
    const page = (state: SQL) =>
      db
        .select()
        .from(tasks)
        .where(and(eq(tasks.companyId, me.companyId), state, place, q.responsible ? eq(tasks.responsiblePersonId, q.responsible) : undefined))
        .orderBy(desc(tasks.number))
        .limit(500);
    /* All of them: every open one stays even under many closed ones, the newest closed ones come with them. */
    const open = q.status === 'closed' ? [] : await page(notInArray(tasks.status, [...CLOSED]));
    const closed = q.status === 'open' ? [] : await page(inArray(tasks.status, [...CLOSED]));
    const rows = [...open, ...closed].sort((a, b) => b.number - a.number);
    return { tasks: await linesFor(ctx, viewer, rows.filter(t => seesTask(viewer, t))) };
  });

  app.get('/api/tasks/:id', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    return { task: await detail(me, await shown(me, id)) };
  });

  /* Without a department the task goes to the orchestrator; with one, to its head. */
  app.post('/api/tasks', async (req, reply) => {
    const me = await requirePerson(req, db);
    const body = NewTaskBody.parse(req.body);
    const parent = body.parent ? await shown(me, body.parent) : null;
    if (parent && body.department && body.department !== parent.departmentId) throw refuse(400, 'task_invalid', 'Work under a task stays in the department of the task above it.');
    if (parent) Object.assign(body, { department: parent.departmentId ?? undefined, product: parent.productId ?? undefined });
    let assignee: { id: string } | null;
    if (!body.department) {
      requireCompanyScope(me);
      assignee = await orchestratorOf(ctx, me.companyId);
      if (!assignee) throw refuse(409, 'no_head', 'This company has no orchestrator.');
    } else {
      const [dept] = await db.select().from(departments).where(and(eq(departments.id, body.department), eq(departments.companyId, me.companyId)));
      if (!dept || dept.parentId) throw refuse(404, 'department_unknown', 'This department does not exist.');
      if (!canReach(await accessOf(db, me), { departmentId: dept.id })) throw refuse(403, 'not_your_department', "Only the CEO, the CEO delegate and the people of this department give it work. Ask one of them, or the orchestrator.");
      if (body.product) {
        const [product] = await db.select(idOnly(departments)).from(departments).where(and(eq(departments.id, body.product), eq(departments.parentId, dept.id)));
        if (!product) throw refuse(404, 'department_unknown', 'This product does not exist.');
      }
      [assignee] = await db.select(idOnly(agents)).from(agents).where(and(eq(agents.departmentId, dept.id), eq(agents.kind, 'head'), isNull(agents.removedAt))).orderBy(asc(agents.createdAt));
      if (!assignee) throw refuse(409, 'no_head', 'This department has no head yet. Hire one first.');
    }
    /* A task the person does not see is no task to come after, as for anything else they name. */
    const viewer = await viewerOf(db, me);
    const after = body.after?.length ? (await db.select().from(tasks).where(and(eq(tasks.companyId, me.companyId), inArray(tasks.number, body.after)))).filter(t => seesTask(viewer, t)) : [];
    const missing = (body.after ?? []).find(n => !after.some(t => t.number === n));
    if (missing !== undefined) throw refuse(400, 'task_invalid', `There is no task #${missing} to come after.`);
    await requirePersonTreeRules(ctx, parent);
    const moved = await createTask(ctx, actorOf(me), {
      useSlots: true, title: body.title, brief: body.brief, body: body.body, departmentId: body.department ?? null, productId: body.product ?? null, assigneeAgentId: assignee.id, urgent: parent ? undefined : body.urgent,
      parentId: parent?.id ?? null, after: (body.after ?? []).map(n => after.find(t => t.number === n)!.id), afterPlans: afterPlansOf(body.afterPlans, after), independentPart: body.independentPart, independentNone: body.independentNone,
      goalId: body.goal, responsiblePersonId: body.responsible, askedByPersonId: me.id, why: body.why, priority: body.priority, dueAt: dateOf(body.due), pipelineId: body.pipeline, pipelineStageId: body.stage,
    });
    await wakeAll(ctx, moved.wakes);
    return reply.code(201).send({ task: await detail(me, moved.task) });
  });

  /* Texts for people and what the tracker keeps, by whoever acts on the task's work. */
  app.patch('/api/tasks/:id', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const body = TaskPatch.parse(req.body);
    const task = await changed(me, id);
    const wakes: Wake[] = [];
    const row = await editTask(ctx, actorOf(me), task, {
      title: body.title, brief: body.brief, why: body.why, priority: body.priority, goalId: body.goal, responsiblePersonId: body.responsible, responsibleAgentId: body.responsibleAgent, dueAt: dateOf(body.due), pipelineId: body.pipeline, pipelineStageId: body.stage,
    }, { version: body.version, revision: body.revision }, wakes);
    await wakeAll(ctx, wakes);
    return { task: await detail(me, row) };
  });

  /* A page of a list of waits: how much of it, and from where. */
  function waitsPage(req: { query: unknown }): { limit: number; before: WaitPlace | null } {
    const { limit, before } = WaitsQuery.parse(req.query);
    const place = before === undefined ? null : placeOf(before);
    if (before !== undefined && !place) throw refuse(400, 'task_invalid', 'This names no place in the list.');
    return { limit, before: place };
  }

  /* The whole record of the waits on a task, a page at a time. */
  app.get('/api/tasks/:id/waits', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const place = waitsPage(req);
    const task = await shown(me, id);
    const viewer = await viewerOf(db, me);
    const page = await waitHistory(db, task, t => seesTask(viewer, t), place);
    return { ...page, waits: maskWaits(viewer, page.waits) };
  });

  /* Someone who answers for a wait gives it a new owner or new dates, or a wait no one planned its first ones. */
  app.post('/api/waits/:id/replan', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const body = ReplanBody.parse(req.body);
    const [seen] = await db.select(only(taskWaits, 'taskId')).from(taskWaits).where(and(eq(taskWaits.id, id), eq(taskWaits.companyId, me.companyId)));
    if (!seen) throw refuse(404, 'task_unknown', 'There is no such wait.');
    const task = await changed(me, seen.taskId);
    const viewer = await viewerOf(db, me);
    const wait = await db.transaction(tx => replanWait(tx, { waitId: id, ...body, actor: actorOf(me) }));
    ctx.bus.publish(me.companyId, { type: 'task', id: task.id, spot: taskSpot(task) });
    return { wait: maskWaits(viewer, [waitView(wait)])[0] };
  });

  /* The cards kept for this person about waits past their dates. */
  app.get('/api/wait-cards', async req => {
    const me = await requirePerson(req, db);
    return waitCards(ctx, await viewerOf(db, me), waitsPage(req));
  });

  /* This person saw their card. It decides nothing. */
  app.post('/api/wait-cards/:id/ack', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    if (!(await acknowledgeCard(ctx, me.id, id))) throw refuse(404, 'task_unknown', 'This card is not yours or does not exist.');
    ctx.bus.publish(me.companyId, { type: 'requests', spot: { departmentId: null, parentId: null } });
    return { ok: true };
  });

  app.post('/api/tasks/:id/hide-secret', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { value } = z.object({ value: z.string().min(1).max(65536) }).strict().parse(req.body);
    const task = await shown(me, id);
    return { task: await detail(me, await hideTaskSecret(ctx, me, task, value)) };
  });

  app.post('/api/tasks/:id/comments', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { text } = z.object({ text: Text.trim().min(1) }).parse(req.body);
    const moved = await comment(ctx, actorOf(me), (await changed(me, id)).id, text);
    await wakeAll(ctx, moved.wakes);
    return reply.code(201).send({ task: await detail(me, moved.task) });
  });

  /* Only the CEO or the CEO delegate says so, as the engine checks. */
  app.put('/api/tasks/:id/urgent', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { urgent } = z.object({ urgent: z.boolean() }).strict().parse(req.body);
    const moved = await setUrgent(ctx, actorOf(me), (await changed(me, id)).id, urgent);
    return { task: await detail(me, moved.task) };
  });

  /* The CEO or the CEO delegate stops work that should wake nobody, and resumes it; the engine checks who may. */
  app.put('/api/tasks/:id/question-recipient', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const change = z.strictObject({ request: z.uuid(), expected: z.uuid().nullable(), to: z.uuid() }).parse(req.body);
    await readdress(ctx, me, await changed(me, id), change);
    return { ok: true };
  });

  app.put('/api/tasks/:id/paused', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { paused, reason } = z.object({ paused: z.boolean(), reason: z.string().max(1000).default('') }).strict().parse(req.body);
    const moved = await setPaused(ctx, actorOf(me), (await changed(me, id)).id, paused, reason);
    if (paused) await stopTurns(ctx, moved.tree);
    await wakeAll(ctx, moved.wakes);
    return { task: await detail(me, moved.task) };
  });

  app.post('/api/tasks/:id/cancel', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { why } = z.object({ why: z.string().max(1000).default('') }).parse(req.body ?? {});
    const moved = await cancel(ctx, actorOf(me), (await changed(me, id)).id, why);
    await stopTurns(ctx, moved.closed);
    await wakeAll(ctx, moved.wakes);
    return { task: await detail(me, moved.task) };
  });

  /* The orchestrator closes a task past its route, in any state; the engine checks that it is the orchestrator. */
  app.post('/api/tasks/:id/close', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { status, why } = z.object({ status: z.enum(['done', 'cancelled']), why: z.string().trim().min(1).max(1000) }).strict().parse(req.body ?? {});
    if (!viaOrchestrator(me)) throw new ApiError(403, 'forbidden', 'Only the orchestrator closes a task past its route. Cancel it instead.', 'orchestrator_only');
    const moved = await closeTask(ctx, actorOf(me), (await changed(me, id)).id, { status, why });
    await stopTurns(ctx, moved.closed, me.via);
    await wakeAll(ctx, moved.wakes);
    return { task: await detail(me, moved.task) };
  });

  app.get('/api/requests', async req => {
    const me = await requirePerson(req, db);
    const { person } = DecisionsQuery.parse(req.query);
    const viewer = await viewerOf(db, me);
    /* Counts come from everything the person sees; the filter only picks what the lists show. */
    const decisions = await visibleDecisions(ctx, me);
    const picked = (owner: string) => !person || owner === person;
    const shown = decisions.requests.filter(r => picked(r.ownerPersonId));
    const mine = shown.filter(r => r.known);
    const lines = await linesFor(ctx, viewer, mine.map(r => r.task));
    const cards = decisions.proposals.filter(p => picked(p.ownerPersonId));
    const names = await agentNames(db, [...mine.map(r => r.request.agentId), ...cards.map(c => c.proposal.agentId)]);
    const places = await departmentNames(ctx, placesOf(cards, shown));
    const pictures = await picturesOf(db, shown.map(r => r.request));
    const commits = await Promise.all(mine.map(r => commitUrl(db, r.task, r.request.commit)));
    const explaining = await explainingOf(db, me.companyId, mine.filter(r => !r.request.explained).map(r => r.request.id));
    return {
      requests: requestViews(mine, lines, commits, pictures, names, explaining, places),
      addressed: shown.filter(r => !r.known).map(r => addressedView(r, pictures.get(r.request.id) ?? [], places)),
      proposals: cards.map(c => proposalView(c, names, places)),
      /* A page loaded before machines had access of their own reads the old key, which held one request or none. */
      computerAccess: null,
      machineAccess: [],
      merges: decisions.merges.filter(merge => picked(merge.ownerPersonId)).map(({ id, label, after, open, ownerPersonId }) => ({ id, label, after, open, ownerPersonId })),
      machinesAway: machineCards(me, person, decisions.machines),
      copySchemaFailures: await copySchemaFailures(ctx, me, person),
      copyGaveUp: await copyGaveUpCards(ctx, me, person),
      mergesStuck: await stuckMergeCards(ctx, me, person),
      machinesLow: decisions.low.filter(card => !person || person === me.id || person === card.owner?.id),
      githubLimits: await githubLimitCards(me, person, ctx),
      counts: decisions.counts,
    };
  });

  app.post('/api/requests/:id', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    return answerRequest(ctx, me, id, AnswerBody.parse(req.body));
  });

  /* The orchestrator puts what an employee asks into plain words for the people who answer it. */
  app.post('/api/requests/:id/explained', async req => {
    const me = await requirePerson(req, db);
    if (!viaOrchestrator(me)) throw new ApiError(403, 'forbidden', 'Only the orchestrator puts a request into words for people. Answer it instead.', 'orchestrator_only');
    const { id } = IdParams.parse(req.params);
    const { text } = z.object({ text: z.string().trim().min(1).max(3000) }).parse(req.body);
    const [row] = await db
      .update(requests)
      .set({ explained: text })
      .where(and(eq(requests.id, id), eq(requests.companyId, me.companyId), eq(requests.status, 'open')))
      .returning();
    if (!row) throw refuse(404, 'request_unknown', 'There is no such open request.');
    const [task] = await db.select().from(tasks).where(eq(tasks.id, row.taskId));
    ctx.bus.publish(me.companyId, { type: 'requests', spot: taskSpot(task!) });
    return { request: { id: row.id, explained: row.explained } };
  });

  app.get('/api/turns', async req => {
    const me = await requirePerson(req, db);
    const viewer = await viewerOf(db, me);
    return { turns: await Promise.all((await turnRows(ctx, me.companyId)).map(t => turnView(db, t, viewer))) };
  });

  /* What went into a turn, a page at a time: its goals, the newest first, with the tasks under them (turn-page.ts). */
  app.get('/api/turns/:id/tasks', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const at = TurnPageQuery.parse(req.query);
    const [turn] = await db.select().from(turns).where(and(eq(turns.id, id), eq(turns.companyId, me.companyId)));
    if (!turn) throw refuse(404, 'turn_unknown', 'There is no such turn.');
    const viewer = await viewerOf(db, me);
    const page = await turnPage(db, turn, viewer, at);
    return { tasks: await linesFor(ctx, viewer, page.rows), next: page.next, total: page.total };
  });

  /* The running turn of a department, a product or a sub-department naming the department it is in; with none named, the
     earliest of the departments' running turns. */
  app.get('/api/turns/current', async req => {
    const me = await requirePerson(req, db);
    const { department } = CurrentTurnQuery.parse(req.query);
    const turn = department
      ? await openTurnOf(db, me.companyId, department)
      : (await db.select().from(turns).where(and(eq(turns.companyId, me.companyId), eq(turns.status, 'open'))).orderBy(asc(turns.openedAt), asc(turns.number)).limit(1))[0];
    return { turn: await turnView(db, turn ?? undefined, await viewerOf(db, me)) };
  });

  app.get('/api/departments/:id/tree', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const dept = await departmentOf(db, me.companyId, id);
    if (!dept) throw refuse(404, 'department_unknown', 'This department does not exist.');
    const viewer = await viewerOf(db, me);
    const facts = await treeFacts(db, me.companyId, dept.id, t => seesTask(viewer, t));
    return { tree: workTree(factsFor(viewer, facts, dept.id), new Date()) };
  });

  /* The numbers add up all of a department, its agents' work whoever's plan they are on, and belong to its screen, which
     everyone of the company reads. */
  app.get('/api/departments/:id/pipeline', async req => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const { turn } = PipelineQuery.parse(req.query);
    const dept = await departmentOf(db, me.companyId, id);
    if (!dept || dept.parentId) throw refuse(404, 'department_unknown', 'This department does not exist.');
    return { report: await departmentPipeline(db, me.companyId, dept.id, turn, ctx.files) };
  });
}
