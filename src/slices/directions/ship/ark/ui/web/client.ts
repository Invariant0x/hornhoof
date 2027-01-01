import { ApiError, api, apiCode } from "#api";

export type VoyagePhase = "in-transit";
export type ColonistStatus = "sleeping" | "awake";

export type ArkCoreInfo = {
  moduleId: number;
  code: string;
  key: string;
  protected: boolean;
  detachable: boolean;
  cryoGalleryBuilt: boolean;
};

export type BerthSummary = {
  capacity: number;
  occupied: number;
  available: number;
};

export type ArkCounts = {
  sleeping: number;
  awake: number;
  totalLiving: number;
};

export type ActivePerson = {
  id: string;
  name: string;
  kind: string;
  roleLabel?: string;
  roleKey?: string;
  podCode?: string;
  wokeAtKm?: number;
};

export type ArkVoyageInfo = {
  speedKmPerSec: number;
  distanceCoveredKm: number;
  activeFlightMs: number;
};

export type CryoColonist = {
  id: string;
  podCode: string;
  name: string;
  roleKey: string;
  status: ColonistStatus;
  level?: number;
  freshMemory?: boolean;
  sharedHandbookReceived?: boolean;
  wokeAtKm?: number;
  wokeAtMs?: number;
  wokeBy?: string;
};

export type JourneyLogEntry = {
  id: string;
  slice?: string;
  kind: string;
  atMs: number;
  atKm: number;
  summary: string;
  meta?: Record<string, unknown>;
};

/** The end of the voyage: the goal that failed for good, and where the flight stopped. */
export type Wreck = { goal: string; atMs: number; activeMs: number; distanceKm: number };

export type ArkState = {
  wreck?: Wreck | null;
  /** The company clock when the flight now counted began. */
  flightFromMs?: number;
  revision: number;
  archiveSeed?: number;
  phase: VoyagePhase;
  paused: boolean;
  core: ArkCoreInfo;
  berths: BerthSummary;
  counts: ArkCounts;
  activeCrew: ActivePerson[];
  voyage: ArkVoyageInfo;
  colonists: CryoColonist[];
  journeyLog: JourneyLogEntry[];
};

export const ARK_BASE = "/api/directions/ship/ark";

/** The server's code; a refusal of the platform carries none and is told by its status. */
export function extractErrorCode(error: unknown): string | undefined {
  return apiCode(error) ?? (error instanceof ApiError ? statusErrors[error.status] : undefined);
}

const statusErrors: Partial<Record<number, string>> = {
  401: "unauthorized", 403: "owner_required", 503: "paused", 507: "storage_quota",
};

export function fetchArkState(signal?: AbortSignal): Promise<ArkState> {
  return api<ArkState>(ARK_BASE, { signal });
}

export function awakenColonist(payload: {
  colonistId: string;
  expectedRevision: number;
  confirmed: boolean;
  confirmPodCode: string;
}): Promise<ArkState> {
  return api<ArkState>(`${ARK_BASE}/awaken`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}
