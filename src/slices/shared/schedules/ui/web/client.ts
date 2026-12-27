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

export type UpdateScheduleParams = {
  enabled?: boolean;
  rebind?: boolean;
};

export function getSchedules(memberId: string, signal?: AbortSignal): Promise<SchedulesSnapshot> {
  return api(`${ENDPOINT}?memberId=${encodeURIComponent(memberId)}`, { signal });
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
