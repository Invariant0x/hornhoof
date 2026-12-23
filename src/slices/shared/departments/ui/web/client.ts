import { api, apiWrite, bounded } from "#api";

export const DEFAULT_ENDPOINT = "/api/shared/departments";
const REQUEST_TIMEOUT_MS = 15_000;


export type ResourceMode = "shared" | "dedicated";
export type WorkstationState = "active" | "lost";
export type OrderStatus = "queued" | "running" | "waiting_reassignment" | "done" | "cancelled";

export type DepartmentPermissions = {
  canExecute: boolean;
  canAssign: boolean;
  allowExternal: boolean;
  scopes: string[];
};

export type DepartmentOrder = {
  id: string;
  title: string;
  detail: string;
  assigneeId?: string;
  conflictGroup?: string;
  incompatibleWith: string[];
  status: OrderStatus;
  result?: string;
  createdAt: number;
  updatedAt: number;
};

export type DepartmentEventMeta = {
  departmentName?: string;
  orderTitle?: string;
  memberId?: string;
  fromMemberId?: string;
  toMemberId?: string;
  resourceMode?: ResourceMode;
  count?: number;
  repositoryName?: string;
  branch?: string;
};

export type DepartmentEvent = {
  id: string;
  kind: string;
  actor: string;
  at: number;
  detail: string;
  meta?: DepartmentEventMeta;
};

/** F55→F07: a repository tasks of the department may be given. An address only, never a secret. */
export type DepartmentRepository = {
  id: string;
  name: string;
  url: string;
  branch: string;
  folder: string;
  /** F07: how the project is checked; all three or none (an image by digest, an argv, seconds). Not secrets. */
  checkImage?: string;
  checkCommand?: string[];
  checkTimeoutSec?: number;
  createdAt: number;
  updatedAt: number;
};

export type Department = {
  id: string;
  name: string;
  purpose: string;
  leadId?: string;
  resourceMode: ResourceMode;
  workstationState: WorkstationState;
  permissions: DepartmentPermissions;
  queue: DepartmentOrder[];
  /** Absent in answers of servers older than F55→F07. */
  repositories?: DepartmentRepository[];
  history: DepartmentEvent[];
  createdAt: number;
  updatedAt: number;
};

export type DepartmentsState = {
  revision: number;
  paused: boolean;
  departments: Department[];
};

export type OrderDraft = {
  title: string;
  detail?: string;
  assigneeId?: string;
  conflictGroup?: string;
  incompatibleWith?: string[];
};

export type DepartmentDraft = {
  name: string;
  purpose?: string;
  leadId?: string;
  resourceMode?: ResourceMode;
  permissions?: Partial<DepartmentPermissions>;
  firstOrder?: OrderDraft;
  /** A repeated creation: a department of this name that exists is answered untouched (`created: false`). */
  reuse?: boolean;
};

export function fetchDepartments(
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<DepartmentsState> {
  return api<DepartmentsState>(endpoint, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });
}

export function createDepartment(
  expectedRevision: number,
  department: DepartmentDraft,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; created: boolean }> {
  return apiWrite(endpoint, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, department }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function updateDepartment(
  id: string,
  expectedRevision: number,
  patch: {
    name?: string;
    purpose?: string;
    leadId?: string | null;
    resourceMode?: ResourceMode;
    permissions?: DepartmentPermissions;
  },
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify({ expectedRevision, patch }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function addDepartmentOrder(
  id: string,
  expectedRevision: number,
  order: OrderDraft,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; order: DepartmentOrder }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/orders`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, order }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function startDepartmentOrder(
  id: string,
  orderId: string,
  expectedRevision: number,
  assigneeId?: string,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; order: DepartmentOrder }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/orders/${encodeURIComponent(orderId)}/start`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, ...(assigneeId ? { assigneeId } : {}) }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function completeDepartmentOrder(
  id: string,
  orderId: string,
  expectedRevision: number,
  result: string,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; order: DepartmentOrder }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/orders/${encodeURIComponent(orderId)}/complete`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, result }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function reassignDepartmentOrder(
  id: string,
  orderId: string,
  expectedRevision: number,
  assigneeId: string,
  resume = false,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; order: DepartmentOrder }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/orders/${encodeURIComponent(orderId)}/reassign`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, assigneeId, resume }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function setWorkstationState(
  id: string,
  expectedRevision: number,
  state: WorkstationState,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/workstation`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, state }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

// DELETE passes expectedRevision in the query string without a JSON body; it is intentionally excluded from 507 retry.
export function deleteDepartment(
  id: string,
  expectedRevision: number,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; deleted: string }> {
  return api(`${endpoint}/${encodeURIComponent(id)}?expectedRevision=${expectedRevision}`, {
    method: "DELETE",
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function addDepartmentRepository(
  id: string,
  expectedRevision: number,
  repository: { url: string; name?: string; branch?: string },
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; repository: DepartmentRepository }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/repositories`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, repository }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function updateDepartmentRepository(
  id: string,
  repositoryId: string,
  expectedRevision: number,
  patch: {
    name?: string;
    branch?: string;
    /** F07: the check, all three or none; three nulls take it off. */
    checkImage?: string | null;
    checkCommand?: string[] | null;
    checkTimeoutSec?: number | null;
  },
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department; repository: DepartmentRepository }> {
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/repositories/${encodeURIComponent(repositoryId)}`, {
    method: "PUT",
    body: JSON.stringify({ expectedRevision, patch }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}

export function removeDepartmentRepository(
  id: string,
  repositoryId: string,
  expectedRevision: number,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department }> {
  const query = `expectedRevision=${encodeURIComponent(String(expectedRevision))}`;
  return apiWrite(`${endpoint}/${encodeURIComponent(id)}/repositories/${encodeURIComponent(repositoryId)}?${query}`, {
    method: "DELETE",
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}
