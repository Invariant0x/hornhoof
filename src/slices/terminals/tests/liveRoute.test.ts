import { expect, test, vi } from "vitest";
import { createSendLive } from "../ui/web/liveRoute";

const who = { machineId: "local" } as never;
const ports = () => ({ backend: vi.fn(() => "/api/workspace/providers"), request: vi.fn(async () => ({ ok: true })) });

test("a read goes through the provider client of the host", async () => {
  const p = ports();
  await createSendLive(p)(who, { action: "read" });
  expect(p.backend).toHaveBeenCalledWith("local");
  expect(p.request).toHaveBeenCalledWith("/api/workspace/providers/session", { action: "read" }, undefined);
});

test("a detach on page hide keeps the request alive and bypasses the retrying client", async () => {
  const p = ports();
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response("{}"));
  vi.stubGlobal("fetch", send);
  try {
    await createSendLive(p)(who, { action: "detach" }, undefined, { keepalive: true });
    expect(p.request).not.toHaveBeenCalled();
    expect(send.mock.calls[0]![0]).toBe("/api/workspace/providers/session");
    expect(send.mock.calls[0]![1].keepalive).toBe(true);
  } finally {
    vi.unstubAllGlobals();
  }
});
