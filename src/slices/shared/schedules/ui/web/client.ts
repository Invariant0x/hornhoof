import { api } from "#api";

const ENDPOINT = "/api/shared/schedules";

export function browserZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

export type HoldReason = "profile_changed" | "agent_excluded";

/** Where the letter of the last run stands in the mailbox; `not_sent`: none was made. */
export type LetterState = "pending" | "completed" | "not_sent";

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

/** A timer the agent set by its core's own tools; `dueAt` is in seconds, and there is none while it waits for an event. */
export type OwnTimer = {
  agentId: string;
  id: string;
  text: string;
  dueAt?: number;
  schedule?: { kind: "once" | "daily" | "interval"; local_time?: string; timezone?: string; every_seconds?: number };
};

export type SchedulesSnapshot = {
  workerConnected: boolean;
  plans: SchedulePlan[];
  own?: OwnTimer[];
  /** The agents whose core did not answer now. */
  unread?: string[];
};

export type ScheduleTaskParams = {
  agentId: string;
  order: string;
  requestId: string;
  minutes?: number;
  at?: string;
  timeZone?: string;
};

export type UpdateScheduleParams = {
  enabled?: boolean;
  rebind?: boolean;
};

/** One member's schedules; without a member everybody's, and then the timers in the agents' cores too. */
export function getSchedules(memberId?: string, signal?: AbortSignal): Promise<SchedulesSnapshot> {
  return api(memberId ? `${ENDPOINT}?memberId=${encodeURIComponent(memberId)}` : ENDPOINT, { signal });
}

export function scheduleTask(params: ScheduleTaskParams): Promise<SchedulePlan> {
  return api(ENDPOINT, { method: "POST", body: JSON.stringify(params) });
}

export function updateSchedule(id: string, patch: UpdateScheduleParams): Promise<SchedulePlan> {
  return api(`${ENDPOINT}/${encodeURIComponent(id)}`, { method: "PATCH", body: JSON.stringify(patch) });
}

export function deleteSchedule(id: string): Promise<void> {
  return api(`${ENDPOINT}/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export function deleteOwn(agentId: string, id: string): Promise<void> {
  return api(`${ENDPOINT}/own/${encodeURIComponent(agentId)}/${encodeURIComponent(id)}`, { method: "DELETE" });
}
