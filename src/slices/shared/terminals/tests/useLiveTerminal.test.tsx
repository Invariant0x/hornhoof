import { renderToStaticMarkup } from "react-dom/server";
import type { Directory } from "@contract";
import { expect, test, vi } from "vitest";
import { useLiveTerminal } from "../ui/web/useLiveTerminal";
import type { TerminalRequest } from "../ui/web/live";

const directory: Directory = {
  members: [
    { id: "a", kind: "agent", name: "Alice", role: "Analyst", model: "gpt-5", subscriptionId: "s" },
    { id: "h", kind: "human", name: "Kira", role: "Coordinator" },
  ],
  subscriptions: [
    { id: "s", name: "Project", ownerId: "h", provider: "V2", enabled: true, machineId: "x", profileId: "confirmed" },
  ],
  machines: [{ id: "x", name: "x", online: true, platform: "macOS" }],
};

function probe(selected: string, enabled: boolean, send: TerminalRequest) {
  let result: ReturnType<typeof useLiveTerminal>;
  function Probe() {
    result = useLiveTerminal(directory, selected, enabled, send);
    return null;
  }
  renderToStaticMarkup(<Probe />);
  return result!;
}

test("the live console exists only for a connected agent, and the server is never called while binding", () => {
  const send = vi.fn<TerminalRequest>();
  expect(probe("a", true, send)).toBeDefined();
  expect(probe("a", false, send)).toBeUndefined();
  expect(probe("h", true, send)).toBeUndefined();
  expect(probe("missing", true, send)).toBeUndefined();
  expect(send).not.toHaveBeenCalled();
});
