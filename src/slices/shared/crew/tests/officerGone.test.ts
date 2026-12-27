import { describe, expect, it } from "vitest";
import type { Directory } from "@contract";
import { confirmSubscription, initialTeam } from "../ui/web/staffing";

// Connecting a subscription must not bring back an officer who has left: dismissed through the airlock (the host's
// list of gone ids) or excluded on the server. The connection itself is still made and still goes to the target.
const account = { id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x" } as const;
const machines = [{ id: "x", name: "Home", platform: "linux", online: true }];
const empty: Directory = { ...initialTeam(), machines };
const seated: Directory = {
  ...empty,
  members: [...empty.members, { id: "mira", kind: "agent", name: "Mira", role: "Officer" }],
};
const analyst = { id: "ann", kind: "agent", name: "Ann", role: "Analyst" } as const;

describe("a subscription connected after the officer has left", () => {
  it("without anyone gone it is as before: the officer is seated and bound", () => {
    const { directory, bind } = confirmSubscription(empty, account, "p", "ru");
    expect(bind).toBe(true);
    expect(directory.members.find((m) => m.id === "mira")?.subscriptionId).toBe("s");
  });

  it("a dismissed officer who is not in the crew is not seated again, and nothing is bound for them", () => {
    const { directory, bind } = confirmSubscription(empty, account, "p", "ru", undefined, ["mira"]);
    expect(bind).toBe(false);
    expect(directory.members.some((m) => m.id === "mira")).toBe(false);
    expect(directory.subscriptions.some((c) => c.id === "s" && c.enabled)).toBe(true);
  });

  it("a dismissed officer who is still listed gets no subscription", () => {
    const { directory, bind } = confirmSubscription(seated, account, "p", "ru", undefined, ["mira"]);
    expect(bind).toBe(false);
    expect(directory.members.find((m) => m.id === "mira")?.subscriptionId).toBeUndefined();
  });

  it("an officer excluded on the server gets no subscription either, even when nothing is dismissed", () => {
    const excluded: Directory = {
      ...seated,
      members: seated.members.map((m) => (m.id === "mira" ? { ...m, excluded: { at: 1, by: "captain" } } : m)),
    };
    const { directory, bind } = confirmSubscription(excluded, account, "p", "ru");
    expect(bind).toBe(false);
    expect(directory.members.find((m) => m.id === "mira")?.subscriptionId).toBeUndefined();
  });

  // The server refuses the whole record when a model of one provider goes to another.
  it("whoever comes from a provider that is off leaves its model behind", () => {
    const left = { subscriptionId: "old", machineId: "x", model: "gpt-5", effort: "high" } as const;
    const crew: Directory = {
      ...seated,
      subscriptions: [{ ...account, id: "old", profileId: "p0", enabled: false }],
      members: [...seated.members.map((m) => (m.id === "mira" ? { ...m, ...left } : m)), { ...analyst, ...left }],
    };
    const { directory } = confirmSubscription(crew, { ...account, provider: "Claude" }, "p", "ru", "ann");
    for (const id of ["mira", "ann"]) {
      const member = directory.members.find((m) => m.id === id)!;
      expect(member.subscriptionId).toBe("s");
      expect([member.model, member.effort]).toEqual([undefined, undefined]);
    }
  });

  it("the member the connection was meant for still gets it", () => {
    const crew: Directory = { ...seated, members: [...seated.members, analyst] };
    const { directory } = confirmSubscription(crew, account, "p", "ru", "ann", ["mira"]);
    expect(directory.members.find((m) => m.id === "ann")?.subscriptionId).toBe("s");
    expect(directory.members.find((m) => m.id === "mira")?.subscriptionId).toBeUndefined();
  });
});
