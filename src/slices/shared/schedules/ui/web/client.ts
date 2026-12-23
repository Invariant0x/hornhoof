import { api, buildUrl, fields, isRecord, type TextRule } from "#api";

export const DEFAULT_ENDPOINT = "/api/shared/schedules";


export type HoldReason = "profile_changed" | "agent_excluded" | "unrecognized";

/** Where the letter of the last run stands in the mailbox; `not_sent`: none was made. */
export type LetterState = "pending" | "completed" | "absent" | "not_sent";

export type SchedulePlan = {
  id: string;
  agentId: string;
  order: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
  enabled: boolean;
  workerConnected: boolean;
  profileChanged: boolean;
  createdAtMs: number;
  updatedAtMs: number;
  nextDueAtMs: number;
  lastRunAtMs?: number;
  lastLetter?: LetterState;
  holdReason?: HoldReason;
  createdByActor?: string;
};

export type ScheduleTaskResult = SchedulePlan & {
  deduplicated: boolean;
};

export type StaffMember = {
  id: string;
  name: string;
  role: string;
};

export type SchedulesSnapshot = {
  paused: boolean;
  workerConnected: boolean;
  canManage: boolean;
  serverNowMs: number;
  staff: StaffMember[];
  plans: SchedulePlan[];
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
};

export type RequestOptions = {
  endpoint?: string;
  signal?: AbortSignal;
};

const HOLD_REASONS = new Set<HoldReason>(["profile_changed", "agent_excluded"]);
const LETTER_STATES = new Set<LetterState>(["pending", "completed", "absent", "not_sent"]);

/** An order, a role or a summary may be empty; ids and names may not. */
const MAY_BE_EMPTY: TextRule = { empty: true };

export function parsePlan(raw: unknown): SchedulePlan {
  if (!isRecord(raw)) throw new Error("Invalid schedule plan");
  return {
    id: fields.text(raw.id, "id"),
    agentId: fields.text(raw.agentId, "agentId"),
    order: fields.text(raw.order, "order", MAY_BE_EMPTY),
    minutes: fields.optionalNumber(raw.minutes, "minutes"),
    at: fields.optionalText(raw.at, "at", MAY_BE_EMPTY),
    timeZone: fields.optionalText(raw.timeZone, "timeZone", MAY_BE_EMPTY),
    enabled: Boolean(raw.enabled),
    workerConnected: Boolean(raw.workerConnected),
    profileChanged: Boolean(raw.profileChanged),
    createdAtMs: fields.number(raw.createdAtMs, "createdAtMs"),
    updatedAtMs: fields.number(raw.updatedAtMs, "updatedAtMs"),
    nextDueAtMs: fields.number(raw.nextDueAtMs, "nextDueAtMs"),
    lastRunAtMs: fields.optionalNumber(raw.lastRunAtMs, "lastRunAtMs"),
    lastLetter: typeof raw.lastLetter === "string" && LETTER_STATES.has(raw.lastLetter as LetterState)
      ? (raw.lastLetter as LetterState)
      : undefined,
    holdReason: raw.holdReason == null
      ? undefined
      : asKnownOr(raw.holdReason, HOLD_REASONS, "unrecognized", "holdReason"),
    createdByActor: fields.optionalText(raw.createdByActor, "createdByActor", MAY_BE_EMPTY),
  };
}

/** A string a newer server added becomes `fallback` (an unrecognized hold), so the list stays; a non-string is still an error. */
function asKnownOr<T extends string>(value: unknown, allowed: ReadonlySet<T>, fallback: T, field: string): T {
  if (typeof value !== "string") throw new Error(`Invalid enum: ${field}`);
  return allowed.has(value as T) ? (value as T) : fallback;
}

function parseStaff(raw: unknown): StaffMember {
  if (!isRecord(raw)) throw new Error("Invalid staff member");
  return {
    id: fields.text(raw.id, "id"),
    name: fields.text(raw.name, "name"),
    role: fields.text(raw.role, "role", MAY_BE_EMPTY),
  };
}

export function parseSnapshot(raw: unknown): SchedulesSnapshot {
  if (!isRecord(raw) || !Array.isArray(raw.plans)) {
    throw new Error("Invalid schedules snapshot");
  }
  const staff = Array.isArray(raw.staff) ? raw.staff.map(parseStaff) : [];
  return {
    paused: Boolean(raw.paused),
    workerConnected: Boolean(raw.workerConnected),
    canManage: Boolean(raw.canManage),
    serverNowMs: fields.number(raw.serverNowMs, "serverNowMs"),
    staff,
    plans: raw.plans.map(parsePlan),
  };
}

export async function getSchedules(
  signal?: AbortSignal,
  options: { endpoint?: string; memberId?: string } = {},
): Promise<SchedulesSnapshot> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const data = await api<unknown>(buildUrl(endpoint, options.memberId), { signal });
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
