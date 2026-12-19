import { ApiError, api } from "#api";

export type VoyagePhase = "in-transit" | "approach-ready" | "landed";
export type ColonistStatus = "sleeping" | "awake" | "deceased" | "exiled";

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

export type NearestTarget = {
  key: string;
  distanceKm: number;
  remainingKm: number;
  isFinal: boolean;
};

export type RouteWaypoint = {
  key: string;
  distanceKm: number;
  isFinal: boolean;
  reached: boolean;
};

export type ArkVoyageInfo = {
  speedKmPerSec: number;
  distanceCoveredKm: number;
  targetDistanceKm: number;
  remainingDistanceKm: number;
  progressPct: number;
  activeFlightMs: number;
  destinationKey: string;
  destinationDefinedBy: string;
  nearestTarget: NearestTarget;
  waypoints: RouteWaypoint[];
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

export type LandingSummary = {
  destinationKey: string;
  landedAtMs: number;
  landedBy: string;
  totalDistanceKm: number;
  totalActiveFlightMs: number;
  totalRescued: number;
  awakeAtLanding: number;
  cryoDelivered: number;
  captainNote?: string;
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

export type ArkState = {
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
  landingSummary: LandingSummary | null;
  journeyLog: JourneyLogEntry[];
};

export const ARK_BASE = "/api/worlds/ship/ark";

export function extractErrorCode(error: unknown): string | undefined {
  if (error && typeof error === "object" && "body" in error) {
    const body = (error as { body?: { code?: unknown } }).body;
    if (body && typeof body.code === "string") return body.code;
  }
  const msg = error instanceof Error ? error.message.toLowerCase() : "";
  if (msg.includes("no free berth")) return "no_free_berth";
  if (msg.includes("explicit captain confirmation") || msg.includes("confirmation pod code")) {
    return "confirmation_required";
  }
  if (msg.includes("already processed")) return "duplicate_request";
  if (msg.includes("already landed") || msg.includes("already completed landing")) return "already_landed";
  if (msg.includes("not been reached")) return "target_not_reached";
  if (msg.includes("already awake")) return "already_awake";
  if (msg.includes("not found")) return "pod_not_found";
  if (msg.includes("revision")) return "revision_conflict";
  if (msg.includes("paused")) return "paused";
  if (msg.includes("only the ship owner")) return "owner_required";
  if (msg.includes("sign in")) return "unauthorized";
  if (msg.includes("at most")) return "note_too_long";
  if (msg.includes("storage space")) return "storage_quota";
  if (msg.includes("failed to persist") || msg.includes("failed to read")) return "storage_error";

  if (error instanceof ApiError) {
    if (error.status === 401) return "unauthorized";
    if (error.status === 403) return "owner_required";
    if (error.status === 503) return "paused";
    if (error.status === 507) return "storage_quota";
  }
  return undefined;
}

export function fetchArkState(signal?: AbortSignal): Promise<ArkState> {
  return api<ArkState>(ARK_BASE, { signal });
}

export function awakenColonist(payload: {
  colonistId: string;
  expectedRevision: number;
  confirmed: boolean;
  confirmPodCode: string;
  requestId: string;
}): Promise<ArkState> {
  return api<ArkState>(`${ARK_BASE}/awaken`, {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function landArk(expectedRevision: number, note?: string): Promise<ArkState> {
  return api<ArkState>(`${ARK_BASE}/land`, {
    method: "POST",
    body: JSON.stringify({
      expectedRevision,
      ...(note?.trim() ? { note: note.trim() } : {}),
    }),
  });
}
