import type { Line, Meeting } from "./meeting";

/**
 * What a reply line offers. `gone`: the author was excluded from the crew (the directory keeps them with the flag, also
 * after a reload), so the reply can never come and a retry would only be refused; the line says so instead of "could not
 * respond". An author who is just not in the roster (directory not loaded yet, removed, duplicate id) is not called
 * excluded, but has no retry either: there is no one to send it to.
 */
export function lineState(
  line: Line,
  meeting: Meeting,
  roster: ReadonlyArray<{ id: string }>,
  pending: boolean,
  crew: ReadonlyArray<{ id: string; excluded?: unknown }>,
): { gone: boolean; canRetry: boolean } {
  const own = line.status === "captain";
  const member = meeting.members.find((m) => m.id === line.author.id);
  const parent = meeting.lines.some((l) => l.id === line.replyTo);
  const gone = !own && crew.some((m) => m.id === line.author.id && !!m.excluded);
  const aboard = roster.some((a) => a.id === line.author.id);
  const canRetry =
    !!member &&
    aboard &&
    parent &&
    !pending &&
    !own &&
    !gone &&
    line.author.fingerprint === member.fingerprint &&
    !["answered", "declined", "withheld"].includes(line.status);
  return { gone, canRetry };
}
