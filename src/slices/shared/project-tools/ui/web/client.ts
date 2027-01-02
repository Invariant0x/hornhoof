import { api, apiWrite, bounded } from "#api";

const ROOT = "/api/shared/project-tools";
const REQUEST_TIMEOUT_MS = 15_000;
/** Turning a version on runs the module, so it waits longer. */
const RUN_TIMEOUT_MS = 30_000;

export type Row = { label: string; value: string; change?: number; points?: number[] };

/** What the bridge display shows of the module that is on. */
export type Display = { name: string; summary: string; rows: Row[]; checkedAt: number; stale: boolean };

export type Tool = {
  id: string;
  name: string;
  activeVersion?: number;
  versions: Array<{ version: number; createdAt: number }>;
  lastGoodResult?: { summary: string; rows: Row[] };
  lastRunError?: string;
};

const path = (id: string, rest: string) => `${ROOT}/${encodeURIComponent(id)}${rest}`;

const read = <T>(at: string, signal?: AbortSignal) => api<T>(at, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });

const post = (at: string, signal: AbortSignal, ms: number) =>
  apiWrite<object>(at, { method: "POST", signal: bounded(signal, ms) });

export const fetchDisplay = (signal?: AbortSignal) => read<{ display: Display | null }>(`${ROOT}/display`, signal);

export const fetchTools = (signal?: AbortSignal) => read<{ paused: boolean; tools: Tool[] }>(ROOT, signal);

export const fetchSource = (id: string, version: number, signal?: AbortSignal) =>
  read<{ source: string }>(path(id, `/versions/${version}/source`), signal);

export const turnOn = (id: string, version: number, signal: AbortSignal) =>
  post(path(id, `/versions/${version}/on`), signal, RUN_TIMEOUT_MS);

export const turnOff = (id: string, signal: AbortSignal) => post(path(id, "/off"), signal, REQUEST_TIMEOUT_MS);
