import type { HandIn } from "@contract";

const OUTCOMES: readonly HandIn["outcome"][] = ["taken", "unchanged", "refused"];
const TEXT = 2000;
const text = (v: unknown) => typeof v === "string" && v.length <= TEXT;

/**
 * F91: the one reading of a HandIn the server sends (a chat turn's and retryHandIn's): outcome taken|unchanged|refused,
 * reason and commit strings when present, nothing else kept. Any other shape is undefined.
 */
export function parseHandIn(value: unknown): HandIn | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
  const { outcome, reason, commit } = value as Record<string, unknown>;
  const known = OUTCOMES.find((o) => o === outcome);
  if (!known || (reason !== undefined && !text(reason)) || (commit !== undefined && !text(commit))) return undefined;
  return {
    outcome: known,
    ...(typeof reason === "string" ? { reason } : {}),
    ...(typeof commit === "string" ? { commit } : {}),
  };
}
