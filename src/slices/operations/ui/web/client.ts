import { api } from "#api";

export const DEFAULT_ENDPOINT = "/api/workspace/operations";

export type SignalSource =
  | "agent"
  | "terminal"
  | "subscription"
  | "machine"
  | "phone"
  | "queue"
  | "test";

export type SignalState =
  | "waiting"
  | "working"
  | "progress"
  | "finished"
  | "cancelled"
  | "offline"
  | "timeout"
  | "sign_in"
  | "limit"
  | "failure"
  | "update_prompt"
  | "recovered";

export type IssueKind =
  | "agent_silent"
  | "agent_timeout"
  | "agent_failure"
  | "agent_offline"
  | "test_stuck"
  | "test_failed"
  | "terminal_closed"
  | "terminal_error"
  | "machine_offline"
  | "machine_error"
  | "phone_offline"
  | "phone_error"
  | "subscription_unavailable"
  | "subscription_limit"
  | "sign_in_required"
  | "update_prompt"
  | "queue_blocked";

export type IssueStatus = "active" | "recovered";

export type RecoveryStatus = "unverified" | "manual_required" | "verified";

export type RecoveryAction =
  | "inspect_and_nudge"
  | "reopen_terminal"
  | "restore_machine"
  | "check_phone"
  | "review_subscription"
  | "confirm_prompt"
  | "sign_in"
  | "inspect_test"
  | "inspect_queue"
  | "escalate_to_owner";

export type EscalationLevel = "operator" | "manager" | "owner";

export type WatchStatus = "not_hired" | "idle" | "ok" | "attention" | "escalated";

export type Recovery = {
  status: RecoveryStatus;
  action: RecoveryAction;
  autoAllowed: boolean;
  paidRepeatBlocked: boolean;
  manualRequired: boolean;
  verifiedAt?: number;
};

export type Escalation = {
  level: EscalationLevel;
  step: number;
  target: string;
};

export type Issue = {
  id: string;
  kind: IssueKind;
  source: SignalSource;
  subject: string;
  state: SignalState;
  status: IssueStatus;
  since: number;
  firstSeenAt: number;
  lastSeenAt: number;
  lastFaultAt: number;
  lastConfirmedProgress?: number;
  occurrences: number;
  observationLost: boolean;
  taskIds: string[];
  recovery: Recovery;
  escalation: Escalation;
};

export type Watch = {
  hired: boolean;
  operatorId?: string;
  status: WatchStatus;
  timeoutMs: number;
  lastCheck?: number;
  nextCheck?: number;
  lastConfirmedProgress?: number;
  issues: Issue[];
  history: Issue[];
};

export type WatchOptions = {
  endpoint?: string;
  memberId?: string;
};

const SOURCES = new Set<SignalSource>([
  "agent",
  "terminal",
  "subscription",
  "machine",
  "phone",
  "queue",
  "test",
]);
const STATES = new Set<SignalState>([
  "waiting",
  "working",
  "progress",
  "finished",
  "cancelled",
  "offline",
  "timeout",
  "sign_in",
  "limit",
  "failure",
  "update_prompt",
  "recovered",
]);
const KINDS = new Set<IssueKind>([
  "agent_silent",
  "agent_timeout",
  "agent_failure",
  "agent_offline",
  "test_stuck",
  "test_failed",
  "terminal_closed",
  "terminal_error",
  "machine_offline",
  "machine_error",
  "phone_offline",
  "phone_error",
  "subscription_unavailable",
  "subscription_limit",
  "sign_in_required",
  "update_prompt",
  "queue_blocked",
]);
const ISSUE_STATUSES = new Set<IssueStatus>(["active", "recovered"]);
const RECOVERY_STATUSES = new Set<RecoveryStatus>(["unverified", "manual_required", "verified"]);
const RECOVERY_ACTIONS = new Set<RecoveryAction>([
  "inspect_and_nudge",
  "reopen_terminal",
  "restore_machine",
  "check_phone",
  "review_subscription",
  "confirm_prompt",
  "sign_in",
  "inspect_test",
  "inspect_queue",
  "escalate_to_owner",
]);
const ESCALATION_LEVELS = new Set<EscalationLevel>(["operator", "manager", "owner"]);
const WATCH_STATUSES = new Set<WatchStatus>(["not_hired", "idle", "ok", "attention", "escalated"]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function asString(value: unknown, field: string): string {
  if (typeof value !== "string" || !value) throw new Error(`Invalid field: ${field}`);
  return value;
}

function asNumber(value: unknown, field: string): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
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

function parseIssue(raw: unknown): Issue {
  if (!isRecord(raw)) throw new Error("Invalid issue");
  if (!isRecord(raw.recovery) || !isRecord(raw.escalation)) {
    throw new Error("Invalid issue metadata");
  }
  const taskIds = Array.isArray(raw.taskIds)
    ? raw.taskIds.filter((t): t is string => typeof t === "string" && t.length > 0)
    : [];

  return {
    id: asString(raw.id, "id"),
    kind: asEnum(raw.kind, KINDS, "kind"),
    source: asEnum(raw.source, SOURCES, "source"),
    subject: asString(raw.subject, "subject"),
    state: asEnum(raw.state, STATES, "state"),
    status: asEnum(raw.status, ISSUE_STATUSES, "status"),
    since: asNumber(raw.since, "since"),
    firstSeenAt: asNumber(raw.firstSeenAt, "firstSeenAt"),
    lastSeenAt: asNumber(raw.lastSeenAt, "lastSeenAt"),
    lastFaultAt: asNumber(raw.lastFaultAt ?? raw.lastSeenAt, "lastFaultAt"),
    lastConfirmedProgress: asOptionalNumber(raw.lastConfirmedProgress, "lastConfirmedProgress"),
    occurrences: asNumber(raw.occurrences, "occurrences"),
    observationLost: Boolean(raw.observationLost),
    taskIds,
    recovery: {
      status: asEnum(raw.recovery.status, RECOVERY_STATUSES, "recovery.status"),
      action: asEnum(raw.recovery.action, RECOVERY_ACTIONS, "recovery.action"),
      autoAllowed: Boolean(raw.recovery.autoAllowed),
      paidRepeatBlocked: Boolean(raw.recovery.paidRepeatBlocked),
      manualRequired: Boolean(raw.recovery.manualRequired),
      verifiedAt: asOptionalNumber(raw.recovery.verifiedAt, "recovery.verifiedAt"),
    },
    escalation: {
      level: asEnum(raw.escalation.level, ESCALATION_LEVELS, "escalation.level"),
      step: asNumber(raw.escalation.step, "escalation.step"),
      target: asString(raw.escalation.target, "escalation.target"),
    },
  };
}

export function parseWatch(raw: unknown): Watch {
  if (!isRecord(raw) || !Array.isArray(raw.issues)) {
    throw new Error("Invalid operations report");
  }
  const operatorId =
    typeof raw.operatorId === "string" && raw.operatorId.length > 0 ? raw.operatorId : undefined;
  const hired = typeof raw.hired === "boolean" ? raw.hired : Boolean(operatorId);
  const status =
    raw.status !== undefined
      ? asEnum(raw.status, WATCH_STATUSES, "status")
      : operatorId
        ? raw.issues.length > 0
          ? "attention"
          : "ok"
        : "not_hired";
  const timeoutMs = asOptionalNumber(raw.timeoutMs, "timeoutMs") ?? 600_000;
  const history = Array.isArray(raw.history) ? raw.history.map(parseIssue) : [];

  return {
    hired,
    operatorId,
    status,
    timeoutMs,
    lastCheck: asOptionalNumber(raw.lastCheck, "lastCheck"),
    nextCheck: asOptionalNumber(raw.nextCheck, "nextCheck"),
    lastConfirmedProgress: asOptionalNumber(raw.lastConfirmedProgress, "lastConfirmedProgress"),
    issues: raw.issues.map(parseIssue),
    history,
  };
}

function buildUrl(endpoint: string, memberId?: string): string {
  if (!memberId) return endpoint;
  return `${endpoint}?memberId=${encodeURIComponent(memberId)}`;
}

export async function getWatch(
  signal?: AbortSignal,
  options: WatchOptions = {},
): Promise<Watch> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const data = await api<unknown>(buildUrl(endpoint, options.memberId), { signal });
  return parseWatch(data);
}

export async function checkWatch(
  signal?: AbortSignal,
  options: WatchOptions = {},
): Promise<Watch> {
  const endpoint = options.endpoint ?? DEFAULT_ENDPOINT;
  const body = options.memberId ? JSON.stringify({ memberId: options.memberId }) : undefined;
  const data = await api<unknown>(`${endpoint}/check`, {
    method: "POST",
    body,
    signal,
  });
  return parseWatch(data);
}
