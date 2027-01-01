import { describe, expect, it, vi } from "vitest";
import { dialogTo, filesIn } from "./messenger";

// U3/F08 MEDIA: every direct dialog takes files, the officer's too (the main install has only the captain and the
// officer); a department group takes them since delivery 3 (the server asks departments who is in it).
describe("U3 host: the messenger's files and open dialog", () => {
  it("a direct dialog takes files, the officer's as an agent's, and so does a department group", () => {
    expect(filesIn({ kind: "direct", id: "kai" })).toBe(true);
    expect(filesIn({ kind: "direct", id: "mira" })).toBe(true);
    expect(filesIn({ kind: "group", id: "ops" })).toBe(true);
  });

  it("an opened dialog is the thread of the address: a direct one closes the group; Back (no dialog) closes both", () => {
    const select = vi.fn<(id: string | undefined) => void>();
    const group = vi.fn<(id: string | undefined) => void>();
    const onDialog = dialogTo(select, group);
    onDialog({ kind: "direct", id: "kai" });
    onDialog({ kind: "group", id: "ops" });
    onDialog(undefined);
    expect(select.mock.calls).toEqual([["kai"], [undefined]]);
    expect(group.mock.calls).toEqual([[undefined], ["ops"], [undefined]]);
  });
});
