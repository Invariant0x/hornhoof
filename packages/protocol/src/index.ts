import { DiskBudgetBytes, HOST_RESERVE_MIN_BYTES } from './disk-admission.js';
import { AuthorCheckDone, AuthorCheckRun } from './author-check.js';
export { AuthorCheckDone, AuthorCheckRun, AuthorCheckPin, docsOnly } from './author-check.js';
export * from './department-mode.js';
export * from './locales.js';
export * from './tool-privacy.js';
export * from './external-operations.js';
export * from './request-materials.js';
export * from './questions.js';
export { OUTSIDE_MATERIAL } from './model-instructions.js';
export { APPROVAL_CHANNELS, APPROVAL_MODES, ApprovalAmount, ApprovalChannel, ApprovalRule, approvalNeeded, defaultRule, kindKey, GOING_OUT_CHANNELS, ruleOf, type ApprovalMode, type ApprovalWork, type StoredApprovalRule } from './approval-policy.js';
export { NOTIFICATION_NAMES, NotificationSchema, NotificationSourceSchema, type Notification, type NotificationSource } from './notifications.js';
export { MachineDrain, NodeWait } from './machine-drain.js';
export { DISK_CLEANED_MAX, DISK_COPIES_MAX, DISK_IGNORED_MAX, DISK_KEPT_MAX, DISK_PARTS, DiskPart, DiskReport, MachineReplicas, NODE_DISK_PARTS } from './disk-report.js';
export { CHECK_DISK_RESERVE_BYTES, DISK_BUDGETS, DISK_BUDGET_DEFAULT_BYTES, DISK_BUDGET_MIN_BYTES, DISK_MEASURE_SOURCES, DISK_MEASURE_VALID_MS, DISK_SCOPES, DiskBudgetBytes, DiskMeasure, DiskScope, HOST_RESERVE_MIN_BYTES, HOST_RESERVE_SHARE, MachineDisk, admissionWords, admitWrite, budgetCeiling, budgetToResume, currentMeasure, hostReserve, measured, physicalUse, unavailable, type Admission, type AdmitInput, type AdmitReason, type DiskObject, type DiskWeight, type PhysicalUse } from './disk-admission.js';
export { inLane } from './lane.js';
export * from './pipeline-report.js';
export * from './test-terminals.js';
export { COMMIT_SHA, CommitSha, ownBranch } from './test-commit.js';
export { mutationResultMatches, MutationResult, mutationSelectionMatches, CandidateMutation, MutationDelta, MutationFunction, MutationSelection, runtimeVersionMatches, requiredTestRuntimes, runsInClass, runtimeClass, supportsTestProfile, EnvironmentProblem, FileNote, FileOutcome, KEPT_BYTES, KeptFiles, PREPARATION_UNIT, UnitFingerprint, UnitFingerprints, TestsDescribed, EnvironmentDescription, EnvironmentSnapshot, InputDigest, ProductCommitSha, RuntimeCapability, RuntimePlatform, TestExecution, TestUnit, TestEnvironmentReceipt, TEST_DESCRIPTION_BYTES, validateEnvironmentDescription, Command, EnvironmentDigest, RepositoryPath, RepositoryScope, TestArtifact, TestEnvironmentV1, TestMutation, TestPrepare, TestReset, TestService, TestSplit, TestSuite, TEST_ENVIRONMENT_BYTES, hashTestEnvironment, parseTestEnvironment } from './test-environment.js';
import { z } from 'zod';
import { NodeExit, NodeLog } from './node-exit.js';
import { CommitSha } from './test-commit.js';
import { FileOutcome, KeptFiles, RepositoryScope, RuntimeCapability, ProductCommitSha, TestExecution, TestEnvironmentReceipt, TestsDescribed } from './test-environment.js';
import { HarnessSynced } from './harness.js';
import { DiskReport } from './disk-report.js';
import { DiskTemp, IoPressure } from './disk-pressure.js';
export * from './disk-pressure.js';
export { HarnessClaim, HarnessDone, HarnessFailed, HarnessSynced, HarnessUnit } from './harness.js';
export * from './phones.js';
import { PhoneProbe, PhoneList, PhoneBaseline, PhoneOpen, PhoneAction, PhoneRenew, PhoneRevoke, PhoneReply, PhoneFrame } from './phones.js';
import { CheckAcquire, CheckRelease, CheckQueueReply, CheckSweep, CheckSwept } from './check-queue.js';
import { API_PROTOCOLS, PROVIDER_IDS, type ProviderId } from './providers.js';
import { SIGNIN_STEPS } from './signin.js';
export { CHECK_LEASE_MS, checkCapacity, fitsCheck, freeCores, machineTurnCeiling, CheckSlotQueue, CheckQueueRequest, CheckQueueReply, CheckSweep, CheckSwept, type CheckOptions } from './check-queue.js';
export { TEST_WORKER_BYTES, vitestMemoryWorkers } from './test-workers.js';

export { NODE_LOG_BYTES, NODE_LOG_LINES, NodeExit, NodeLog, NodeStopReason } from './node-exit.js';

/* Messages between the Hornhoof server and its nodes, one JSON object per WebSocket frame. */

export { PROVIDER_IDS, type ProviderId };

export const TASK_PRIORITIES = ['urgent', 'high', 'normal', 'low'] as const;
export type TaskPriority = (typeof TASK_PRIORITIES)[number];
export { API_PROTOCOLS, API_PROVIDERS, apiEndpoint, isApiProvider, type ApiEndpoint, type ApiProtocol, type ApiProvider } from './providers.js';

export const JOB_ERRORS = ['timeout', 'agent_failed', 'not_logged_in', 'cancelled'] as const;
export type JobError = (typeof JOB_ERRORS)[number];

/* Why a turn's program failed, in one list for every program: the model is busy, too many requests now, the plan's
   window is used up, the sign-in no longer works, the program waits for a first setup only the plan's owner may pass,
   such as accepting its terms, it did not get Hornhoof's tools, the service could not be reached, the answer broke off,
   the provider will not do this work, the context or output is too big, the program itself is gone, or anything else. */
export const FAILURE_KINDS = ['overloaded', 'model_access_denied', 'rate_limited', 'usage_limit', 'auth', 'setup', 'tools', 'network', 'cut', 'refused', 'too_big', 'crash', 'unknown'] as const;
export type FailureKind = (typeof FAILURE_KINDS)[number];
/* A failed turn's kind, the program's own words for it, cut to size, and whether the program called it worth trying again.
   A usage limit may come with the window it is about and when the provider says it starts over, as the node read them
   from the provider's own answer; a node from before says neither (#2149). */
export const Failure = z.object({
  kind: z.enum(FAILURE_KINDS),
  text: z.string().max(2000),
  retryable: z.boolean(),
  window: z.string().min(1).max(40).optional(),
  resetsAt: z.string().max(40).optional(),
});
export type Failure = z.infer<typeof Failure>;

/* What a turn's program does now, from its own hooks and log, never from its screen: it thinks, runs a tool, asks a person
   a question or for leave, tries the model again after an error as its log says, waits for what to type with nothing
   typed, or is gone, its session over. */
export const PROGRAM_STATES = ['thinking', 'tool', 'asking', 'retrying', 'idle', 'gone'] as const;
export type ProgramState = (typeof PROGRAM_STATES)[number];
/* The most of a gone program's last screen a node tells: its last 40 lines, cut to this many characters. */
export const PROGRAM_SCREEN_MAX = 4000;

/* How long after a turn ends the program may still start its own turn with words it kept. */
export const UNHEARD_MS = 15_000;

/* A program's own words to itself, like the news of its background work: no person's, and nothing of anyone's goes lost. */
export const isProgramOwnPrompt = (text: string): boolean => /^\s*<(?:task-notification|system-reminder)\b/.test(text);

/* Why a part of a run ended other than with its command passing: it failed, ran out of time, was stopped, the branch
   could not be cloned, the task's files could not be fetched, or Hornhoof refused its command before it started, which is
   a hint to the one who asked and no result. */
export const TEST_ERRORS = ['failed', 'timeout', 'silent', 'upper_limit', 'cancelled', 'clone_failed', 'files_failed', 'refused'] as const;
export type TestError = (typeof TEST_ERRORS)[number];
/* The most parts a run splits into, and the most of each part's log a node sends: its start and its end. */
export const MAX_TEST_PARTS = 10;
export const TEST_LOG_BYTES = 1024 * 1024;
/* What the company's machines run for its agents: a branch's test suite, or any other work, on a branch or in an empty
   folder. */
export const RUN_KINDS = ['tests', 'work'] as const;
export type RunKind = (typeof RUN_KINDS)[number];
/* What a machine of the company is. A computer runs parts of runs in a shell; a phone or a browser will take work of its
   own kind once a node for it exists. */
export const MACHINE_KINDS = ['computer', 'phone', 'browser'] as const;
/* The most task files a part of work takes in, and the most files one part puts on the task. */
export const MAX_RUN_FILES = 20;
/* The biggest file a part puts on the task, as big as any task file may be. */
export const RUN_FILE_BYTES = 50 * 1024 * 1024;
/* A file's plain name, never a folder or a way out of one. */
export const RunFile = z
  .string()
  .min(1)
  .max(200)
  .refine(n => !/[\/\\\u0000-\u001f\u007f]/.test(n) && n !== '.' && n !== '..', 'Not a plain file name.');

/* The last bytes of a job's output kept for people to read when something fails. */
export const TAIL_BYTES = 4096;

/* The end of a text in at most this many UTF-8 bytes, as a job's tail is kept on the node and in Hornhoof. */
export function lastBytes(text: string, bytes = TAIL_BYTES): string {
  const buf = new TextEncoder().encode(text);
  return buf.length <= bytes ? text : new TextDecoder().decode(buf.subarray(buf.length - bytes));
}
const LimitWindow = z.object({
  name: z.string().min(1).max(40),
  utilization: z.number().min(0).max(1).nullable(),
  resetsAt: z.string().max(40).nullable(),
});

const LimitStatus = z.enum(['allowed', 'warning', 'rejected']);

/* The limits of one group of a plan's models, where its provider keeps separate ones, as Antigravity keeps one for Gemini
   and one for Claude and GPT: its name as the provider gives it, and what the provider says the group holds, in its own
   words, which a model is matched against. */
const LimitGroup = z.object({
  name: z.string().min(1).max(80),
  about: z.string().max(300).optional(),
  status: LimitStatus,
  windows: z.array(LimitWindow).max(8),
  complete: z.boolean().optional(),
  probeAt: z.string().max(40).optional(),
});
export type LimitGroup = z.infer<typeof LimitGroup>;

/* Usage windows as the provider reports them, for example five hours and seven days. A complete list names every window
   the plan has, so one it leaves out is not on the plan; otherwise it tells only what the program said this time. A plan
   with model groups has their limits in groups, and its own status and windows speak for the fullest of them, as an older
   node or server reads a plan: a model of no known group goes by them. */
const Limits = z.object({
  status: LimitStatus,
  windows: z.array(LimitWindow).max(8),
  complete: z.boolean().optional(),
  groups: z.array(LimitGroup).max(8).optional(),
  /* When Hornhoof tries a plan, or a group, again that refused a turn for its limit and said no time it starts over: a
     probe of its own, no reset of the provider's (#2149). */
  probeAt: z.string().max(40).optional(),
});
export type Limits = z.infer<typeof Limits>;

/* The window a provider refused a turn for without saying which: its length is not known, so it is no five hours. */
export const UNKNOWN_WINDOW = 'unknown';

/* Nodes read plan limits every five minutes. Three missed readings make a snapshot stale. */
const LIMITS_STALE_MS = 15 * 60_000;
const blockingWindow = (w: Limits['windows'][number]) => w.utilization === null || w.utilization >= 1;
/* Whether a snapshot taken then is too old to say anything current. */
export const limitsStale = (updatedAt: string | Date | null, now = Date.now()) => {
  const measuredAt = updatedAt instanceof Date ? updatedAt.getTime() : updatedAt ? Date.parse(updatedAt) : NaN;
  return !Number.isFinite(measuredAt) || now - measuredAt > LIMITS_STALE_MS;
};
type LimitPart = Pick<Limits, 'status' | 'windows' | 'complete'>;
const rejectionOver = (limits: LimitPart, windows: Limits['windows']) => limits.status === 'rejected' && limits.windows.some(blockingWindow) && !windows.some(blockingWindow);

/* A plan's or a group's limits as they apply now: expired windows are over. */
function livePart<T extends LimitPart>(part: T, now: number): T {
  const windows = part.windows.filter(w => w.resetsAt === null || Number.isNaN(Date.parse(w.resetsAt)) || Date.parse(w.resetsAt) > now);
  return { ...part, status: rejectionOver(part, windows) ? 'allowed' : part.status, windows, ...(windows.length !== part.windows.length ? { complete: false } : {}) };
}

/* The last snapshot as it applies now: expired windows are over, and a stale one says nothing current. */
export function currentLimits(limits: Limits | null, updatedAt: string | Date | null, now = Date.now()): Limits | null {
  if (!limits) return null;
  if (limitsStale(updatedAt, now)) return { status: 'allowed', windows: [], complete: false };
  const current = livePart(limits, now);
  return limits.groups ? { ...current, groups: limits.groups.map(g => livePart(g, now)) } : current;
}

/* The words of a name, an id or a text, in small letters, without numbers alone. */
const wordsOf = (text: string): Set<string> => new Set(text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(w => w.length > 1 && !/^\d+$/.test(w)));

/* The group of a model, by the words its provider reports for each group: the one whose own words, those no other group
   shares, name the model most. None when no group's words name it, two name it as much, or no model is named, so it goes
   by the plan's fullest window. Neither the number nor the names of the groups matter. */
export function modelGroup<G extends Pick<LimitGroup, 'name' | 'about'>>(groups: readonly G[] | undefined, model: string | null | undefined): G | null {
  if (!groups?.length || !model) return null;
  const said = groups.map(g => wordsOf(`${g.name} ${g.about ?? ''}`));
  const modelWords = wordsOf(model);
  const scores = said.map((words, i) => [...words].filter(w => modelWords.has(w) && said.every((other, j) => j === i || !other.has(w))).length);
  const best = Math.max(...scores);
  return best > 0 && scores.filter(n => n === best).length === 1 ? groups[scores.indexOf(best)]! : null;
}

/* The limits a turn on this model goes by: those of its own group, else the plan's, whose fullest window speaks for all. */
export function limitsForModel(limits: Limits | null, model: string | null | undefined): Limits | null {
  const group = limits ? modelGroup(limits.groups, model) : null;
  if (!group) return limits;
  return { status: group.status, windows: group.windows, ...(group.complete !== undefined ? { complete: group.complete } : {}), ...(group.probeAt ? { probeAt: group.probeAt } : {}) };
}

/* Each plan provider's own model family, matched against the group names and descriptions reported for the plan. */
const PROVIDER_OWN_MODELS: Partial<Record<ProviderId, string>> = {
  antigravity: 'gemini',
  claude: 'claude',
  codex: 'gpt codex',
  kimi: 'kimi',
  glm: 'glm',
};

/* A plan as its limit is read: its last reading and, where a view names them, its provider and the employees on it. */
export type PlanReading = { limits: Limits | null; limitsUpdatedAt?: string | Date | null; provider?: ProviderId; agents?: readonly { model?: string }[] };
export type PlanLimit = { group: LimitGroup | null; reached: boolean; resetsAt: string | null };

const resetTime = (resetsAt: string | null) => (resetsAt ? Date.parse(resetsAt) : Infinity);
const takenAt = (plan: PlanReading, now: number) => (plan.limitsUpdatedAt === undefined ? new Date(now) : plan.limitsUpdatedAt);

/* The window whose reset ends a refusal: the last of the blocking ones to reset, as unknown shares can block too, else
   the fullest. A window with neither share nor reset tells nothing: where no other window blocks, it may be the one that
   refuses, so none is known. */
function endingWindow(windows: Limits['windows']): Limits['windows'][number] | undefined {
  const told = windows.filter(w => w.utilization !== null || w.resetsAt !== null);
  const blocking = told.filter(blockingWindow).sort((a, b) => resetTime(b.resetsAt) - resetTime(a.resetsAt))[0];
  if (blocking || told.length < windows.length) return blocking;
  return told.sort((a, b) => (b.utilization ?? -1) - (a.utilization ?? -1))[0];
}

/* Whether these limits, of a plan or of one of its groups, stop the turns that go by them, and until when. */
function partLimit(part: Pick<Limits, 'status' | 'windows'> | null | undefined): Omit<PlanLimit, 'group'> {
  return { reached: part?.status === 'rejected', resetsAt: endingWindow(part?.windows ?? [])?.resetsAt ?? null };
}

/* The groups of a plan that its employees run on, the one most of them run on first, else in the provider's order. One on
   a model of no group goes by the plan's own limits, which speak for its fullest group, as limitsForModel reads them: it
   waits on every group, so it counts on each. */
function usedGroups(groups: readonly LimitGroup[], agents: PlanReading['agents']): LimitGroup[] {
  const on = (agents ?? []).map(agent => modelGroup(groups, agent.model));
  const count = (group: LimitGroup) => on.filter(g => g === group || g === null).length;
  return groups.filter(group => count(group) > 0).sort((a, b) => count(b) - count(a));
}

/* What speaks for a plan with nobody on it: while every group is at its limit, the first to start over; else of the groups
   with room the provider's own or the first, so the group shown is never one at its limit that holds nobody back. */
function idleGroup(states: PlanLimit[], provider: ProviderId | undefined): PlanLimit {
  if (states.every(s => s.reached)) return [...states].sort((a, b) => resetTime(a.resetsAt) - resetTime(b.resetsAt))[0]!;
  const open = states.filter(s => !s.reached);
  const own = modelGroup(open.map(s => s.group!), provider && PROVIDER_OWN_MODELS[provider]);
  return open.find(s => s.group === own) ?? open[0]!;
}

/* The group that speaks for a plan with model groups, of the groups its employees run on. */
function shownGroup(states: PlanLimit[], used: LimitGroup[], provider: ProviderId | undefined): PlanLimit {
  const on = used.map(group => states.find(s => s.group === group)!);
  return on.find(s => s.reached) ?? on[0] ?? idleGroup(states, provider);
}

/* The state of a plan's limit, the one every view of it shows: the list, the card, the plan on a machine and the map. A
   plan that keeps its limits by model group is shown by one group, which comes with its numbers as reported: of those its
   employees run on, one at its limit, the one most run on where several are, else the one most run on. With nobody on it,
   it is at its limit only while every group is. Only a reading still current stops a plan; one with no time,
   from an older server, counts as just taken. */
export function limitState(plan: PlanReading, now = Date.now()): PlanLimit {
  const current = currentLimits(plan.limits, takenAt(plan, now), now);
  const groups = plan.limits?.groups ?? [];
  if (!groups.length) return { group: null, ...partLimit(current) };
  const states = groups.map((group, i): PlanLimit => ({ group, ...partLimit(current?.groups?.[i]) }));
  const shown = shownGroup(states, usedGroups(groups, plan.agents), plan.provider);
  return shown.reached ? shown : { ...shown, resetsAt: null };
}

/* How hard a model thinks, as its program names the level: low, high, max and the like. */
const Effort = z.string().regex(/^[a-z]{1,16}$/);

/* A model a subscription can run, as its program names it, with the efforts it takes and the one it thinks at by default. */
const ModelOption = z.object({ id: z.string().min(1).max(80), name: z.string().min(1).max(80), efforts: z.array(Effort).max(8).optional(), defaultEffort: Effort.optional() });
export type ModelOption = z.infer<typeof ModelOption>;
const Models = z.array(ModelOption).max(60);

/* The levels Claude Code's --effort and Codex's reasoning effort take for the models Hornhoof knows itself. */
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

/* API keys run these; a node never needs to report them. */
export const API_MODELS: { anthropic_api: ModelOption[]; openai_api: ModelOption[] } = {
  anthropic_api: [
    { id: 'claude-fable-5-1', name: 'Claude Fable 5.1', efforts: EFFORTS, defaultEffort: 'high' },
    { id: 'claude-opus-5-5', name: 'Claude Opus 5.5', efforts: EFFORTS, defaultEffort: 'medium' },
    { id: 'claude-sonnet-5-5', name: 'Claude Sonnet 5.5', efforts: EFFORTS, defaultEffort: 'medium' },
    { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5', efforts: EFFORTS, defaultEffort: 'medium' },
  ],
  openai_api: [
    { id: 'gpt-6.1-sol', name: 'GPT-6.1 Sol', efforts: EFFORTS },
    { id: 'gpt-6-astra', name: 'GPT-6 Astra', efforts: EFFORTS },
    { id: 'gpt-6.1-terra', name: 'GPT-6.1 Terra', efforts: EFFORTS },
    { id: 'gpt-6-sol', name: 'GPT-6 Sol', efforts: EFFORTS },
    { id: 'gpt-6-luna', name: 'GPT-6 Luna', efforts: EFFORTS },
  ],
};

/* Claude Code takes these and moves each to the newest model of its family. Each runs at high unless picked, but the
   5.5 models at medium, and the Default model is Opus 5.5 (code.claude.com/docs/en/model-config). */
export const CLAUDE_DEFAULT_EFFORT = 'medium';
export const CLAUDE_ALIASES: ModelOption[] = [
  { id: 'fable', name: 'Fable', efforts: EFFORTS, defaultEffort: 'high' },
  { id: 'opus', name: 'Opus', efforts: EFFORTS, defaultEffort: 'medium' },
  { id: 'sonnet', name: 'Sonnet', efforts: EFFORTS, defaultEffort: 'medium' },
  { id: 'haiku', name: 'Haiku', efforts: EFFORTS, defaultEffort: 'medium' },
];

/* Effort rules live apart from the message schemas so the web uses the same ones. */
export { effortFor, effortsOf, ORCHESTRATOR_EFFORT, ROLE_EFFORTS, type RoleEffort } from './efforts.js';
export { lineState, yellowUntil, NEXT_TURN_WORDS, QUIET_ALARM_MS, RETURN_MS, type LineFacts, type LineState, type WorkLine } from './map.js';

const pick = (defaultEffort: string | undefined) => (defaultEffort ? { defaultEffort } : {});

/* The model's own default for display: Claude Code as its docs give it, even for a node's older list, and the others as
   their node reported. This does not choose a level for a run. */
export function defaultEffortOf(provider: ProviderId, models: ModelOption[], model: string | null): string | null {
  const claude = provider === 'claude' || provider === 'anthropic_api';
  if (!model) return claude ? CLAUDE_DEFAULT_EFFORT : null;
  const known = claude ? [...CLAUDE_ALIASES, ...API_MODELS.anthropic_api] : [];
  return models.find(m => m.id === model)?.defaultEffort ?? known.find(m => m.id === model)?.defaultEffort ?? null;
}

/* A model's name as people read it: the subscription's own list first, then the names Hornhoof knows. None for the
   Default, or for an id no list names. */
export function modelNameOf(models: ModelOption[], model: string | null): string | null {
  if (!model) return null;
  return [...models, ...CLAUDE_ALIASES, ...API_MODELS.anthropic_api, ...API_MODELS.openai_api].find(m => m.id === model)?.name ?? null;
}

/* What a subscription can run: what its node reported, else what Hornhoof knows for the provider. The web adds "Default" on top. */
export function modelsFor(provider: ProviderId, reported: ModelOption[] | null): ModelOption[] {
  /* A node from before Hornhoof knew Claude Code's levels reports its models without them. */
  if (reported && provider === 'claude') return reported.map(m => (m.defaultEffort ? m : { ...m, ...pick(CLAUDE_ALIASES.find(a => a.id === m.id)?.defaultEffort) }));
  if (reported) return reported;
  if (provider === 'anthropic_api' || provider === 'openai_api') return API_MODELS[provider];
  /* OpenRouter and a compatible API run only the models their connection was given. */
  if (provider === 'claude') return CLAUDE_ALIASES;
  return [];
}

/* Job and subscription ids end up in folder names on the node, so they hold no slashes or dots. */
const Id = z.string().regex(/^[A-Za-z0-9-]{1,64}$/);

/* How many tokens a turn used, as its program counted them: what went in fresh, what came out, what was read from and
   written to the prompt cache, and all of them together. A part the program does not tell is null; a turn whose program
   tells none has no counts at all. */
const Count = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER).nullable();
/* model: the one the turn ran on, as its program told, else the one the turn asked for; none when neither is known. */
export const TurnTokens = z
  .object({ input: Count, output: Count, cacheRead: Count, cacheWrite: Count, total: Count, model: z.string().min(1).max(200).optional() })
  .refine(t => [t.input, t.output, t.cacheRead, t.cacheWrite, t.total].some(v => v !== null), 'A turn without any count has no tokens.');
export type TurnTokens = z.infer<typeof TurnTokens>;

/* An API's address, as the company named it: http or https, with no sign-in in it, nothing after a #. */
export const ApiBaseUrl = z
  .string()
  .max(500)
  .refine(value => {
    try {
      const url = new URL(value);
      return (url.protocol === 'https:' || url.protocol === 'http:') && !url.username && !url.password && !url.hash && url.hostname.length > 0;
    } catch {
      return false;
    }
  }, 'An API address is an http or https address with no sign-in in it.');
export const ApiConnection = z.object({ baseUrl: ApiBaseUrl, protocol: z.enum(API_PROTOCOLS) });

/* What an agent is doing while a job runs, already shortened by the node for people to watch. */
export const AgentEvent = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('text'), text: z.string().max(8000) }),
  z.object({ kind: z.literal('tool'), name: z.string().max(100), input: z.string().max(300), sensitive: z.literal(true).optional(), issued: z.literal(true).optional() }),
  z.object({ kind: z.literal('tool_result'), ok: z.boolean(), summary: z.string().max(500) }),
  z.object({
    kind: z.literal('todo'),
    items: z.array(z.object({ text: z.string().max(200), state: z.enum(['todo', 'doing', 'done']) })).max(20),
  }),
]);
export type AgentEvent = z.infer<typeof AgentEvent>;

/* Keeps the first max characters, ending with an ellipsis when something was cut. */
export function cut(text: string, max: number): string {
  return text.length <= max ? text : `${text.slice(0, max - 1)}…`;
}

export * from './catalog.js';

/* A live terminal between a person's browser and an agent's session on a node: its id, and the screen size in cells. */
const TermId = z.string().regex(/^[A-Za-z0-9-]{1,64}$/);
const Cols = z.number().int().min(10).max(500);
const Rows = z.number().int().min(4).max(200);
/* What one frame carries of a terminal's screen or of a person's keys and pastes. */
export const TERM_CHUNK = 64 * 1024;
/* Keys that may leave words in a program's input. Scrolling, clicks, arrows and a lone Enter leave none. */
export const typesWords = (data: string): boolean => /[^\x00-\x20\x7f]/.test(data.replace(/\x1b(?:\[[0-?]*[ -/]*[@-~]|O.)/g, ''));
/* Focus, the answers to a program's queries and the mouse: what a terminal sends by itself, as tmux attaches or its window
   takes focus, and no person typed. */
const TERMINAL_REPORT = /^\x1b\[(?:[IO]|[>?][0-9;]*c|[0-9;]*R|<[0-9]+;[0-9]+;[0-9]+[Mm])$/;
export const isTerminalReport = (data: string): boolean => TERMINAL_REPORT.test(data);

/* How busy a node's machine is: its processors, the load average over the last minute, its free and total memory in
   bytes, and how many test runs and agent jobs the node runs now. A node sends it with its hello and every LOAD_MS.
   Newer nodes also name the machine's processor and the free and total space of the disk their folders are on, and
   identify the physical host together with its own processors, load and memory. memoryShort: the machine's kernel
   killed a process for want of memory since the node's report before, so Hornhoof starts no new agent program there
   until a report without one; older nodes and machines that do not count such kills never say so. disk: what of the disk
   is Hornhoof's and whether the node is short of it, from newer nodes; a report that is not one counts as none said, so
   the rest of the load still counts. */
const Load = z.object({
  cpus: z.number().int().min(1).max(4096),
  load: z.number().min(0).max(100_000),
  memFree: z.number().int().min(0),
  memTotal: z.number().int().min(0),
  tests: z.number().int().min(0).max(1000),
  jobs: z.number().int().min(0).max(1000),
  cpuModel: z.string().max(200).optional(),
  diskFree: z.number().int().min(0).optional(),
  diskTotal: z.number().int().min(0).optional(),
  host: z.string().min(1).max(200).optional(),
  hostCpus: z.number().int().min(1).max(4096).optional(),
  hostLoad: z.number().min(0).max(100_000).optional(),
  hostMemFree: z.number().int().min(0).optional(),
  hostMemory: z.number().int().min(0).optional(),
  memoryShort: z.boolean().optional(),
  disk: DiskReport.optional().catch(undefined),
  ioPressure: IoPressure.optional().catch(undefined),
  diskTemp: DiskTemp.optional().catch(undefined),
  /* The machine's hottest disk, in degrees Celsius, against the limit the disk names itself, and whether it is too hot to
     take new work: from that limit on, until it cooled a few degrees below it. None where no disk names both. */
  diskHeat: z.object({ celsius: z.number().min(-100).max(300), limit: z.number().min(0).max(300), hot: z.boolean() }).optional().catch(undefined),
});
export type NodeLoad = z.infer<typeof Load>;
export const LOAD_MS = 20_000;
/* The agents whose programs run on a node now, which a node that runs them in terminals names with its hello and each load:
   Hornhoof starts no new program on a machine short of memory. A list that is not one counts as none said. */
const Live = z.array(z.string().regex(/^[A-Za-z0-9-]{1,64}$/)).max(200).optional().catch(undefined);

/* Installed agent programs and an update in progress on the connected node. repair: the program was installed but does
   not start, so the node installs it again, or it still does not start, with the last line it said (through the node's
   masks). */
export const ProgramInfo = z.object({
  id: z.enum(['claude', 'codex', 'kimi']),
  version: z.string().min(1).max(64).nullable(),
  updating: z.boolean(),
  failed: z.boolean(),
  repair: z.enum(['reinstalling', 'broken']).optional(),
  reason: z.string().min(1).max(400).optional(),
});
export type ProgramInfo = z.infer<typeof ProgramInfo>;
const Programs = z.array(ProgramInfo).max(3);

/* What a plan's sign-in is on a node: Claude's long token, Codex's auth file (on one machine at a time), Kimi's and GLM's
   keys. Hornhoof keeps each only sealed to one node's public key, so it can never read them. */
export const CRED_KINDS = ['claude_token', 'codex_auth', 'kimi_key', 'glm_key'] as const;
export type CredKind = (typeof CRED_KINDS)[number];
const CredKind = z.enum(CRED_KINDS);
/* The account a node's program is signed in to, as far as the program tells: unknown parts are null. */
export const Account = z.object({ email: z.string().max(200).nullable(), tier: z.string().max(40).nullable() });
export type Account = z.infer<typeof Account>;
/* The SHA-256 a node makes of an account its provider confirmed: the account's own ids never leave the node. */
export const AccountKey = z.string().regex(/^[0-9a-f]{64}$/);
/* An age public key, and an armored age message sealed to one. */
export const AgeRecipient = z.string().regex(/^age1[0-9a-z]{58}$/);
export const Sealed = z.string().min(1).max(64 * 1024);
const MAX_ENVELOPES = 20;
/* How a node came up: when its program started, when the machine under it did, and the container it runs in. Hornhoof
   compares it with what the node said before to tell why turns it ran are gone. */
export const Boot = z.object({ startedAt: z.iso.datetime(), machineUpAt: z.iso.datetime(), container: z.string().min(1).max(200) });
export type Boot = z.infer<typeof Boot>;
/* A node build: the commit, in full, of the last change to the files of the node's image. */
export const NodeBuild = z.string().regex(/^[0-9a-f]{40}([0-9a-f]{24})?$/);

/* How an agent's program ended: its exit code, or the signal that ended it, by name, such as SIGTERM. */
export const ProgramExit = z.object({ code: z.number().int().nullable(), signal: z.string().max(40).nullable() });
export type ProgramExit = z.infer<typeof ProgramExit>;
const BrowserError = z.string().min(1).max(300);

/* How the server saw a node's connection end: the node stopped answering its pings, the node closed it, it was cut with no
   word from either side, the socket failed, a newer connection of the same node took its place, the server stopped, or the
   node was taken off its machine in Hornhoof. */
export const CONNECTION_ENDS = ['missed_pongs', 'node_closed', 'network', 'socket_error', 'replaced', 'server_stopped', 'disconnected', 'not_taken'] as const;
export type ConnectionEnd = (typeof CONNECTION_ENDS)[number];

export const NODE_DISCONNECT_CAUSES = [
  'watchdog_timeout',
  'server_close',
  'socket_error',
  'dns_error',
  'handshake_timeout',
  'http_rejected',
  'abnormal_close',
] as const;
export type NodeDisconnectCause = (typeof NODE_DISCONNECT_CAUSES)[number];

/* What a node observed across a connection drop, sent right after hello once it reconnects. */
export const NodeReconnect = z.object({
  disconnectedAt: z.iso.datetime(),
  reconnectedAt: z.iso.datetime(),
  offlineMs: z.number().int().nonnegative(),
  attempts: z.number().int().min(1),
  cause: z.enum(NODE_DISCONNECT_CAUSES),
  closeCode: z.number().int().min(0).max(65_535).nullable(),
  closeReason: z.string().max(200).regex(/^[^\p{Cc}]*$/u).nullable(),
  errorCode: z.string().min(1).max(64).regex(/^[A-Za-z0-9_.:-]+$/).nullable(),
  error: z.string().max(300).regex(/^[^\p{Cc}]*$/u).nullable(),
  dnsFailed: z.boolean(),
  watchdogTimedOut: z.boolean(),
  clockJumpMs: z.number().int().positive().nullable(),
  networkChanged: z.boolean(),
});
export type NodeReconnect = z.infer<typeof NodeReconnect>;

/* The node messages that change the company's data. A node numbers them from 1 within a stream and keeps each until the
   server confirms it, so a restart on either side loses none and applies none twice. The rest are snapshots or live
   answers that are worth nothing late: hello, load, status, the terminal's screens, turn.open, agent.start, agent.said,
   agent.restarted and node.stopping. */
export const NUMBERED = ['job.started', 'job.event', 'job.done', 'tests.started', 'tests.silent', 'tests.done', 'author_check.done', 'cred.sealed', 'login.done', 'agent.context', 'removed', 'job.program', 'agent.hook_rejected', 'agent.unheard'] as const;
/* Optional, so a build that does not number still talks to one that does. */
const MessageNumber = z.number().int().min(1).optional();
/* The header of the upgrade answer of a server that sends ack. */
export const ACKS_HEADER = 'hornhoof-acks';
/* The header of the upgrade answer of a server that answers an agent's calls to its tools with no turn running, by
   tools.call. */
export const TOOLS_HEADER = 'hornhoof-tools';
/* The most a call to the tools with no turn running, or Hornhoof's answer to it, carries: a frame holds 4 MB. */
export const TOOLS_BODY_MAX = 3 * 1024 * 1024;
/* What an MCP client sends while it connects and looks at what the server has. A newer client, agy 1.4.12 among them,
   first asks with server/discover and falls back to initialize when the server does not know it. */
export const MCP_CONNECTING: readonly string[] = ['server/discover', 'initialize', 'notifications/initialized', 'ping', 'tools/list', 'resources/list', 'resources/templates/list', 'prompts/list'];
/* How many runs or parts a hello may list. A node lists the ends it has not had confirmed too, and never drops those, so
   the bound is the outbox's own; at a uuid's 39 bytes both lists leave half of the socket's 4 MiB for the rest. */
export const HELLO_IDS_MAX = 20_000;
/* This belongs to the node's check queue, outside public machine load. A sequence starts over on each socket. */
const CheckLeaseSnapshot = z.object({
  sequence: z.number().int().positive(),
  ids: z.array(z.uuid()).max(HELLO_IDS_MAX),
});
export type CheckLeaseSnapshot = z.infer<typeof CheckLeaseSnapshot>;
const CheckLeases = CheckLeaseSnapshot.optional().catch(undefined);
/* A server that sends no ack drops a hello that lists more than this. */
export const HELLO_IDS_BEFORE_ACKS = 100;

/* Why the node cannot write its work folder now, so it can take no turn; null once a write there works again. Older nodes
   send none. */
const WorkError = z.string().max(2000).nullable().optional();

const NodeMessage = z.discriminatedUnion('type', [
  AuthorCheckDone,
  CheckAcquire, CheckRelease, CheckSwept, TestsDescribed, HarnessSynced, PhoneReply, PhoneFrame,
  /* terminals: the node runs agents in sessions people can watch and type into. */
  /* tests: the parts of test runs it runs, or ran and Hornhoof has not confirmed. */
  z.object({
    type: z.literal('hello'),
    version: z.string().max(40),
    loggedIn: z.boolean(),
    /* Signed in, but the program waits for a first setup only the plan's owner may pass, such as accepting its terms. */
    setupNeeded: z.boolean().optional(),
    running: z.array(z.string()).max(HELLO_IDS_MAX),
    models: Models.optional(),
    terminals: z.boolean().optional(),
    phones: z.boolean().optional(),
    /* It answers phone.list with what its adb lists of the phones asked about. Without it, its phones show as its computer does. */
    phoneList: z.boolean().optional(),
    phoneBaseline: z.boolean().optional(),
    /* Its phone baseline preserves brightness at or above the device's floor. */
    phoneBrightnessFloor: z.boolean().optional(),
    /* The node runs parts of other work too, not only of test runs. */
    work: z.boolean().optional(),
    /* Why the node takes no part of any run: a part runs only as a user of the node's own, which this one lacks. */
    noRuns: z.string().max(300).optional(),
    testEnvironmentVersion: z.literal(1).optional(),
    testRuntimes: z.array(RuntimeCapability).max(64).optional(),
    /* It takes the harness of a product ahead of any run, and shares what it builds through Hornhoof. */
    testHarness: z.literal(1).optional(),
    /* Why the Playwright browsers could not launch on this node before handing out tasks or runs; null when ready. */
    browserError: BrowserError.nullable().optional(),
    workError: WorkError,
    load: Load.optional(),
    checkLeases: CheckLeases,
    live: Live,
    tests: z.array(z.string()).max(HELLO_IDS_MAX).optional(),
    /* The key Hornhoof seals this node's sign-ins to; the private half never leaves the node. */
    publicKey: AgeRecipient.optional(),
    account: Account.nullable().optional(),
    boot: Boot.optional(),
    programs: Programs.optional(),
    /* The node build CI wrote into the node's image, the last commit that changed its files; none from a node built by
       hand or from before. One that is not a commit is left out rather than the hello refused. */
    build: NodeBuild.optional().catch(undefined),
    restart: NodeExit.optional(),
    nodeLog: NodeLog.optional(),
    /* The outbox the node numbers its messages in: a uuid made with its file, so a wiped volume never reuses a number. */
    stream: z.uuid().optional(),
  }),
  z.object({ type: z.literal('node.stopping'), startedAt: z.iso.datetime(), exit: NodeExit }),
  z.object({ type: z.literal('node.reconnect'), ...NodeReconnect.shape }),
  z.object({ type: z.literal('load'), ...Load.shape, checkLeases: CheckLeases, live: Live }),
  z.object({ type: z.literal('tests.waiting'), partId: z.string(), position: z.number().int().positive() }),
  z.object({ type: z.literal('tests.started'), partId: z.string(), n: MessageNumber }),
  z.object({ type: z.literal('tests.silent'), partId: Id, n: MessageNumber }),
  /* exitCode: the command's, none when it never ran or was killed. commit: what its clone was at when the command ran. */
  z.object({
    type: z.literal('tests.done'),
    partId: z.string(),
    ok: z.boolean(),
    exitCode: z.number().int().nullable(),
    error: z.enum(TEST_ERRORS).nullable(),
    commit: CommitSha.nullable(),
    log: z.string().max(TEST_LOG_BYTES + 1024),
    environmentReceipt: TestEnvironmentReceipt.optional(),
    /* How each test file went, where its runner says; none means its suite's outcome is all that is known. */
    files: z.array(FileOutcome).max(10_000).optional(),
    kept: KeptFiles.optional(),
    n: MessageNumber,
  }),
  z.object({
    type: z.literal('status'),
    loggedIn: z.boolean(),
    setupNeeded: z.boolean().optional(),
    limits: Limits.nullable(),
    models: Models.optional(),
    account: Account.nullable().optional(),
    /* A hash of the account the provider said its last reading of the limits is for, which only such an answer confirms;
       null while none did. The quota of nodes on one confirmed account is one (#2149). A node from before says nothing. */
    accountKey: AccountKey.nullable().optional(),
    programs: Programs.optional(),
    browserError: BrowserError.nullable().optional(),
    workError: WorkError,
    noRuns: z.string().max(300).nullable().optional(),
    testEnvironmentVersion: z.literal(1).optional(),
    testRuntimes: z.array(RuntimeCapability).max(64).optional(),
    /* It takes the harness of a product ahead of any run, and shares what it builds through Hornhoof. */
    testHarness: z.literal(1).optional(),
  }),
  /* The sign-in this node holds, sealed for each of the plan's other nodes; version counts sign-ins of the plan. */
  z.object({
    type: z.literal('cred.sealed'),
    kind: CredKind,
    version: z.number().int().min(1),
    envelopes: z.array(z.object({ nodeId: Id, sealed: Sealed })).max(MAX_ENVELOPES),
    n: MessageNumber,
  }),
  /* How the sign-in Hornhoof started on this node ended. */
  /* code and line: a sign-in whose program ended early, with its exit code and the last line it said, through the node's
     masks, for its owner to read. */
  z.object({ type: z.literal('login.done'), ok: z.boolean(), error: z.string().max(300).nullable(), code: z.number().int().nullable().optional(), line: z.string().min(1).max(400).nullable().optional(), n: MessageNumber }),
  /* Where a plan's connection is after its sign-in code, until the plan is ready; failed with why, and the last line its
     program said through the node's masks. */
  z.object({ type: z.literal('login.step'), step: z.enum([...SIGNIN_STEPS, 'failed']), error: z.string().max(300).nullable().optional(), line: z.string().min(1).max(400).nullable().optional() }),
  z.object({ type: z.literal('job.started'), jobId: z.string(), n: MessageNumber }),
  /* Which of the turns Hornhoof asked about the node still runs, as its hello would list them. */
  z.object({ type: z.literal('jobs.held'), asked: z.array(z.string()).max(100), held: z.array(z.string()).max(100) }),
  /* The node's last lines of log, as Hornhoof asked for them. */
  z.object({ type: z.literal('node.log'), requestId: z.uuid(), log: NodeLog }),
  z.object({
    type: z.literal('job.done'),
    jobId: z.string(),
    ok: z.boolean(),
    sessionId: z.string().nullable(),
    result: z.string(),
    tail: z.string(),
    error: z.enum(JOB_ERRORS).nullable(),
    /* The ended turn's words are still queued or held by the program; older nodes send none. */
    wordsWaiting: z.boolean().optional(),
    /* Set on a failed turn whose program said why; older nodes send none. */
    failure: Failure.optional(),
    /* The turn ended before its program started; older nodes send none. */
    unstarted: z.literal(true).optional(),
    /* The turn ended before its words went in, as its program did not have Hornhoof's tools in time: it may go out again
       as it was; older nodes send none (#2426). */
    notSent: z.literal(true).optional(),
    /* The tokens the turn used; null when its program told none, left out by older nodes. */
    tokens: TurnTokens.nullable().optional(),
    /* How the agent's program ended, when the node saw it end: its exit code, or the name of the signal that ended it. */
    exit: ProgramExit.optional(),
    n: MessageNumber,
  }),
  z.object({ type: z.literal('job.event'), jobId: z.string(), seq: z.number().int().min(0), event: AgentEvent, n: MessageNumber }),
  /* What the turn's program does now: sent at each change of its state or tool, and while the turn runs at least once a
     minute, so Hornhoof knows the node is there. since: when the state began; tool: the tool it runs; signAt: when the
     program last gave any sign of life, a hook call or a line in its log; retry: its own retry while retrying. Older
     nodes send neither signAt nor retry. screenAt: when its screen last changed, now only for people to see. Times are
     the node's, in milliseconds since 1970. A program that is gone says how it ended, its exit code or the signal that
     ended it, null both when its session went whole, and its last screen. entered: whether the turn's words went into the
     program (#2300): false while the node holds the turn, not yet opened, behind other work of the program, so calling
     it off stops nothing the program does; true once the program took them; not said otherwise, nor by older nodes. */
  z.object({
    type: z.literal('job.program'),
    jobId: z.string(),
    /* The session the program named by now: a node that restarts mid-turn can no longer say so when the turn ends. */
    session: z.string().min(1).max(200).optional(),
    state: z.enum(PROGRAM_STATES),
    since: z.number().int().nonnegative(),
    tool: z.string().max(100).optional(),
    screenAt: z.number().int().nonnegative(),
    signAt: z.number().int().nonnegative().optional(),
    retry: z.object({ attempt: z.number().int().min(1), max: z.number().int().min(1).nullable(), nextAt: z.number().int().nonnegative().nullable() }).optional(),
    exitCode: ProgramExit.shape.code.optional(),
    signal: ProgramExit.shape.signal.optional(),
    screen: z.string().max(PROGRAM_SCREEN_MAX).optional(),
    entered: z.boolean().optional(),
    n: MessageNumber,
  }),
  z.object({ type: z.literal('removed'), n: MessageNumber }),
  z.object({ type: z.literal('term.data'), termId: TermId, data: z.string().max(4 * TERM_CHUNK) }),
  z.object({ type: z.literal('term.exit'), termId: TermId }),
  /* Whether the agent's program runs in the view's session yet: while it starts, the window shows a loader. asleep: it sleeps
     until its next turn, and the window shows what it printed and says so. */
  z.object({ type: z.literal('term.program'), termId: TermId, running: z.boolean(), asleep: z.boolean().optional() }),
  /* A person typed to an agent that had no turn running: Hornhoof opens one so the agent has its tools. ref names the
     typed turn, and Hornhoof's answer carries it back. */
  z.object({ type: z.literal('turn.open'), queuedFrom: Id.optional(), agentKey: z.string().regex(/^[A-Za-z0-9-]{1,64}$/), text: z.string().max(100_000), ref: z.string().max(64).optional() }),
  /* Someone who may type opened the window of an agent whose program does not run: Hornhoof starts it with a turn that
     types nothing. */
  z.object({ type: z.literal('agent.start'), agentKey: z.string().regex(/^[A-Za-z0-9-]{1,64}$/) }),
  /* What the agent's program sent to its tools while no turn of it ran: as it connected, or a call. Hornhoof answers it in
     a step of its own, as tools.answer under the same ref. version: the MCP protocol version the program asked with. */
  z.object({ type: z.literal('tools.call'), agentKey: Id, ref: z.string().min(1).max(64), body: z.string().max(TOOLS_BODY_MAX), version: z.string().max(40).optional() }),
  /* The agent's program runs a check command while no turn of it runs: Hornhoof opens a step of its tools for it, and says
     which as tools.checking under the same ref. */
  z.object({ type: z.literal('tools.check'), agentKey: Id, ref: z.string().min(1).max(64) }),
  /* The check command of that step ended; ok: with code 0. */
  z.object({ type: z.literal('tools.checked'), agentKey: Id, jobId: Id, ok: z.boolean() }),
  /* A hook refusal is diagnostic, not an answer or a change to the turn's state. */
  z.object({
    type: z.literal('agent.hook_rejected'),
    agentKey: z.string().regex(/^[A-Za-z0-9-]{1,64}$/),
    event: z.string().regex(/^[a-z]{1,20}$/),
    reason: z.string().min(1).max(300),
    n: MessageNumber,
  }),
  /* How full the agent's context is now, as its program counts it: a share from 0 to 1. */
  z.object({ type: z.literal('agent.context'), agentKey: z.string().regex(/^[A-Za-z0-9-]{1,64}$/), used: z.number().min(0).max(1), n: MessageNumber }),
  /* Whether Hornhoof's words named by ref went into the agent's running turn; if not, they wait for its next one. */
  /* Said ok means the program recorded the words, or Codex holds them. Unheard follows if they never entered a turn. */
  z.object({ type: z.literal('agent.said'), ref: z.string().max(64), ok: z.boolean() }),
  z.object({ type: z.literal('agent.unheard'), agentKey: Id, jobId: Id.nullable(), text: z.string().max(100_000), n: MessageNumber }),
  z.object({ type: z.literal('agent.words_settled'), agentKey: Id, jobId: Id }),
  /* Words a program's input held, that nobody sent, before a new turn: Hornhoof keeps them and answers, and only then does
     the node clear the input. typed: someone typed at the terminal since Hornhoof last typed there. The same ref means the
     same words for the same turn, so words sent again are kept once. */
  z.object({ type: z.literal('agent.input_left'), agentKey: Id, jobId: Id.nullable(), text: z.string().max(100_000), typed: z.boolean(), ref: z.string().min(1).max(64) }),
  /* How a restart Hornhoof asked for went: done, or why the node did not do it. */
  z.object({ type: z.literal('agent.restarted'), agentKey: Id, jobId: Id, ok: z.boolean(), reason: z.string().max(300).nullable() }),
  /* Asks Hornhoof for the company's open, paused, and blocked task numbers before a disk-care pass cleans finished copies. */
  z.object({ type: z.literal('tasks.read') }),
]);
export type NodeMessage = z.infer<typeof NodeMessage>;

const NUMBERED_TYPES: ReadonlySet<string> = new Set(NUMBERED);
/* Whether a node numbers this message, whether or not this one carries a number. */
export const isNumbered = (m: NodeMessage): boolean => NUMBERED_TYPES.has(m.type);

/* A git repository over https and a branch name git takes as a plain name, never as an option. The token has its own
   field: an address with a name or password in it would put them on command lines and into the clone's settings. The
   address is read as a URL at the door, so what is saved is what the server and the node can read later. */
const isHttps = (u: string) => URL.canParse(u) && new URL(u).protocol === 'https:' && new URL(u).hostname !== '';
export const Branch = z.string().min(1).max(200).regex(/^[A-Za-z0-9._\/-]+$/).refine(b => !b.startsWith('-') && !b.includes('..'), 'Not a branch name.');
export const Repo = z.object({
  url: z
    .string()
    .max(500)
    .regex(/^https:\/\/[^\s]+$/)
    .refine(isHttps, 'Not an https address.')
    .refine(u => !/^https:\/\/[^/]*@/.test(u), 'Put the token in its own field, not in the address.'),
  branch: Branch,
  token: z.string().max(500),
  /* Who the agents' commits are by: set in the clone, so a node from before it leaves the field out. */
  author: z
    .object({ name: z.string().trim().min(1).max(100).regex(/^[^\p{Cc}<>]+$/u), email: z.email().max(200) })
    .nullable()
    .optional(),
});
/* repositoryScope: the repository as the company's registry of what is built knows it, so the agent's worktree can take the
   dependencies a machine built for its commit. */
/* tasks: the company's task numbers still open and the last number it gave, so the node takes away the agent's worktrees of
   closed tasks: one on a task-<n> branch of a number up to that one and not open, once nothing in it is lost. A server from
   before sends none, and a company with more open tasks than a message carries too: then every worktree stays. */
export const MAX_OPEN_TASKS = 10_000;
export const TaskStates = z.object({ open: z.array(z.number().int().positive()).max(MAX_OPEN_TASKS), upTo: z.number().int().min(0) });
export type TaskStates = z.infer<typeof TaskStates>;
/* read: a one-shot call that only reads the code and the diff of its branch. Its copy holds only the folders the branch
   changed against the repository's default branch, the rest readable through git, and the node installs nothing there. */
const Workspace = z.object({ key: Id, repo: Repo.nullable(), repositoryScope: RepositoryScope.optional(), tasks: TaskStates.optional(), read: z.boolean().optional() });
const SkillFile = z.object({ name: z.string().regex(/^[a-z][a-z0-9-]{0,63}$/), description: z.string().min(1), body: z.string() });
export type SkillFile = z.infer<typeof SkillFile>;
export type Workspace = z.infer<typeof Workspace>;

/* The folder inside an agent's folder that holds a repository's clone: the last part of its address without .git. */
export function repoFolder(url: string): string {
  const last = url.replace(/\/+$/, '').split('/').pop() ?? '';
  return last.replace(/\.git$/i, '').replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[.-]+/, '') || 'repo';
}

function validTestMode(message: { command: string; commitSha?: string | null; environment?: TestExecution; repositoryScope?: RepositoryScope }): boolean {
  if (!message.environment) return message.command.trim().length > 0;
  const description = message.environment.snapshot.description;
  return !message.command && message.commitSha === description.commitSha && JSON.stringify(message.repositoryScope) === JSON.stringify(description.repositoryScope);
}

export const MAX_JOB_TIMEOUT_MS = 2 ** 31 - 1;

const ServerMessage = z.discriminatedUnion('type', [
  AuthorCheckRun,
  CheckQueueReply, CheckSweep, PhoneProbe, PhoneList, PhoneBaseline, PhoneOpen, PhoneAction, PhoneRenew, PhoneRevoke,
  z.object({
    type: z.literal('job.run'),
    jobId: Id,
    subscriptionId: Id,
    provider: z.enum(PROVIDER_IDS),
    prompt: z.string(),
    /* An assistant's whole conversation with its owner, which the node types in place of the prompt when the session the
       turn goes on in starts anew. A node from before drops it and types the prompt. */
    freshPrompt: z.string().optional(),
    sessionId: z.string().nullable(),
    model: z.string().nullable(),
    /* How hard the program thinks; null leaves it at its own default. */
    effort: Effort.nullable().optional(),
    /* How full Claude Code's context gets before it compacts the conversation, in tokens; left out, its own window. */
    compactWindow: z.number().int().min(100_000).max(1_000_000).optional(),
    /* Zero means an untimed one-shot call. Node's timers cannot wait past the signed integer limit. */
    timeoutMs: z.number().int().nonnegative().max(MAX_JOB_TIMEOUT_MS),
    secret: z.string().nullable(),
    /* For an API key: where its program sends its calls and in which protocol. A node from before runs the Claude and
       OpenAI APIs at their own addresses without it. */
    api: ApiConnection.optional(),
    /* The agent's standing instructions for this job, and the token its Hornhoof tools present. */
    instructions: z.string().nullable(),
    toolToken: z.string().max(200).nullable(),
    /* The conversation from before, for a program that starts a new session on a turn that types nothing: it goes with
       the instructions when the program starts and is no change of them. */
    context: z.string().max(64 * 1024).nullable().optional(),
    /* The agent's own folder on the node and the repository it works in; a test job has none. */
    workspace: Workspace.nullable().optional(),
    /* The agent's skills, which the node writes as files where its program finds them; each name becomes a folder. */
    skills: z.array(SkillFile).optional(),
    /* A one-shot call: the program runs once in its mode that answers and exits, in a fresh folder of the call's own with
       the workspace's repository cloned in it, which the node removes after. It keeps no session, has no inbox and takes
       its turn by the machine's memory: it starts, and says so, once the machine has memory for its program. */
    call: z.literal(true).optional(),
  }).refine(job => job.timeoutMs > 0 || job.call === true),
  z.object({ type: z.literal('programs.update') }),
  z.object({ type: z.literal('job.cancel'), jobId: Id }),
  /* Hornhoof has every numbered message of the node's stream up to this number, applied or failed for good; the node
     drops them. */
  z.object({ type: z.literal('ack'), upto: z.number().int().min(0) }),
  /* Hornhoof asks which of these turns the node still runs: one it does not is over. */
  z.object({ type: z.literal('jobs.check'), jobIds: z.array(Id).min(1).max(100) }),
  /* Hornhoof asks for the node's last lines of log. */
  z.object({ type: z.literal('node.log.read'), requestId: z.uuid() }),
  /* Hornhoof has the job's end: the node stops sending it again after each reconnect. */
  z.object({ type: z.literal('job.ack'), jobId: Id }),
  z.object({ type: z.literal('remove') }),
  /* A sign-in sealed to this node's key, which it opens and keeps where its program reads it; drop removes it. */
  z.object({ type: z.literal('cred.put'), kind: CredKind, version: z.number().int().min(1), sealed: Sealed }),
  /* Seal the sign-in this node holds for these nodes of the same plan and send it back as cred.sealed under version. */
  z.object({ type: z.literal('cred.seal'), kind: CredKind, version: z.number().int().min(1), recipients: z.array(z.object({ nodeId: Id, publicKey: AgeRecipient })).max(MAX_ENVELOPES) }),
  /* Open the plan's sign-in in the login terminal; fresh signs the program out first, for another account. */
  z.object({ type: z.literal('login.start'), fresh: z.boolean() }),
  z.object({ type: z.literal('login.stop') }),
  /* Check the plan's sign-in on this machine again, saying each step, as after a sign-in in the install window. */
  z.object({ type: z.literal('login.check') }),
  /* Codex runs on one machine at a time: hold says whether this node is it. */
  z.object({ type: z.literal('cred.lease'), hold: z.boolean() }),
  /* write: the person may type; anyone else watches. agentKey: the agent's folder and session on the node. */
  z.object({ type: z.literal('term.open'), termId: TermId, agentKey: Id, cols: Cols, rows: Rows, write: z.boolean() }),
  /* pressedIn: these keys hold an Enter of a person, pressed in this running turn: what it sends may come out of the
     program's own queue after that turn. */
  z.object({ type: z.literal('term.input'), termId: TermId, data: z.string().max(TERM_CHUNK), pressedIn: Id.optional() }),
  z.object({ type: z.literal('term.resize'), termId: TermId, cols: Cols, rows: Rows }),
  /* final: the view ended for good, as for a person who may no longer see it, so no view of theirs comes back to it. */
  z.object({ type: z.literal('term.close'), termId: TermId, final: z.literal(true).optional() }),
  /* The turn Hornhoof opened for what a person typed, or none when it could not. */
  z.object({ type: z.literal('turn.opened'), agentKey: Id, jobId: Id.nullable(), toolToken: z.string().max(200).nullable(), ref: z.string().max(64).optional() }),
  /* A part of a run: the node clones the branch into a fresh folder, runs the command there as a user that reaches
     none of the node's keys, within the time, and removes the folder. No agent program takes part. branch null: for
     tests the task's own, task-<task> or the only one that starts with task-<task>-. kind work: any command, in an
     empty folder when there is no repository, with the task's files named in files fetched first; what it leaves in its
     output folder goes on the task. commitSha: the one commit every part of the run checks, whatever its branch points
     at by now; none on a part of work, or on one of a run from before commits were pinned. */
  z.strictObject({ type: z.literal('tests.describe'), requestId: Id, repositoryScope: RepositoryScope, repo: Repo.pick({ url: true, token: true }), commitSha: ProductCommitSha, baseCommit: ProductCommitSha.optional() }),
  z.strictObject({ type: z.literal('tests.describe.cancel'), requestId: Id }),
  /* Get the harness of this commit ready before any run asks for it. */
  z.strictObject({ type: z.literal('tests.harness'), requestId: Id, repositoryScope: RepositoryScope, repo: Repo.pick({ url: true, token: true }), commitSha: ProductCommitSha }),
  z.object({
    type: z.literal('tests.run'),
    partId: Id,
    kind: z.enum(RUN_KINDS).optional(),
    repo: Repo.pick({ url: true, token: true }).nullable(),
    branch: Branch.nullable(),
    commitSha: CommitSha.nullable().optional(),
    files: z.array(RunFile).max(MAX_RUN_FILES).optional(),
    task: z.number().int().positive(),
    command: z.string().max(4000).default(''),
    repositoryScope: RepositoryScope.optional(),
    environment: TestExecution.optional(),
    /* What the suites of this part left in their last run. */
    kept: KeptFiles.optional(),
    part: z.number().int().min(1).max(MAX_TEST_PARTS),
    parts: z.number().int().min(1).max(MAX_TEST_PARTS),
    /* A wall-clock limit, if requested. A test's quiet budget renews whenever the node sees progress. */
    timeoutMs: z.number().int().positive().max(2 ** 31 - 1).optional(),
    silenceMs: z.number().int().positive().max(2 ** 31 - 1).optional(),
    vitestWorkers: z.number().int().positive().max(4096).optional(),
  }).refine(validTestMode, 'A product selection and a manual command are mutually exclusive.')
    .refine(message => message.timeoutMs !== undefined || (message.kind !== 'work' && message.silenceMs !== undefined), 'A run part needs a wall or quiet time limit.'),
  z.object({ type: z.literal('tests.cancel'), partId: Id }),
  /* Hornhoof has the part's end: the node stops sending it again after each reconnect. */
  z.object({ type: z.literal('tests.ack'), partId: Id }),
  /* Words for an agent whose turn runs, from its head, another agent, the orchestrator or a person's window: typed into
     the program as a person types, so the turn takes them in. The optional within budget, in milliseconds from receipt,
     limits how long the node can wait to type them without depending on the server's clock. */
  z.object({ type: z.literal('agent.say'), agentKey: Id, text: z.string().max(100_000), ref: z.string().max(64), within: z.number().int().nonnegative().optional() }),
  /* Hornhoof keeps the words named by ref, so the node may clear them from the program's input. */
  z.object({ type: z.literal('agent.input_kept'), agentKey: Id, ref: z.string().min(1).max(64) }),
  /* Restart the agent's program in the same session, when it cannot come back by itself. The node checks the same
     conditions against its own events first, then types the note and the turn's words the program had not taken in. */
  z.object({ type: z.literal('agent.restart'), agentKey: Id, jobId: Id, note: z.string().max(4000) }),
  /* The agent left this node's plan: its program goes once it is idle. jobId is the last turn it was sent here, so a word that
     comes late does not close a program that ran a later one. */
  z.object({ type: z.literal('agent.release'), agentKey: Id, jobId: Id }),
  /* Hornhoof's answer to a tools.call, as its /mcp gave it: the HTTP status and the body, empty for a notification. */
  z.object({ type: z.literal('tools.answer'), agentKey: Id, ref: z.string().min(1).max(64), status: z.number().int().min(100).max(599), body: z.string().max(TOOLS_BODY_MAX) }),
  /* The step a check command of a tools.check runs in, open until the node says it ended or Hornhoof stops it with
     job.cancel; or, with none, the words its program gets for why it may not run now. */
  z.object({ type: z.literal('tools.checking'), agentKey: Id, ref: z.string().min(1).max(64), jobId: Id.nullable(), refused: z.string().max(500).optional() }),
  /* The company's open, paused, and blocked task numbers and the highest task number issued so far, for node disk care, and
     the company they are of, whose share of the machine's disk the node keeps apart (#2488). */
  z.object({ type: z.literal('tasks.open'), tasks: TaskStates.nullable(), companyId: Id.nullable().optional() }),
  /* The budget the machine's owner chose for the share of its disk a company takes, and the reserve of its computer's own
     disk, which is one for every company on it; the node keeps both in the machine's book (#2374). companyId: the company
     whose budget it is, which the node serves; left out, the company its node serves. A field left out stays as it is; null
     puts its default back: the budget of 20 GB, the reserve of a twentieth of the disk, at least 15 GB. */
  z.object({ type: z.literal('disk.budget'), companyId: Id.optional(), limitBytes: DiskBudgetBytes.nullable().optional(), hostReserveBytes: z.number().int().min(HOST_RESERVE_MIN_BYTES).max(Number.MAX_SAFE_INTEGER).nullable().optional() }),
  /* Look at the disk again now, as a person asked. */
  z.object({ type: z.literal('disk.measure') }),
]);
export type ServerMessage = z.infer<typeof ServerMessage>;

function parse<T>(schema: z.ZodType<T>, raw: string): T | null {
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return null;
  }
  const result = schema.safeParse(data);
  return result.success ? result.data : null;
}

export const parseNodeMessage = (raw: string): NodeMessage | null => parse(NodeMessage, raw);
export const parseServerMessage = (raw: string): ServerMessage | null => parse(ServerMessage, raw);
