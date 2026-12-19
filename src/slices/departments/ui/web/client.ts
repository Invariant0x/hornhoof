import { api, apiWrite } from "#api";

export const DEFAULT_ENDPOINT = "/api/workspace/departments";
const REQUEST_TIMEOUT_MS = 15_000;

const bounded = (signal?: AbortSignal, ms = REQUEST_TIMEOUT_MS): AbortSignal =>
  signal ? AbortSignal.any([signal, AbortSignal.timeout(ms)]) : AbortSignal.timeout(ms);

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

export type DepartmentEvent = {
  id: string;
  kind: string;
  actor: string;
  at: number;
  detail: string;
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
};

export function fetchDepartments(
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<DepartmentsState> {
  return api<DepartmentsState>(endpoint, { signal: bounded(signal) });
}

export function createDepartment(
  expectedRevision: number,
  department: DepartmentDraft,
  signal?: AbortSignal,
  endpoint = DEFAULT_ENDPOINT,
): Promise<{ revision: number; department: Department }> {
  return apiWrite(endpoint, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, department }),
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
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
    signal: bounded(signal),
  });
}
