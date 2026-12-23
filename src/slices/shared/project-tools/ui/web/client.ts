import { api, apiWrite, bounded } from "#api";

const ROOT = "/api/shared/project-tools";
const REQUEST_TIMEOUT_MS = 15_000;
/** A trial and a run execute the module, so they wait longer. */
const RUN_TIMEOUT_MS = 30_000;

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
  rawOutput?: unknown;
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
  spec?: ToolSpec;
  sourceFile?: string;
  sourceBytes?: number;
  sourceSha256?: string;
  requestId?: string;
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
  disabledAt?: number;
  lastGoodResult?: TrialReport;
  lastRunError?: string;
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
  fromMetric?: SandboxMetric;
  toMetric?: SandboxMetric;
  fromStatus: VersionStatus;
  toStatus: VersionStatus;
  sourceChanged?: boolean;
  fromSourceBytes?: number;
  toSourceBytes?: number;
  fromSourceSha256?: string;
  toSourceSha256?: string;
  fromSource?: string;
  toSource?: string;
};

export type VersionSource = {
  toolId: string;
  version: number;
  source: string;
  bytes: number;
  sha256: string;
};

export type ProposeVersionPayload = {
  initiator: Initiator;
  purpose: string;
  inputs: string[];
  permissions: string[];
  verificationHint: string;
  spec?: ToolSpec;
  source?: string;
  requestId?: string;
};

export type CreateToolPayload = ProposeVersionPayload & { name: string; kind: ToolKind };

type Changed = { revision: number; tool: ProjectTool };
type Tried = Changed & { trial: TrialReport };

const toolPath = (toolId: string, rest: string) => `${ROOT}/${encodeURIComponent(toolId)}${rest}`;

const read = <T>(path: string, signal?: AbortSignal) =>
  api<T>(path, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });

const post = <T = Changed>(path: string, body: object, signal?: AbortSignal, ms = REQUEST_TIMEOUT_MS) =>
  apiWrite<T>(path, { method: "POST", body: JSON.stringify(body), signal: bounded(signal, ms) });

export const fetchProjectTools = (signal?: AbortSignal) => read<ProjectToolsState>(ROOT, signal);

export const createProjectTool = (
  expectedRevision: number,
  input: CreateToolPayload,
  signal?: AbortSignal,
) => post(ROOT, { expectedRevision, ...input }, signal);

export const proposeToolVersion = (
  toolId: string,
  expectedRevision: number,
  input: ProposeVersionPayload,
  signal?: AbortSignal,
) => post(toolPath(toolId, "/versions"), { expectedRevision, ...input }, signal);

export const runToolTrial = (
  toolId: string,
  version: number,
  expectedRevision: number,
  snapshot: SandboxSnapshot,
  signal?: AbortSignal,
) =>
  post<Tried>(toolPath(toolId, `/versions/${version}/trial`), { expectedRevision, snapshot }, signal, RUN_TIMEOUT_MS);

export const runActiveProjectTool = (
  toolId: string,
  expectedRevision: number,
  snapshot: SandboxSnapshot,
  signal?: AbortSignal,
) => post<Tried>(toolPath(toolId, "/run"), { expectedRevision, snapshot }, signal, RUN_TIMEOUT_MS);

export const activateToolVersion = (
  toolId: string,
  version: number,
  expectedRevision: number,
  consentGranted: boolean,
  signal?: AbortSignal,
) => post(toolPath(toolId, `/versions/${version}/activate`), { expectedRevision, consentGranted }, signal);

export const rejectToolVersion = (
  toolId: string,
  version: number,
  expectedRevision: number,
  reason?: string,
  signal?: AbortSignal,
) => post(toolPath(toolId, `/versions/${version}/reject`), { expectedRevision, reason }, signal);

export const disableProjectTool = (toolId: string, expectedRevision: number, signal?: AbortSignal) =>
  post(toolPath(toolId, "/disable"), { expectedRevision }, signal);

export const rollbackProjectTool = (
  toolId: string,
  expectedRevision: number,
  targetVersion: number,
  signal?: AbortSignal,
) => post(toolPath(toolId, "/rollback"), { expectedRevision, targetVersion }, signal);

export const fetchVersionSource = (toolId: string, version: number, signal?: AbortSignal) =>
  read<VersionSource>(toolPath(toolId, `/versions/${version}/source`), signal);

export const compareToolVersions = (toolId: string, from: number, to: number, signal?: AbortSignal) =>
  read<VersionDiff>(toolPath(toolId, `/compare?from=${from}&to=${to}`), signal);
