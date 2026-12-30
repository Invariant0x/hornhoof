// One outgoing line of the small chat and what the host tells of it. A letter that did not go stays where it was written,
// and why is said beside it, never as anybody's line.
import type { Receipt } from "@contract";
import type { Transcript } from "./communications";

/** Read is never taken back to delivered. */
export const upgraded = (before: Receipt | undefined, told: Receipt): Receipt => (before === "read" ? before : told);

/** The letter is in the box although the call failed: keep its line and send nothing again. */
export const wasSaved = (error: unknown) => (error as { saved?: unknown } | null | undefined)?.saved === true;

export type Log = {
  transcript: () => Transcript;
  add: (next: Transcript) => void;
  alive: () => boolean;
  /** Which reading of the saved history the log stands on, and how to read it once more. */
  reading?: () => unknown;
  reread?: () => void;
};

/** The receipt may be told before the line is in the log, or after the reply: either way it lands on this line. */
export function outgoing(log: Log) {
  let receipt: Receipt | undefined;
  let line: Transcript[number] | undefined;
  const began = log.reading?.();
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
  /** Writes what came of the call. A log read anew meanwhile may hold it already: then it is read again instead,
      and the saved history has each line once. */
  const came = (write: () => unknown) => void (log.reading?.() === began ? write() : log.reread?.());
  return { told, put, drop, came };
}
