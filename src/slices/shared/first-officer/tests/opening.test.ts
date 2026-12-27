import { describe, expect, it } from "vitest";
import { openingRequestId, releasedOpening } from "../ui/web/opening";

describe("a released first turn lets the officer open again, once", () => {
  const opening = (id: string, deliveryState: string, at: string, sender = "u") => ({ id, sender: { id: sender }, receivedAt: at, deliveryState, deliveryKind: "opening" });


  it("keeps the id while the first turn is completed, waiting or blocked, and moves on only after a release", () => {
    for (const state of ["completed", "pending", "blocked", "claimed"]) {
      expect(releasedOpening([opening("o1", state, "2026-12-21T10:00:00Z")], "u")).toBe("");
    }
    const released = releasedOpening([opening("o1", "abandoned", "2026-12-21T10:00:00Z")], "u");
    expect(released).toBe("o1");
    expect(openingRequestId("mira", "u", released)).not.toBe(openingRequestId("mira", "u"));
    // A second window reads the same letters and gets the same id; the new pending turn does not move it again.
    const after = [opening("o2", "pending", "2026-12-21T10:05:00Z"), opening("o1", "abandoned", "2026-12-21T10:00:00Z")];
    expect(openingRequestId("mira", "u", releasedOpening(after, "u"))).toBe(openingRequestId("mira", "u", "o1"));
  });

  it("takes the newest released one, of this captain and of first turns only", () => {
    const letters = [
      opening("old", "abandoned", "2026-12-21T10:00:00.000000001Z"),
      opening("new", "abandoned", "2026-12-21T11:00:00.000000001Z"),
      opening("other", "abandoned", "2026-12-21T12:00:00Z", "v"),
      { ...opening("line", "abandoned", "2026-12-21T13:00:00Z"), deliveryKind: "dialogue" },
    ];
    expect(releasedOpening(letters, "u")).toBe("new");
  });
});
