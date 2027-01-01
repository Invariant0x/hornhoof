import { ApiError, api, apiCode } from "#api";

export type SleeperCandidate = {
  id: string;
  podCode: string;
  name: string;
  roleKey: string;
  dossierKey: string;
  traitKeys: string[];
  startingLevel: number;
  freshMemory: boolean;
  freshRelations: boolean;
  handbookAvailable: boolean;
};

export type HandbookEntry = {
  id: string;
  builtin: boolean;
  topicKey?: string;
  title?: string;
  body?: string;
  addedBy: string;
  addedAtMs: number;
};

export type AwakenedOnboarding = {
  colonistId: string;
  podCode: string;
  name: string;
  roleKey: string;
  level: number;
  memoryState: string;
  relationsState: string;
  handbookAttached: boolean;
  handbookEdition: number;
  awakenedAtMs: number;
  awakenedAtKm: number;
  awakenedBy: string;
};

export type AwakeningState = {
  revision: number;
  arkRevision: number;
  paused: boolean;
  phase: string;
  counts: {
    sleeping: number;
    awake: number;
    totalLiving: number;
  };
  berths: {
    capacity: number;
    occupied: number;
    available: number;
  };
  handbook: {
    edition: number;
    entries: HandbookEntry[];
  };
  activeCrew: Array<{
    id: string;
    name: string;
    kind: string;
    roleLabel?: string;
    roleKey?: string;
    podCode?: string;
  }>;
  candidates: SleeperCandidate[];
  onboardings: AwakenedOnboarding[];
};

export const AWAKENING_BASE = "/api/directions/ship/awakening";

/** The server's code; a refusal of the platform carries none and is told by its status. */
export function extractErrorCode(error: unknown): string | undefined {
  return apiCode(error) ?? (error instanceof ApiError ? statusErrors[error.status] : undefined);
}

const statusErrors: Partial<Record<number, string>> = {
  401: "unauthorized", 403: "owner_required", 503: "paused",
};

export function fetchAwakeningState(signal?: AbortSignal): Promise<AwakeningState> {
  return api<AwakeningState>(AWAKENING_BASE, { signal });
}

export function confirmAwakening(payload: {
  colonistId: string;
  confirmPodCode: string;
  confirmed: boolean;
  expectedRevision: number;
  expectedArkRevision: number;
}): Promise<AwakeningState> {
  return api<AwakeningState>(`${AWAKENING_BASE}/confirm`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function addHandbookEntry(payload: {
  title: string;
  body: string;
  expectedRevision: number;
}): Promise<AwakeningState> {
  return api<AwakeningState>(`${AWAKENING_BASE}/handbook`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function removeHandbookEntry(id: string): Promise<AwakeningState> {
  return api<AwakeningState>(`${AWAKENING_BASE}/handbook/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}
