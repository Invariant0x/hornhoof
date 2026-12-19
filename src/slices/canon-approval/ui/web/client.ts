import { api } from "#api";

export const BASE = "/api/workspace/canon-approval";

export type Candidate = {
  release_id: string;
  version?: string;
  sha256?: string;
  parent?: string | null;
  verified: boolean;
  approved: boolean;
  code?: string;
};
export type Integrity = { ok: true; lines: number } | { ok: false; line: number; reason: string };
export type Overview = {
  active: { release_id: string; since: number; approved_by: string } | null;
  candidates: Candidate[];
  integrity: Integrity;
  principal_id: string;
};
export type RuleChange = { rule: string; value?: unknown; before?: unknown; after?: unknown };
export type Diff = {
  release_id: string;
  version: string;
  sha256: string;
  parent: string | null;
  active: string | null;
  rules: { added: RuleChange[]; removed: RuleChange[]; changed: RuleChange[] };
  projects: string[];
  becomes_errors: { rules: number; removed: number; touched: number; projects: number };
  migration: string;
  compat: string[];
};
export type Decision = { already: boolean };

export const fetchOverview = (signal?: AbortSignal) => api<Overview>(BASE, { signal });
export const fetchDiff = (releaseId: string, signal?: AbortSignal) =>
  api<Diff>(`${BASE}/diff?release=${encodeURIComponent(releaseId)}`, { signal });

const post = <T>(path: string, body: unknown) =>
  api<T>(BASE + path, { method: "POST", body: JSON.stringify(body) });

/** What the owner confirms: this edition (its hash), on top of the active one the screen showed. */
export const approve = (diff: Diff, typed: string) =>
  post<Decision>("/approve", { release_id: diff.release_id, sha256: diff.sha256, expected_active: diff.active, confirm: typed });
export const decline = (diff: Diff) =>
  post<Decision>("/decline", { release_id: diff.release_id, sha256: diff.sha256, expected_active: diff.active });
