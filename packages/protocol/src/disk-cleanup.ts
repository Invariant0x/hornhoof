import { z } from 'zod';
import { DiskMeasure, DiskScope } from './disk-admission.js';

/* The areas of a node's own folder a cleaning takes from (#2393): its caches of dependencies and test environments, the
   mirrors its calls clone from, what test runs of older nodes left, and the recordings of its terminals. The folders the
   agents write in are not among them (#2415): those of agents the node serves no more come at the owner's word alone,
   under AGENT_FOLDERS (#2489). */
export const DISK_CLEANUP_AREAS = ['cache', 'mirrors', 'tests', 'recordings'] as const;
export const DiskCleanupArea = z.enum(DISK_CLEANUP_AREAS);
export type DiskCleanupArea = z.infer<typeof DiskCleanupArea>;
/* The folders of agents a node serves no more, removed or moved to another plan (#2489): a plan names them only when the word
   that asks for it says which agents the node serves now, and a cleaning takes them only when its word says so again. They
   are no area of the words' list, so a node that does not know them still reads the word. */
export const AGENT_FOLDERS = 'agents';
/* The most agents a word names as served by one node. */
export const CLEANUP_AGENTS_MAX = 2_000;

/* The kinds of what a cleaning may take, and why an object stays, as the node's cleaning names them (#2373). */
export const CLEANUP_KINDS = ['cache', 'temporaryCopy', 'log', 'artifact', 'backup', 'database'] as const;
export const CLEANUP_SKIP_REASONS = [
  'database',
  'restore_point',
  'protected_recovery_point',
  'only_copy',
  'live_consumer',
  'referenced',
  'uncommitted',
  'unpushed',
  'active_job',
  'in_use',
  'other_area',
  'other_disk',
  'no_right',
  'unreadable',
  'not_due',
  'too_few_copies',
  'links_outside_scope',
  'changed',
  'gone',
] as const;

/* The most objects a plan or a result names in each of its lists: the biggest first; its sums count every one. */
export const CLEANUP_LIST_MAX = 500;

const Bytes = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
/* An object by its area and its path in it. */
const ObjectId = z.string().min(1).max(600);
/* What stays, and why; path: where in an agent's folder the work on no remote is, a clone or '.' for the folder (#2489). */
const Skip = z.object({ id: ObjectId, reason: z.enum(CLEANUP_SKIP_REASONS), bytes: Bytes.optional(), path: z.string().min(1).max(300).optional() });
/* An agent by the name of its folder on the node, as its workspace key is. */
const AgentKey = z.string().regex(/^[A-Za-z0-9-]{1,64}$/);

/* What a cleaning would take now and the bytes that would come back, and what stays and why. */
export const CleanupPlanWire = z.object({
  at: z.iso.datetime(),
  expectedBytes: Bytes,
  take: z.array(z.object({ id: ObjectId, area: z.union([DiskCleanupArea, z.literal(AGENT_FOLDERS)]), kind: z.enum(CLEANUP_KINDS), owner: z.string().min(1).max(160), bytes: Bytes })).max(CLEANUP_LIST_MAX),
  skips: z.array(Skip).max(CLEANUP_LIST_MAX),
});
export type CleanupPlanWire = z.infer<typeof CleanupPlanWire>;

/* What a cleaning did: what went and the bytes that came back, what stayed and why, and the disk measured before and after. */
export const CleanupResultWire = z.object({
  state: z.enum(['complete', 'partial', 'interrupted']),
  scope: DiskScope,
  expectedBytes: Bytes,
  actualBytes: Bytes,
  released: z.array(z.object({ id: ObjectId, kind: z.enum(CLEANUP_KINDS).optional(), bytes: Bytes })).max(CLEANUP_LIST_MAX),
  skips: z.array(Skip).max(CLEANUP_LIST_MAX),
  before: DiskMeasure,
  after: DiskMeasure,
});
export type CleanupResultWire = z.infer<typeof CleanupResultWire>;

/* Why a node did not carry out a cleaning: the plan named is not its last one, it cleans already, or another failure. */
const CleanupError = z.string().min(1).max(300);

/* Hornhoof asks a node for a plan of what may go, and to carry out the plan it made at planAt in the areas the person who asks
   may clean. agents: the agents the node serves now, as Hornhoof has them, so a plan names the folders of the others (#2489).
   At the cleaning, agents says them again, as they are then, with the folders the owner chose to take though they hold work
   on no remote, by their ids in the plan; without it no agent's folder goes. */
export const DiskCleanupPlanAsk = z.object({ type: z.literal('disk.cleanup.plan'), requestId: z.uuid(), agents: z.array(AgentKey).max(CLEANUP_AGENTS_MAX).optional() });
export const AgentFoldersRun = z.object({ live: z.array(AgentKey).max(CLEANUP_AGENTS_MAX), unsaved: z.array(ObjectId).max(CLEANUP_LIST_MAX) });
export type AgentFoldersRun = z.infer<typeof AgentFoldersRun>;
export const DiskCleanupRunAsk = z.object({
  type: z.literal('disk.cleanup.run'),
  requestId: z.uuid(),
  planAt: z.iso.datetime(),
  areas: z.array(DiskCleanupArea).max(DISK_CLEANUP_AREAS.length),
  agents: AgentFoldersRun.optional(),
});

/* The node's answers, by the request's id: the plan or the result, or why there is none. */
export const DiskCleanupPlanned = z.object({ type: z.literal('disk.cleanup.planned'), requestId: z.uuid(), plan: CleanupPlanWire.optional(), error: CleanupError.optional() });
export const DiskCleanupDone = z.object({ type: z.literal('disk.cleanup.done'), requestId: z.uuid(), result: CleanupResultWire.optional(), error: CleanupError.optional() });
