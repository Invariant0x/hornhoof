import type { Directory, Member } from "@contract";
import { OFFICER_ID, officerOf } from "../../../crew/ui/web";

/** The first officer, else whoever holds the default officer's id (one just seated, or one who left). */
const officerIn = (directory: Directory) => officerOf(directory) ?? directory.members.find((m) => m.id === OFFICER_ID);

/**
 * Where the officer's chat stands in this crew: `present` (the officer is aboard), `seat` (nobody holds the
 * officer's id, as after a skipped welcome: the officer may be seated without a subscription), or `gone`
 * (excluded on the server, dismissed through the airlock, or the id is someone else's: never brought back).
 */
export function officerSeat(directory: Directory, gone: readonly string[]): "present" | "seat" | "gone" {
  const member = officerIn(directory);
  if (!member) return gone.includes(OFFICER_ID) ? "gone" : "seat";
  return member.kind === "agent" && !member.excluded && !gone.includes(member.id) ? "present" : "gone";
}

/**
 * The crew with its officer aboard. Only an empty seat is filled, with the officer the host makes (no
 * subscription); otherwise the same directory comes back and nothing is made. A subscription connected later
 * binds this same officer, so the held answer and the thread stay one.
 */
export function withOfficer(directory: Directory, gone: readonly string[], make: () => Member): Directory {
  if (officerSeat(directory, gone) !== "seat") return directory;
  const { subscriptionId: _s, machineId: _m, ...officer } = make();
  return { ...directory, members: [...directory.members, { ...officer, id: OFFICER_ID }] };
}
