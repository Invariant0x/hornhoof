import { afterEach, expect, it, vi } from "vitest";
import type { Connection, Directory } from "@contract";
import { twinOf } from "../ui/web/signIns";

afterEach(() => vi.unstubAllGlobals());

const record = (id: string, machineId: string, profileId: string) =>
  ({ id, machineId, profileId, ownerId: "0", provider: "Codex" }) as Connection;

it("finds the record of the same account, whose profile on another computer has the same id", async () => {
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ profiles: [{ id: "main", account: "one" }] })));
  const far = record("a", "far", "main");
  const team = {
    machines: [{ id: "local", online: true }, { id: "far", online: true }],
    subscriptions: [far],
  } as unknown as Directory;
  const item = record("b", "local", "main");
  expect(await twinOf(team, item, "main", (machine) => "/api/" + machine)).toBe(far);
  // The computer itself has the account too: its own record comes first, whatever stands before it.
  const here = record("c", "local", "p1");
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ profiles: ["main", "p1"].map((id) => ({ id, account: "one" })) })));
  expect(await twinOf({ ...team, subscriptions: [far, here] }, item, "main", (machine) => "/api/" + machine)).toBe(here);
});
