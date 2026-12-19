import { api } from "#api";

export const DEFAULT_ENDPOINT = "/api/workspace/schedules";

export type PlanKind = "task" | "ops_watch";

export type HoldReason = "profile_changed" | "ambiguous_failure" | "skill_removed" | "agent_excluded";

export type RunOutcome =
  | "succeeded"
  | "offline"
  | "blocked_auth"
  | "blocked_limit"
  | "busy"
  | "profile_changed"
  | "paused"
  | "unknown_completion"
  | "interrupted_restart"
  | "skipped_late"
  | "skill_removed"
  | "agent_excluded";

export type SchedulePlan = {
  id: string;
  agentId: string;
  kind: PlanKind;
  order: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
  enabled: boolean;
  autoManaged: boolean;
  running: boolean;
  workerConnected: boolean;
  profileChanged: boolean;
  createdAtMs: number;
  updatedAtMs: number;
  nextDueAtMs: number;
  lastRunAtMs?: number;
  lastOutcome?: RunOutcome;
  lastSummary?: string;
  holdReason?: HoldReason;
  createdByActor?: string;
};

export type ScheduleTaskResult = SchedulePlan & {
  deduplicated: boolean;
};

export type JournalEntry = {
  id: string;
  planId: string;
  agentId: string;
  kind: PlanKind;
  startedAtMs: number;
  finishedAtMs: number;
  outcome: RunOutcome;
  ambiguous: boolean;
  paidRetryBlocked: boolean;
  summary?: string;
};

export type StaffMember = {
  id: string;
  name: string;
  role: string;
  hasOpsWatch: boolean;
};

export type SchedulesSnapshot = {
  paused: boolean;
  workerConnected: boolean;
  canManage: boolean;
  serverNowMs: number;
  staff: StaffMember[];
  plans: SchedulePlan[];
  journal: JournalEntry[];
};

export type ScheduleTaskParams = {
  agentId: string;
  order: string;
  requestId: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
};

export type ScheduleIntentParams = {
  requestId: string;
  actorId: string;
  targetAgentId?: string;
  userInstruction: string;
  order: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
};

export type UpdateScheduleParams = {
  enabled?: boolean;
  order?: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
  rebind?: boolean;
  clearHold?: boolean;
};

export type RequestOptions = {
  endpoint?: string;
  signal?: AbortSignal;
};

const PLAN_KINDS = new Set<PlanKind>(["task", "ops_watch"]);
const HOLD_REASONS = new Set<HoldReason>(["profile_changed", "ambiguous_failure", "skill_removed", "agent_excluded"]);
const RUN_OUTCOMES = new Set<RunOutcome>([
  "succeeded",
  "offline",
  "blocked_auth",
  "blocked_limit",
  "busy",
  "profile_changed",
  "paused",
  "unknown_completion",
  "interrupted_restart",
  "skipped_late",
  "skill_removed",
  "agent_excluded",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function asNonEmptyString(value: unknown, field: string): string {
  if (typeof value !== "string" || !value) throw new Error(`Invalid field: ${field}`);
  return value;
}

function asString(value: unknown, field: string): string {
  if (typeof value !== "string") throw new Error(`Invalid field: ${field}`);
  return value;
}

function asOptionalString(value: unknown, field: string): string | undefined {
  if (value === undefined || value === null) return undefined;
  return asString(value, field);
}

function asNumber(value: unknown, field: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`Invalid number: ${field}`);
  }
  return value;
}

function asOptionalNumber(value: unknown, field: string): number | undefined {
  if (value === undefined || value === null) return undefined;
  return asNumber(value, field);
}

function asEnum<T extends string>(value: unknown, allowed: ReadonlySet<T>, field: string): T {
  if (typeof value !== "string" || !allowed.has(value as T)) {
    throw new Error(`Invalid enum: ${field}`);
  }
  return value as T;
}

export function parsePlan(raw: unknown): SchedulePlan {
  if (!isRecord(raw)) throw new Error("Invalid schedule plan");
  return {
    id: asNonEmptyString(raw.id, "id"),
    agentId: asNonEmptyString(raw.agentId, "agentId"),
    kind: asEnum(raw.kind, PLAN_KINDS, "kind"),
    order: asString(raw.order, "order"),
    minutes: asOptionalNumber(raw.minutes, "minutes"),
    at: asOptionalString(raw.at, "at"),
    timeZone: asOptionalString(raw.timeZone, "timeZone"),
    enabled: Boolean(raw.enabled),
    autoManaged: Boolean(raw.autoManaged),
    running: Boolean(raw.running),
    workerConnected: Boolean(raw.workerConnected),
    profileChanged: Boolean(raw.profileChanged),
    createdAtMs: asNumber(raw.createdAtMs, "createdAtMs"),
    updatedAtMs: asNumber(raw.updatedAtMs, "updatedAtMs"),
    nextDueAtMs: asNumber(raw.nextDueAtMs, "nextDueAtMs"),
    lastRunAtMs: asOptionalNumber(raw.lastRunAtMs, "lastRunAtMs"),
    lastOutcome:
      raw.lastOutcome !== undefined && raw.lastOutcome !== null
        ? asEnum(raw.lastOutcome, RUN_OUTCOMES, "lastOutcome")
        : undefined,
    lastSummary: asOptionalString(raw.lastSummary, "lastSummary"),
    holdReason:
      raw.holdReason !== undefined && raw.holdReason !== null
        ? asEnum(raw.holdReason, HOLD_REASONS, "holdReason")
        : undefined,
    createdByActor: asOptionalString(raw.createdByActor, "createdByActor"),
  };
}

export function parseJournalEntry(raw: unknown): JournalEntry {
  if (!isRecord(raw)) throw new Error("Invalid journal entry");
  return {
    id: asNonEmptyString(raw.id, "id"),
    planId: asNonEmptyString(raw.planId, "planId"),
    agentId: asNonEmptyString(raw.agentId, "agentId"),
    kind: asEnum(raw.kind, PLAN_KINDS, "kind"),
    startedAtMs: asNumber(raw.startedAtMs, "startedAtMs"),
    finishedAtMs: asNumber(raw.finishedAtMs, "finishedAtMs"),
    outcome: asEnum(raw.outcome, RUN_OUTCOMES, "outcome"),
    ambiguous: Boolean(raw.ambiguous),
    paidRetryBlocked: Boolean(raw.paidRetryBlocked),
    summary: asOptionalString(raw.summary, "summary"),
  };
}

function parseStaff(raw: unknown): StaffMember {
  if (!isRecord(raw)) throw new Error("Invalid staff member");
  return {
    id: asNonEmptyString(raw.id, "id"),
    name: asNonEmptyString(raw.name, "name"),
    role: asString(raw.role, "role"),
    hasOpsWatch: Boolean(raw.hasOpsWatch),
  };
}

export function parseSnapshot(raw: unknown): SchedulesSnapshot {
  if (!isRecord(raw) || !Array.isArray(raw.plans) || !Array.isArray(raw.journal)) {
    throw new Error("Invalid schedules snapshot");
  }
  const staff = Array.isArray(raw.staff) ? raw.staff.map(parseStaff) : [];
  return {
    paused: Boolean(raw.paused),
    workerConnected: Boolean(raw.workerConnected),
    canManage: Boolean(raw.canManage),
    serverNowMs: asNumber(raw.serverNowMs, "serverNowMs"),
    staff,
    plans: raw.plans.map(parsePlan),
    journal: raw.journal.map(parseJournalEntry),
  };
}

function buildListUrl(endpoint: string, memberId?: string): string {
  if (!memberId) return endpoint;
  return `${endpoint}?memberId=${encodeURIComponent(memberId)}`;
}

export async function getSchedules(
  signal?: AbortSignal,
  options: { endpoint?: string; memberId?: string } = {},
): Promise<SchedulesSnapshot> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const data = await api<unknown>(buildListUrl(endpoint, options.memberId), { signal });
  return parseSnapshot(data);
}

export async function scheduleTask(
  params: ScheduleTaskParams,
  options: RequestOptions = {},
): Promise<ScheduleTaskResult> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const payload: Record<string, unknown> = {
    agentId: params.agentId,
    order: params.order,
    requestId: params.requestId,
  };
  if (params.minutes !== undefined) payload.minutes = params.minutes;
  if (params.at !== undefined) payload.at = params.at;
  if (params.timeZone !== undefined) payload.timeZone = params.timeZone;

  const data = await api<unknown>(endpoint, {
    method: "POST",
    body: JSON.stringify(payload),
    signal: options.signal,
  });
  const plan = parsePlan(data);
  const deduplicated = isRecord(data) ? Boolean(data.deduplicated) : false;
  return { ...plan, deduplicated };
}

export async function proposeScheduleIntent(
  params: ScheduleIntentParams,
  options: RequestOptions = {},
): Promise<ScheduleTaskResult> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const payload: Record<string, unknown> = {
    requestId: params.requestId,
    actorId: params.actorId,
    userInstruction: params.userInstruction,
    order: params.order,
  };
  if (params.targetAgentId !== undefined) payload.targetAgentId = params.targetAgentId;
  if (params.minutes !== undefined) payload.minutes = params.minutes;
  if (params.at !== undefined) payload.at = params.at;
  if (params.timeZone !== undefined) payload.timeZone = params.timeZone;

  const data = await api<unknown>(`${endpoint}/intent`, {
    method: "POST",
    body: JSON.stringify(payload),
    signal: options.signal,
  });
  const plan = parsePlan(data);
  const deduplicated = isRecord(data) ? Boolean(data.deduplicated) : false;
  return { ...plan, deduplicated };
}

export async function updateSchedule(
  id: string,
  patch: UpdateScheduleParams,
  options: RequestOptions = {},
): Promise<SchedulePlan> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const data = await api<unknown>(`${endpoint}/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
    signal: options.signal,
  });
  return parsePlan(data);
}

export async function deleteSchedule(id: string, options: RequestOptions = {}): Promise<void> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  await api<void>(`${endpoint}/${encodeURIComponent(id)}`, {
    method: "DELETE",
    signal: options.signal,
  });
}
