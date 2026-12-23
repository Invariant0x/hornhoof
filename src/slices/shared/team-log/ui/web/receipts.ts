// What the host told of your own letters (F08). The chat never infers a receipt.
import type { Receipt } from "@contract";
import type { Line } from "./workChatState";

/** The letter is in the box although the call failed: keep the line, give nothing back, send nothing again. */
export const wasSaved = (error: unknown) => (error as { saved?: unknown } | null | undefined)?.saved === true;

/** Follows one of your lines: what is told lands on that line and no other, and read stays read. A line that is
    gone (the thread was loaded anew, with the host's own receipts) is left alone. */
export function followed(first: Line, read: () => readonly Line[] | undefined, write: (lines: Line[]) => void) {
  let line = first;
  const told = (receipt: Receipt) => {
    const lines = read();
    if (!lines?.includes(line) || ("receipt" in line && (line.receipt === "read" || line.receipt === receipt))) return;
    const next = { ...line, receipt } as Line;
    write(lines.map((l) => (l === line ? next : l)));
    line = next;
  };
  return { told, line: () => line };
}
