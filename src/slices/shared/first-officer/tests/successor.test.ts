import type { Directory } from "@contract";
import { expect, test } from "vitest";
import { officerReadiness, officerSeat } from "../ui/web/officerRules";

const directory: Directory = {
  firstOfficer: "ada",
  members: [
    { id: "mira", name: "Mira", role: "Coordinator", kind: "agent", excluded: { by: "captain", at: 1 } },
    { id: "ada", name: "Ada", role: "Coordinator", kind: "agent", subscriptionId: "s" },
  ],
  subscriptions: [{ id: "s", name: "Claude", provider: "Claude", ownerId: "captain", enabled: true, profileId: "p", machineId: "local" }],
  machines: [{ id: "local", name: "Ship", platform: "Docker", online: true }],
};

test("F76: the officer's chat is the successor's once the first officer is replaced", () => {
  expect(officerSeat(directory, [])).toBe("present");
  expect(officerReadiness({ directory, canLink: true, paused: false })).toEqual({ ready: true });
  expect(officerSeat(directory, ["ada"])).toBe("gone");
});
