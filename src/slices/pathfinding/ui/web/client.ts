import { api } from "#api";

export type PathPhase = "at-fork" | "in-transit";
export type WatchMode = "shared-bridge" | "dedicated-scout-post";
export type ScoutStatus = "unassigned" | "active" | "departed";
export type IntelConfidence = "incomplete" | "partial" | "verified";
export type HazardLevel = "unknown" | "low" | "moderate" | "elevated";
export type BranchKind = "base-corridor" | "fast-drift" | "scout-bypass";

export interface HiredScout {
  id: string;
  name: string;
  role: string;
  subscriptionId: string;
  profileId: string | null;
  machineId: string | null;
}

export interface EtaEstimate {
  minMinutes: number;
  maxMinutes: number;
  exactMinutes: number | null;
  uncertain: boolean;
}

export interface RouteBranch {
  id: string;
  kind: BranchKind;
  title: string;
  destinationNode: string;
  destinationSectorKey: string;
  destinationSector: string;
  requiresScoutPost: boolean;
  available: boolean;
  isBaseRoute: boolean;
  confidence: IntelConfidence;
  eta: EtaEstimate;
  estimatedDistanceKm: number;
  hazardLevel: HazardLevel;
  hazardSummary: string;
  findingsSummary: string;
  uncertaintyNote: string | null;
}

export interface ScoutReport {
  scoutId: string;
  scoutName: string;
  scoutedAt: number;
  withScoutPost: boolean;
  confidence: IntelConfidence;
  summary: string;
  inboxLetterId: string | null;
  deduplicated: boolean;
}

export interface CourseForkView {
  id: string;
  index: number;
  routeNode: string;
  sectorKey: string;
  sectorName: string;
  distanceMarkerKm: number;
  scoutReport: ScoutReport | null;
  branches: RouteBranch[];
}

export interface ActiveTransitLeg {
  decisionId: string;
  forkId: string;
  forkIndex: number;
  originNode: string;
  originSectorKey: string;
  originSector: string;
  destinationNode: string;
  destinationSectorKey: string;
  destinationSector: string;
  branchId: string;
  branchKind: BranchKind;
  branchTitle: string;
  startedAtMs: number;
  plannedDurationMs: number;
  plannedDistanceKm: number;
  elapsedFlightMs: number;
  remainingFlightMs: number;
  traveledDistanceKm: number;
  remainingDistanceKm: number;
  progressPct: number;
  postLostInTransit: boolean;
}

export interface ForkDecision {
  id: string;
  forkId: string;
  forkIndex: number;
  originSectorKey: string;
  sectorName: string;
  destinationSectorKey: string;
  destinationSector: string;
  branchId: string;
  branchKind: BranchKind;
  branchTitle: string;
  decidedBy: string;
  decidedAt: number;
  arrivedAt: number | null;
  completed: boolean;
  plannedDurationMs: number;
  plannedDistanceKm: number;
  scoutedBy: string | null;
  intelConfidence: IntelConfidence;
  scoutPostBuilt: boolean;
  wasBaseFallback: boolean;
  captainNote: string;
  etaSummary: string;
  hazardSummary: string;
  findingsSummary: string;
}

export interface PathfindingLogEntry {
  id: string;
  at: number;
  kind: string;
  summary: string;
  meta?: Record<string, unknown>;
}

export interface PathfindingState {
  revision: number;
  phase: PathPhase;
  shipSpeedKmPerSec: number;
  totalFlightMs: number;
  totalDistanceKm: number;
  scoutPostModuleId: number;
  scoutPostBuilt: boolean;
  postLostSinceScout: boolean;
  watchMode: WatchMode;
  scoutId: string | null;
  scoutName: string | null;
  scoutStatus: ScoutStatus;
  hiredScouts: HiredScout[];
  activeLeg: ActiveTransitLeg | null;
  currentFork: CourseForkView;
  history: ForkDecision[];
  eventLog: PathfindingLogEntry[];
}

const BASE = "/api/worlds/ship/pathfinding";

export function fetchPathfindingState(signal?: AbortSignal) {
  return api<PathfindingState>(BASE, { signal });
}

export function setRouteScout(scoutId: string | null, expectedRevision: number) {
  return api<PathfindingState>(`${BASE}/scout`, {
    method: "PUT",
    body: JSON.stringify({ scoutId, expectedRevision }),
  });
}

export function runRouteScout(expectedRevision: number) {
  return api<{ report: ScoutReport; state: PathfindingState }>(`${BASE}/scout-run`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision }),
  });
}

export function decideCourseFork(
  forkId: string,
  branchId: string,
  note: string,
  expectedRevision: number,
) {
  return api<{ decision: ForkDecision; activeLeg: ActiveTransitLeg; state: PathfindingState }>(
    `${BASE}/decide`,
    {
      method: "POST",
      body: JSON.stringify({ forkId, branchId, note, expectedRevision }),
    },
  );
}
