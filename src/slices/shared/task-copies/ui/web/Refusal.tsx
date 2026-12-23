import { ApiError } from "#api";
import type { TaskCopiesWords } from "./copy";
import s from "./task-copies.module.css";

/** The most file names a refusal lists; the rest are counted. */
export const SHOWN_FILES = 20;

/**
 * The names a refusal carries (copy_has_work: the files that hold the work): only the platform's ApiError `files`
 * (`files?: readonly string[]`, the captain's a3576693), nothing else of the answer. Without it, no list.
 */
export function refusalFiles(error: unknown): readonly string[] | undefined {
  if (!(error instanceof ApiError) || !("files" in error)) return undefined;
  const files: unknown = error.files;
  return Array.isArray(files) && files.every((name) => typeof name === "string") ? files : undefined;
}

const CODE = /^[a-z0-9_]{1,64}$/;

/**
 * Why integrate wants a review (d74628d3: review_required's `reason`, one code). Only the platform's ApiError
 * `reason`, a string; it reaches the card once ApiError keeps it, as `files` does.
 */
export function refusalReason(error: unknown): string | undefined {
  if (!(error instanceof ApiError) || !("reason" in error)) return undefined;
  const reason: unknown = error.reason;
  return typeof reason === "string" ? reason : undefined;
}

/** The code of the refusal (`other_machine`, `review_required` ...): only the platform's ApiError `code`, a string. */
export function refusalCode(error: unknown): string | undefined {
  return error instanceof ApiError && typeof error.code === "string" ? error.code : undefined;
}

/** The phrase for a reason of the machine rule: its own for a known one, else the general one that says the checks wait. */
export function machinePhrase(reason: string | undefined, t: TaskCopiesWords): string {
  return reason !== undefined && CODE.test(reason) && Object.hasOwn(t.machineReasons, reason)
    ? t.machineReasons[reason as keyof TaskCopiesWords["machineReasons"]]
    : t.machineReasonUnknown;
}

/**
 * The owner's phrase for a reason: its own for a known code, else the general one; none without a reason. The reasons
 * of `other_machine` are the machine's own (`machinePhrase`), never the review's.
 */
export function reasonPhrase(reason: string | undefined, t: TaskCopiesWords, code?: string): string | undefined {
  if (reason === undefined) return undefined;
  if (code === "other_machine") return machinePhrase(reason, t);
  return CODE.test(reason) && Object.hasOwn(t.reasons, reason) ? t.reasons[reason as keyof TaskCopiesWords["reasons"]] : t.reasonUnknown;
}

/** A refusal in plain words; under it the reason's phrase, then the files it names: plain text, the first 20, then
 * how many more. */
export function Refusal({
  text,
  files,
  reason,
  code,
  t,
}: {
  text: string;
  files?: readonly string[];
  reason?: string;
  code?: string;
  t: TaskCopiesWords;
}) {
  if (!text) return null;
  const why = reasonPhrase(reason, t, code);
  const shown = files?.slice(0, SHOWN_FILES) ?? [];
  const more = (files?.length ?? 0) - shown.length;
  return (
    <div className={s.error} role="alert">
      <p>{text}</p>
      {why && <p>{why}</p>}
      {shown.length > 0 && (
        <ul className={s.files}>
          {shown.map((name, i) => (
            <li key={name + i}>{name}</li>
          ))}
          {more > 0 && <li>{t.more(more)}</li>}
        </ul>
      )}
    </div>
  );
}
