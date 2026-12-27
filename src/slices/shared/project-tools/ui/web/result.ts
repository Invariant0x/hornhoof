import type { TrialReport, TrialRow } from "./client";

const MAX_RAW_JSON_CHARS = 4000;
const MAX_DISPLAY_ROWS = 50;

export type FormattedModuleOutput = {
  passed: boolean;
  summary: string;
  rows: TrialRow[];
  rawJson?: string;
  usedSources: string[];
  truncated: boolean;
};

/** `value` comes from the server's JSON, so it always has a text. */
function jsonPreview(value: unknown): string {
  const serialized = JSON.stringify(value, null, 2);
  if (serialized.length <= MAX_RAW_JSON_CHARS) return serialized;
  return serialized.slice(0, MAX_RAW_JSON_CHARS) + "\n…";
}

/** Format a sandbox trial or live module result strictly as safe plain text and rows (no HTML). */
export function formatModuleOutput(report: TrialReport): FormattedModuleOutput {
  const rows = report.rows.slice(0, MAX_DISPLAY_ROWS).map((r) => ({
    label: String(r.label),
    value: String(r.value),
  }));
  const showRaw = report.rawOutput !== undefined && rows.length === 0;
  const rawJson = showRaw ? jsonPreview(report.rawOutput) : undefined;
  const truncated =
    Boolean(report.truncated) || report.rows.length > MAX_DISPLAY_ROWS || Boolean(rawJson?.endsWith("\n…"));

  return {
    passed: report.passed,
    summary: String(report.summary),
    rows,
    rawJson,
    usedSources: [...report.usedSources],
    truncated,
  };
}
