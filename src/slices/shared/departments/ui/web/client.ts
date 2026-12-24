import { api, bounded } from "#api";

const ENDPOINT = "/api/shared/departments";
const REQUEST_TIMEOUT_MS = 15_000;

export type Department = { id: string; name: string; leadId?: string };

export type DepartmentsState = { revision: number; departments: Department[] };

export function fetchDepartments(signal?: AbortSignal): Promise<DepartmentsState> {
  return api<DepartmentsState>(ENDPOINT, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });
}
