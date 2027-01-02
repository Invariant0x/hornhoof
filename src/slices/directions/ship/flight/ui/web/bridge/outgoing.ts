// One outgoing line of the small chat. A letter that did not go stays where it was written, and why is said beside it,
// never as anybody's line.
import type { Sent } from "@contract";
import type { Transcript } from "./communications";

export type Log = {
  transcript: () => Transcript;
  add: (next: Transcript) => void;
  alive: () => boolean;
  /** Which reading of the saved history the log stands on, and how to read it once more. */
  reading?: () => unknown;
  reread?: () => void;
};

export function outgoing(log: Log) {
  let line: Transcript[number] | undefined;
  const began = log.reading?.();
  /** Puts your line at the end of the log; without `sent` the box has not taken it yet. */
  const put = (body: string, sent?: Sent) => {
    line = { who: "me", body, at: Date.now(), ...(sent && { id: sent.id, at: sent.at }) };
    log.add([...log.transcript().slice(-58), line]);
  };
  /** The box took it: the line gets the letter's id and time, by which the server marks it. */
  const taken = ({ id, at }: Sent) => {
    const marked = line && { ...line, id, at };
    log.add(log.transcript().map((l) => (marked && l === line ? marked : l)));
    line = marked;
  };
  /** Takes your line off again: the letter was not saved. */
  const drop = () => log.add(log.transcript().filter((l) => l !== line));
  /** Writes what came of the call. A log read anew meanwhile may hold it already: then it is read again instead,
      and the saved history has each line once. */
  const came = (write: () => unknown) => void (log.reading?.() === began ? write() : log.reread?.());
  return { put, taken, drop, came };
}
