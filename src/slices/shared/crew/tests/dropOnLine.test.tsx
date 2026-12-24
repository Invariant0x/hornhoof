import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { useTransfers, type Transfers } from "../ui/web/Transfers";

// The hook as a drag under way leaves it: the first state it asks for is the carried member.
const state = vi.hoisted(() => ({ carried: [] as string[] }));
vi.mock("react", async (original) => {
  const real = await original<typeof import("react")>();
  return { ...real, useState: (first?: unknown) => (first === undefined ? [state.carried.shift(), () => undefined] : real.useState(first)) };
});

const data: Directory = {
  members: [{ id: "0", name: "Ivo", role: "Captain", kind: "human" }, { id: "kai", name: "Kai", role: "Engineer", kind: "agent", subscriptionId: "s1" }],
  subscriptions: ["s1", "s2", "s3", "s4"].map((id) => ({ id, name: "Claude", provider: "Claude", ownerId: "0", enabled: true, group: "g", machineId: "m", profileId: "p-" + id })),
  machines: [{ id: "m", name: "Pro", platform: "macOS", online: true }],
};

/** A drop as the page gives it: to the line first, then to the row around it, unless the line keeps it. */
function drop(moves: Transfers, line: string | undefined, row: string) {
  let kept = false;
  const event = { preventDefault: () => undefined, stopPropagation: () => (kept = true), dataTransfer: {} } as never;
  if (line) moves.target(line).onDrop(event);
  if (!kept) moves.target(row, row === "s4" ? undefined : ["s1", "s2", "s3"]).onDrop(event);
}

test.each([["s2", "s3", ["s2"]], ["s1", "s2", []], [undefined, "s2", []], [undefined, "s4", ["s4"]]] as const)(
  "F100: a drop on the line of %s is that record's alone, whatever the row around it stands for",
  (line, row, moved) => {
    const change = vi.fn<(next: Directory) => void>();
    state.carried = ["kai"];
    let moves!: Transfers;
    const Probe = () => {
      moves = useTransfers({ field: "subscriptionId", data, change, locked: false, source: (m) => m.subscriptionId ?? "",
        targets: data.subscriptions.map((s) => ({ id: s.id, title: s.name })) });
      return null;
    };
    renderToStaticMarkup(<LocaleProvider initial="en"><Probe /></LocaleProvider>);
    drop(moves, line, row);
    expect(change.mock.calls.map(([next]) => next.members[1]!.subscriptionId)).toEqual(moved);
  },
);
