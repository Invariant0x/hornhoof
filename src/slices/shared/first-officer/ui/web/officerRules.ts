import type { Directory } from "@contract";
import { OFFICER_ID, officerOf } from "../../../crew/ui/web";

/** The first officer, else whoever holds the default officer's id (one just seated, or one who left). */
const officerIn = (directory: Directory) => officerOf(directory) ?? directory.members.find((m) => m.id === OFFICER_ID);

/**
 * Where the officer's chat stands in this crew: `present` (the officer is aboard), `seat` (nobody holds the
 * officer's id, as after a skipped welcome: the first subscription brings the officer aboard), or `gone`
 * (excluded on the server, dismissed through the airlock, or the id is someone else's: never brought back).
 */
export function officerSeat(directory: Directory, gone: readonly string[]): "present" | "seat" | "gone" {
  const member = officerIn(directory);
  if (!member) return gone.includes(OFFICER_ID) ? "gone" : "seat";
  return member.kind === "agent" && !member.excluded && !gone.includes(member.id) ? "present" : "gone";
}

