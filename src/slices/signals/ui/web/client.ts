import { api } from "#api";

export type SignalChannel = "local-beacon" | "docking-control" | "deep-relay" | "distress-band";
export type WatchMode = "shared-bridge" | "parallel-antenna";
export type WatchActivity = "running" | "paused" | "idle-no-officer" | "officer-departed";
export type OfficerStatus = "unassigned" | "active" | "departed";
export type SignalSeverity = "routine" | "advisory" | "priority";
export type SignalStatus = "incoming" | "drafted" | "transmitted" | "dismissed";

export interface ChannelDescriptor {
  id: SignalChannel;
  requiresAntenna: boolean;
  available: boolean;
  parallelWithBridge: boolean;
}

export interface HiredOfficer {
  id: string;
  name: string;
  role: string;
  subscriptionId: string;
  profileId: string | null;
  machineId: string | null;
}

export interface DraftReply {
  text: string;
  rationale: string;
  authorId: string;
  authorName: string;
  draftedAt: number;
  inboxLetterId: string | null;
  deduplicated: boolean;
}

export interface InWorldTransmission {
  id: string;
  channel: SignalChannel;
  text: string;
  approvedBy: string;
  transmittedAt: number;
  inWorldOnly: boolean;
  externalDelivery: boolean;
}

export interface SignalRecord {
  id: string;
  channel: SignalChannel;
  callsign: string;
  subject: string;
  body: string;
  severity: SignalSeverity;
  receivedAt: number;
  watchCycle: number;
  autonomous: boolean;
  status: SignalStatus;
  proposedReply: DraftReply | null;
  transmission: InWorldTransmission | null;
}

export interface CommsLogEntry {
  id: string;
  at: number;
  kind: string;
  summary: string;
}

export interface SignalsState {
  revision: number;
  antennaModuleId: number;
  antennaBuilt: boolean;
  watchMode: WatchMode;
  watchActivity: WatchActivity;
  activeWatchMs: number;
  watchCycle: number;
  watchIntervalMs: number;
  parallelBridgeWatch: boolean;
  channels: ChannelDescriptor[];
  dutyOfficerId: string | null;
  dutyOfficerName: string | null;
  dutyOfficerStatus: OfficerStatus;
  hiredOfficers: HiredOfficer[];
  radioSilence: boolean;
  radioSilenceReason: string;
  transmittedCount: number;
  blockedOutgoingCount: number;
  signals: SignalRecord[];
  eventLog: CommsLogEntry[];
  safety: {
    inWorldOnly: boolean;
    realMessagingEnabled: boolean;
    emailDeliveryPossible: boolean;
  };
}

const BASE = "/api/worlds/ship/signals";

export function fetchSignalsState(signal?: AbortSignal) {
  return api<SignalsState>(BASE, { signal });
}

export function setDutyOfficer(dutyOfficerId: string | null, expectedRevision: number) {
  return api<SignalsState>(`${BASE}/watch`, {
    method: "PUT",
    body: JSON.stringify({ dutyOfficerId, expectedRevision }),
  });
}

export function setRadioSilence(radioSilence: boolean, reason: string, expectedRevision: number) {
  return api<SignalsState>(`${BASE}/silence`, {
    method: "PUT",
    body: JSON.stringify({ radioSilence, reason, expectedRevision }),
  });
}

export function scanChannels(expectedRevision: number) {
  return api<{ added: number; state: SignalsState }>(`${BASE}/scan`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision }),
  });
}

export function ingestSignal(
  draft: {
    channel: SignalChannel;
    callsign: string;
    subject: string;
    body: string;
    severity: SignalSeverity;
  },
  expectedRevision: number,
) {
  return api<{ signal: SignalRecord; state: SignalsState }>(`${BASE}/ingest`, {
    method: "POST",
    body: JSON.stringify({ ...draft, expectedRevision }),
  });
}

export function proposeSignalReply(id: string, text: string | undefined, expectedRevision: number) {
  return api<{ signal: SignalRecord; state: SignalsState }>(
    `${BASE}/items/${encodeURIComponent(id)}/propose`,
    {
      method: "POST",
      body: JSON.stringify({ text: text?.trim() || undefined, expectedRevision }),
    },
  );
}

export function transmitSignalReply(id: string, text: string | undefined, expectedRevision: number) {
  return api<{
    signal: SignalRecord;
    transmission: InWorldTransmission;
    state: SignalsState;
  }>(`${BASE}/items/${encodeURIComponent(id)}/transmit`, {
    method: "POST",
    body: JSON.stringify({ text: text?.trim() || undefined, expectedRevision }),
  });
}

export function dismissSignal(id: string, expectedRevision: number) {
  return api<SignalsState>(`${BASE}/items/${encodeURIComponent(id)}/dismiss`, {
    method: "POST",
    body: JSON.stringify({ expectedRevision }),
  });
}
