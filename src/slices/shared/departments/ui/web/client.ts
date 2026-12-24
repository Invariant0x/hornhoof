import { api, apiWrite, bounded } from "#api";

const ENDPOINT = "/api/shared/departments";
const REQUEST_TIMEOUT_MS = 15_000;

export type Department = { id: string; name: string; leadId?: string };

export type DepartmentsState = { revision: number; departments: Department[] };

export type DepartmentDraft = {
  name: string;
  purpose?: string;
  leadId?: string;
  /** A repeated creation: a department of this name that exists is answered untouched (`created: false`). */
  reuse?: boolean;
};

export function fetchDepartments(signal?: AbortSignal): Promise<DepartmentsState> {
  return api<DepartmentsState>(ENDPOINT, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });
}

export function createDepartment(
  expectedRevision: number,
  department: DepartmentDraft,
  signal?: AbortSignal,
): Promise<{ revision: number; department: Department; created: boolean }> {
  return apiWrite(ENDPOINT, {
    method: "POST",
    body: JSON.stringify({ expectedRevision, department }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
}
