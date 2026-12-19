import { api } from "#api";

export type ResearchMode = "marked-archive" | "live-search";
export type BriefStatus = "draft" | "completed";
export type AnalystStatus = "unassigned" | "active" | "departed";
export type ConfirmationLevel = "none" | "low" | "moderate" | "high" | "contested";
export type DiscrepancyKind = "numeric-conflict" | "status-conflict" | "date-conflict";

export interface HiredAnalyst {
  id: string;
  name: string;
  role: string;
  subscriptionId: string;
  profileId: string | null;
  machineId: string | null;
}

export interface BriefDelivery {
  recipientId: string;
  recipientName: string;
  requestId: string;
  letterId: string;
  deliveredAt: number;
  deduplicated: boolean;
  topic: string;
  deadline: string;
  sourceLimit: number;
}

export interface LiveToolConfig {
  name: string;
  endpoint: string;
  enabled: boolean;
  connectedAt: number;
}

export interface ArchiveItem {
  id: string;
  title: string;
  url: string;
  publisher: string;
  publishedAt: string;
  body: string;
  tags: string[];
  wireId: string | null;
  builtIn: boolean;
  archiveMarker: string;
}

export interface DuplicateCopy {
  id: string;
  title: string;
  url: string;
  publisher: string;
  publishedAt: string;
  reason: string;
}

export interface ExtractedMetric {
  value: string;
  unit: string;
  raw: string;
}

export interface ReportedSource {
  id: string;
  title: string;
  url: string;
  publisher: string;
  publishedAt: string;
  origin: ResearchMode;
  excerpt: string;
  duplicateCopies: DuplicateCopy[];
  metrics: ExtractedMetric[];
}

export interface DiscrepancyCitation {
  sourceId: string;
  title: string;
  publisher: string;
  url: string;
  publishedAt: string;
  claim: string;
}

export interface Discrepancy {
  kind: DiscrepancyKind;
  subject: string;
  summary: string;
  citations: DiscrepancyCitation[];
}

export interface SanitizedDirective {
  sourceId: string;
  sourceUrl: string;
  publisher: string;
  pattern: string;
  redactedSnippet: string;
}

export interface ReportSafety {
  readOnly: boolean;
  commandsBlocked: boolean;
  marketMutationBlocked: boolean;
  sanitizedCount: number;
}

export interface ResearchReport {
  runId: string;
  ranAt: number;
  mode: ResearchMode;
  archiveMarked: boolean;
  toolName: string | null;
  topic: string;
  deadline: string;
  sourceLimit: number;
  scannedCount: number;
  independentCount: number;
  duplicateCount: number;
  confirmationLevel: ConfirmationLevel;
  confirmationReason: string;
  summary: string;
  sources: ReportedSource[];
  discrepancies: Discrepancy[];
  sanitizedDirectives: SanitizedDirective[];
  safety: ReportSafety;
  fingerprint: string;
}

export interface ResearchBrief {
  id: string;
  topic: string;
  analystId: string | null;
  analystStatus?: AnalystStatus;
  analystName?: string | null;
  deadline: string;
  sourceLimit: number;
  mode: ResearchMode;
  readConsent: boolean;
  status: BriefStatus;
  createdAt: number;
  updatedAt: number;
  lastDelivery?: BriefDelivery | null;
  lastReport: ResearchReport | null;
}

export interface ResearchState {
  revision: number;
  liveTool: LiveToolConfig | null;
  allowLoopbackFixture?: boolean;
  archiveMarker: string;
  archiveCount: number;
  archive: ArchiveItem[];
  hiredAnalysts?: HiredAnalyst[];
  briefs: ResearchBrief[];
}

export interface BriefDraftInput {
  topic: string;
  analystId: string | null;
  deadline: string;
  sourceLimit: number;
  mode: ResearchMode;
  readConsent: boolean;
}

export interface ArchiveDraftInput {
  title: string;
  url: string;
  publisher: string;
  publishedAt: string;
  body: string;
  tags: string[];
  wireId?: string | null;
}

export interface LiveToolDraftInput {
  name: string;
  endpoint: string;
  enabled: boolean;
}

const BASE = "/api/workspace/research";

export function fetchResearchState(signal?: AbortSignal) {
  return api<ResearchState>(BASE, { signal });
}

export function createBrief(draft: BriefDraftInput, expectedRevision: number) {
  return api<{ brief: ResearchBrief; state: ResearchState }>(`${BASE}/briefs`, {
    method: "POST",
    body: JSON.stringify({ ...draft, expectedRevision }),
  });
}

export function updateBrief(id: string, draft: BriefDraftInput, expectedRevision: number) {
  return api<{ brief: ResearchBrief; state: ResearchState }>(
    `${BASE}/briefs/${encodeURIComponent(id)}`,
    {
      method: "PUT",
      body: JSON.stringify({ ...draft, expectedRevision }),
    },
  );
}

export function deleteBrief(id: string, expectedRevision: number) {
  return api<{ state: ResearchState }>(`${BASE}/briefs/${encodeURIComponent(id)}`, {
    method: "DELETE",
    body: JSON.stringify({ expectedRevision }),
  });
}

export function runBrief(
  id: string,
  options: { mode?: ResearchMode; readConsent?: boolean; expectedRevision?: number },
) {
  return api<{
    brief: ResearchBrief;
    delivery: BriefDelivery;
    report: ResearchReport;
    state: ResearchState;
  }>(
    `${BASE}/briefs/${encodeURIComponent(id)}/run`,
    {
      method: "POST",
      body: JSON.stringify(options),
    },
  );
}

export function saveLiveTool(draft: LiveToolDraftInput, expectedRevision: number) {
  return api<{ liveTool: LiveToolConfig; state: ResearchState }>(`${BASE}/tool`, {
    method: "PUT",
    body: JSON.stringify({ ...draft, expectedRevision }),
  });
}

export function removeLiveTool(expectedRevision: number) {
  return api<{ state: ResearchState }>(`${BASE}/tool`, {
    method: "DELETE",
    body: JSON.stringify({ expectedRevision }),
  });
}

export function addArchiveItem(draft: ArchiveDraftInput, expectedRevision: number) {
  return api<{ item: ArchiveItem; state: ResearchState }>(`${BASE}/archive`, {
    method: "POST",
    body: JSON.stringify({ ...draft, expectedRevision }),
  });
}

export function deleteArchiveItem(id: string) {
  return api<{ state: ResearchState }>(`${BASE}/archive/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}
