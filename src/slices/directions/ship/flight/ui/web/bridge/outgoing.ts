// One outgoing line of the small chat and what the host tells of it. The words of a failure are nobody's line and are
// not shown: what was written stays where it was. Only a refusal of the file itself is said.
import type { Receipt } from "@contract";
import type { Transcript } from "./communications";
import { tr } from "./labels";

/** Read is never taken back to delivered. */
export const upgraded = (before: Receipt | undefined, told: Receipt): Receipt => (before === "read" ? before : told);

/** The letter is in the box although the call failed: keep its line and send nothing again. */
export const wasSaved = (error: unknown) => (error as { saved?: unknown } | null | undefined)?.saved === true;

export function fileRefusal(error: unknown) {
  const code = (error as { code?: unknown } | null | undefined)?.code;
  if (code === "media_too_large") return tr("Файл слишком большой.");
  return code === "quota_exceeded" ? tr("Для файла не осталось места.") : "";
}

export type Log = { transcript: () => Transcript; add: (next: Transcript) => void; alive: () => boolean };

/** The receipt may be told before the line is in the log, or after the reply: either way it lands on this line. */
export function outgoing(log: Log) {
  let receipt: Receipt | undefined;
  let line: Transcript[number] | undefined;
  const told = (next: Receipt) => {
    receipt = upgraded(receipt, next);
    if (!line || line.receipt === receipt || !log.alive()) return;
    const lines = log.transcript();
    if (!lines.includes(line)) return;
    const marked = { ...line, receipt };
    log.add(lines.map((l) => (l === line ? marked : l)));
    line = marked;
  };
  /** Puts your line, and what came after it, at the end of the log. */
  const put = (body: string, ...after: Transcript) => {
    line = { who: "me", body, at: Date.now(), ...(receipt ? { receipt } : {}) };
    log.add([...log.transcript().slice(-58), line, ...after]);
  };
  /** Takes your line off again: the letter was not saved. */
  const drop = () => log.add(log.transcript().filter((l) => l !== line));
  return { told, put, drop };
}
