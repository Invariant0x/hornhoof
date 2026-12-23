import type { TrialReport, TrialRow } from "./client";

const MAX_RAW_JSON_CHARS = 4000;
const MAX_DISPLAY_ROWS = 50;

export type FormattedModuleOutput = {
  passed: boolean;
  summary: string;
  rows: TrialRow[];
  rawJson?: string;
  usedSources: string[];
  blockedSources: string[];
  truncated: boolean;
};

function isRichShape(raw: unknown): boolean {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return false;
  const obj = raw as Record<string, unknown>;
  return typeof obj.summary === "string" || Array.isArray(obj.rows);
}

function safeJsonPreview(value: unknown): string | undefined {
  if (value === undefined) return undefined;
  try {
    const serialized = JSON.stringify(value, null, 2);
    if (serialized === undefined) return undefined;
    if (serialized.length <= MAX_RAW_JSON_CHARS) return serialized;
    return serialized.slice(0, MAX_RAW_JSON_CHARS) + "\n…";
  } catch {
    return String(value).slice(0, MAX_RAW_JSON_CHARS);
  }
}

/** Format a sandbox trial or live module result strictly as safe plain text and rows (no HTML). */
export function formatModuleOutput(report: TrialReport): FormattedModuleOutput {
  const rows = report.rows.slice(0, MAX_DISPLAY_ROWS).map((r) => ({
    label: String(r.label),
    value: String(r.value),
  }));
  const showRaw = report.rawOutput !== undefined && (rows.length === 0 || !isRichShape(report.rawOutput));
  const rawJson = showRaw ? safeJsonPreview(report.rawOutput) : undefined;
  const truncated =
    Boolean(report.truncated) ||
    report.rows.length > MAX_DISPLAY_ROWS ||
    (rawJson !== undefined && rawJson.endsWith("\n…"));

  return {
    passed: report.passed,
    summary: String(report.summary),
    rows,
    ...(rawJson !== undefined ? { rawJson } : {}),
    usedSources: [...report.usedSources],
    blockedSources: [...report.blockedSources],
    truncated,
  };
}
