import { api, buildUrl, fields, isRecord, type TextRule } from "#api";

const ENDPOINT = "/api/shared/schedules";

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
  once?: boolean;
  enabled: boolean;
  workerConnected: boolean;
  profileChanged: boolean;
  nextDueAtMs: number;
  lastRunAtMs?: number;
  lastLetter?: LetterState;
  holdReason?: HoldReason;
};

export type SchedulesSnapshot = {
  paused: boolean;
  workerConnected: boolean;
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
  once?: boolean;
};

export type UpdateScheduleParams = {
  enabled?: boolean;
  rebind?: boolean;
};

const HOLD_REASONS = new Set<HoldReason>(["profile_changed", "agent_excluded"]);
const LETTER_STATES = new Set<LetterState>(["pending", "completed", "absent", "not_sent"]);

/** An order may be empty; ids and names may not. */
const MAY_BE_EMPTY: TextRule = { empty: true };

function parsePlan(raw: unknown): SchedulePlan {
  if (!isRecord(raw)) throw new Error("Invalid schedule plan");
  return {
    id: fields.text(raw.id, "id"),
    agentId: fields.text(raw.agentId, "agentId"),
    order: fields.text(raw.order, "order", MAY_BE_EMPTY),
    minutes: fields.optionalNumber(raw.minutes, "minutes"),
    at: fields.optionalText(raw.at, "at", MAY_BE_EMPTY),
    timeZone: fields.optionalText(raw.timeZone, "timeZone", MAY_BE_EMPTY),
    once: raw.once === true,
    enabled: Boolean(raw.enabled),
    workerConnected: Boolean(raw.workerConnected),
    profileChanged: Boolean(raw.profileChanged),
    nextDueAtMs: fields.number(raw.nextDueAtMs, "nextDueAtMs"),
    lastRunAtMs: fields.optionalNumber(raw.lastRunAtMs, "lastRunAtMs"),
    lastLetter: typeof raw.lastLetter === "string" && LETTER_STATES.has(raw.lastLetter as LetterState)
      ? (raw.lastLetter as LetterState)
      : undefined,
    holdReason: raw.holdReason == null
      ? undefined
      : asKnownOr(raw.holdReason, HOLD_REASONS, "unrecognized", "holdReason"),
  };
}

/** A string a newer server added becomes `fallback` (an unrecognized hold), so the list stays; a non-string is still an error. */
function asKnownOr<T extends string>(value: unknown, allowed: ReadonlySet<T>, fallback: T, field: string): T {
  if (typeof value !== "string") throw new Error(`Invalid enum: ${field}`);
  return allowed.has(value as T) ? (value as T) : fallback;
}

export function parseSnapshot(raw: unknown): SchedulesSnapshot {
  if (!isRecord(raw) || !Array.isArray(raw.plans)) {
    throw new Error("Invalid schedules snapshot");
  }
  return {
    paused: Boolean(raw.paused),
    workerConnected: Boolean(raw.workerConnected),
    plans: raw.plans.map(parsePlan),
  };
}

export async function getSchedules(memberId: string, signal?: AbortSignal): Promise<SchedulesSnapshot> {
  return parseSnapshot(await api<unknown>(buildUrl(ENDPOINT, memberId), { signal }));
}

/** A new plan and a repeat of an already answered request come back the same way; `JSON` leaves out what is not set. */
async function postPlan(url: string, params: ScheduleTaskParams | ScheduleIntentParams): Promise<SchedulePlan> {
  return parsePlan(await api<unknown>(url, { method: "POST", body: JSON.stringify(params) }));
}

export function scheduleTask(params: ScheduleTaskParams): Promise<SchedulePlan> {
  return postPlan(ENDPOINT, params);
}

export function proposeScheduleIntent(params: ScheduleIntentParams): Promise<SchedulePlan> {
  return postPlan(`${ENDPOINT}/intent`, params);
}

export async function updateSchedule(id: string, patch: UpdateScheduleParams): Promise<SchedulePlan> {
  const data = await api<unknown>(`${ENDPOINT}/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
  return parsePlan(data);
}

export async function deleteSchedule(id: string): Promise<void> {
  await api<void>(`${ENDPOINT}/${encodeURIComponent(id)}`, { method: "DELETE" });
}
