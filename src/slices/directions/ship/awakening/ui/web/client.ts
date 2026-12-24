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

export function extractErrorCode(error: unknown): string | undefined {
  const code = apiCode(error);
  if (code) return code;
  // Older builds sent only text, without a machine-readable code.
  const msg = error instanceof Error ? error.message.toLowerCase() : "";
  if (msg.includes("no free berth")) return "no_free_berth";
  if (msg.includes("no sleeping colonists")) return "no_sleepers_remaining";
  if (msg.includes("explicit captain confirmation") || msg.includes("matching pod code")) {
    return "confirmation_required";
  }
  if (msg.includes("already processed")) return "duplicate_request";
  if (msg.includes("already awake")) return "already_awake";
  if (msg.includes("revision")) return "revision_conflict";
  if (msg.includes("paused")) return "paused";
  if (msg.includes("only the ship owner")) return "owner_required";
  if (msg.includes("sign in")) return "unauthorized";
  if (msg.includes("handbook") && msg.includes("maximum")) return "handbook_full";
  if (msg.includes("handbook") && msg.includes("cannot be removed")) return "handbook_builtin_locked";
  if (msg.includes("handbook") && msg.includes("title")) return "invalid_handbook_entry";

  return error instanceof ApiError ? statusErrors[error.status] : undefined;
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
  requestId: string;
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
