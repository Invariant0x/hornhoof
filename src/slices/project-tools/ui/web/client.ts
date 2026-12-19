import { api, apiWrite } from "#api";

const ROOT = "/api/workspace/project-tools";
const REQUEST_TIMEOUT_MS = 15_000;

const bounded = (signal?: AbortSignal, ms = REQUEST_TIMEOUT_MS): AbortSignal =>
  signal ? AbortSignal.any([signal, AbortSignal.timeout(ms)]) : AbortSignal.timeout(ms);

export type ToolKind = "tool" | "extension" | "dashboard";
export type Initiator = "captain" | "officer";
export type VersionStatus = "draft" | "tested" | "active" | "rejected" | "disabled" | "rolled_back";
export type SandboxMetric =
  | "completion_rate"
  | "status_counts"
  | "owner_workload"
  | "result_digest"
  | "blocked_items"
  | "subgoal_progress";

export type ToolSpec = {
  metric: SandboxMetric;
  filterStatus?: string;
  limit?: number;
};

export type TrialRow = { label: string; value: string };

export type TrialReport = {
  passed: boolean;
  checkedAt: number;
  summary: string;
  rows: TrialRow[];
  usedSources: string[];
  blockedSources: string[];
  totalTasks?: number;
  truncated?: boolean;
};

export type ToolVersion = {
  version: number;
  createdAt: number;
  createdBy: string;
  initiator: Initiator;
  purpose: string;
  inputs: string[];
  permissions: string[];
  verificationHint: string;
  spec: ToolSpec;
  status: VersionStatus;
  consentRequired: boolean;
  addedPermissions: string[];
  consentedAt?: number;
  consentedBy?: string;
  activatedAt?: number;
  rejectReason?: string;
  lastTrial?: TrialReport;
};

export type ToolEvent = {
  id: string;
  at: number;
  actor: string;
  kind: string;
  detail: string;
};

export type ProjectTool = {
  id: string;
  name: string;
  kind: ToolKind;
  activeVersion?: number | null;
  grantedPermissions: string[];
  versions: ToolVersion[];
  history: ToolEvent[];
  createdAt: number;
  updatedAt: number;
};

export type ProjectToolsState = {
  revision: number;
  paused?: boolean;
  tools: ProjectTool[];
};

export type SandboxSnapshot = {
  goalTitle: string;
  subgoals: string[];
  tasks: Array<{
    title: string;
    status: string;
    owners: string[];
    subgoal?: string;
    resultText?: string;
  }>;
  requestedExtraSources?: string[];
};

export type VersionDiff = {
  fromVersion: number;
  toVersion: number;
  purposeChanged: boolean;
  fromPurpose: string;
  toPurpose: string;
  addedInputs: string[];
  removedInputs: string[];
  addedPermissions: string[];
  removedPermissions: string[];
  specChanged: boolean;
  fromMetric: SandboxMetric;
  toMetric: SandboxMetric;
  fromStatus: VersionStatus;
  toStatus: VersionStatus;
};

export const fetchProjectTools = (signal?: AbortSignal) =>
  api<ProjectToolsState>(ROOT, { signal: bounded(signal) });

export const createProjectTool = (
  expectedRevision: number,
  input: {
    name: string;
    kind: ToolKind;
    initiator: Initiator;
    purpose: string;
    inputs: string[];
    permissions: string[];
    verificationHint: string;
    spec: ToolSpec;
  },
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(ROOT, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, ...input }),
    signal: bounded(signal),
  });

export const proposeToolVersion = (
  toolId: string,
  expectedRevision: number,
  input: {
    initiator: Initiator;
    purpose: string;
    inputs: string[];
    permissions: string[];
    verificationHint: string;
    spec: ToolSpec;
  },
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(`${ROOT}/${encodeURIComponent(toolId)}/versions`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, ...input }),
    signal: bounded(signal),
  });

export const runToolTrial = (
  toolId: string,
  version: number,
  expectedRevision: number,
  snapshot: SandboxSnapshot,
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool; trial: TrialReport }>(
    `${ROOT}/${encodeURIComponent(toolId)}/versions/${version}/trial`,
    {
      method: "POST",
      body: JSON.stringify({ expectedRevision, snapshot }),
      signal: bounded(signal),
    },
  );

export const activateToolVersion = (
  toolId: string,
  version: number,
  expectedRevision: number,
  consentGranted: boolean,
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(
    `${ROOT}/${encodeURIComponent(toolId)}/versions/${version}/activate`,
    {
      method: "POST",
      body: JSON.stringify({ expectedRevision, consentGranted }),
      signal: bounded(signal),
    },
  );

export const rejectToolVersion = (
  toolId: string,
  version: number,
  expectedRevision: number,
  reason?: string,
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(
    `${ROOT}/${encodeURIComponent(toolId)}/versions/${version}/reject`,
    {
      method: "POST",
      body: JSON.stringify({ expectedRevision, reason }),
      signal: bounded(signal),
    },
  );

export const disableProjectTool = (
  toolId: string,
  expectedRevision: number,
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(`${ROOT}/${encodeURIComponent(toolId)}/disable`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision }),
    signal: bounded(signal),
  });

export const rollbackProjectTool = (
  toolId: string,
  expectedRevision: number,
  targetVersion: number,
  signal?: AbortSignal,
) =>
  apiWrite<{ revision: number; tool: ProjectTool }>(`${ROOT}/${encodeURIComponent(toolId)}/rollback`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, targetVersion }),
    signal: bounded(signal),
  });

export const compareToolVersions = (
  toolId: string,
  from: number,
  to: number,
  signal?: AbortSignal,
) =>
  api<VersionDiff>(`${ROOT}/${encodeURIComponent(toolId)}/compare?from=${from}&to=${to}`, {
    signal: bounded(signal),
  });
